// SPDX-License-Identifier: GPL-3.0-only
use super::{BoundedBuffer, ConnectionConfig, TaskOutput, TaskSpec};
use crate::error::{Error, ErrorCode, Result};
use crate::hash;
use std::ffi::CString;
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::marker::PhantomData;
use std::net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpStream};
use std::os::raw::{c_char, c_int, c_long, c_uint, c_void};
use std::path::Path;
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::Once;
use std::time::{Duration, Instant};

const EAGAIN: c_int = -37;
const HOSTKEY_HASH_SHA256: c_int = 3;
const STDERR_STREAM: c_int = 1;
static INIT: Once = Once::new();
static mut INIT_STATUS: c_int = -1;

unsafe extern "C" {
    fn libssh2_init(flags: c_int) -> c_int;
    fn libssh2_session_init_ex(
        allocate: *mut c_void,
        free: *mut c_void,
        realloc: *mut c_void,
        user: *mut c_void,
    ) -> *mut c_void;
    fn libssh2_session_handshake(session: *mut c_void, socket: usize) -> c_int;
    fn libssh2_session_set_blocking(session: *mut c_void, blocking: c_int);
    fn libssh2_session_set_timeout(session: *mut c_void, timeout: c_long);
    fn libssh2_trace(session: *mut c_void, bitmask: c_int) -> c_int;
    fn libssh2_session_last_errno(session: *mut c_void) -> c_int;
    fn libssh2_session_last_error(
        session: *mut c_void,
        message: *mut *mut c_char,
        length: *mut c_int,
        want_buf: c_int,
    ) -> c_int;
    fn libssh2_hostkey_hash(session: *mut c_void, kind: c_int) -> *const u8;
    fn libssh2_userauth_publickey_frommemory(
        session: *mut c_void,
        user: *const c_char,
        user_len: usize,
        public: *const c_char,
        public_len: usize,
        private: *const c_char,
        private_len: usize,
        passphrase: *const c_char,
    ) -> c_int;
    fn libssh2_session_disconnect_ex(
        session: *mut c_void,
        reason: c_int,
        description: *const c_char,
        language: *const c_char,
    ) -> c_int;
    fn libssh2_session_free(session: *mut c_void) -> c_int;
    fn libssh2_channel_open_ex(
        session: *mut c_void,
        kind: *const c_char,
        kind_len: c_uint,
        window: c_uint,
        package: c_uint,
        message: *const c_char,
        message_len: c_uint,
    ) -> *mut c_void;
    fn libssh2_channel_process_startup(
        channel: *mut c_void,
        request: *const c_char,
        request_len: c_uint,
        message: *const c_char,
        message_len: c_uint,
    ) -> c_int;
    fn libssh2_channel_read_ex(
        channel: *mut c_void,
        stream: c_int,
        buffer: *mut u8,
        length: usize,
    ) -> isize;
    fn libssh2_channel_write_ex(
        channel: *mut c_void,
        stream: c_int,
        buffer: *const u8,
        length: usize,
    ) -> isize;
    fn libssh2_channel_send_eof(channel: *mut c_void) -> c_int;
    fn libssh2_channel_eof(channel: *mut c_void) -> c_int;
    fn libssh2_channel_get_exit_status(channel: *mut c_void) -> c_int;
    fn libssh2_channel_close(channel: *mut c_void) -> c_int;
    fn libssh2_channel_wait_closed(channel: *mut c_void) -> c_int;
    fn libssh2_channel_free(channel: *mut c_void) -> c_int;
}

#[derive(Debug)]
struct ExecOutput {
    status: i32,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    stdout_truncated: bool,
    stderr_truncated: bool,
}

struct Session {
    pointer: NonNull<c_void>,
    stream: TcpStream,
    _not_send_or_sync: PhantomData<Rc<()>>,
}

impl Session {
    fn connect(config: &ConnectionConfig) -> Result<Self> {
        config.validate()?;
        INIT.call_once(|| {
            // SAFETY: called once before any other libssh2 API.
            unsafe {
                INIT_STATUS = libssh2_init(0);
            }
        });
        // SAFETY: Once has completed initialization; status is only read now.
        if unsafe { INIT_STATUS } != 0 {
            return Err(ssh_error("libssh2 initialization failed", None));
        }
        let address = SocketAddr::new(
            IpAddr::V4(Ipv4Addr::from(config.endpoint.address)),
            config.endpoint.port,
        );
        let stream = TcpStream::connect_timeout(
            &address,
            Duration::from_secs(config.timeout_seconds.min(30)),
        )
        .map_err(|e| Error::io(format!("connect SSH {}", address), e))?;
        stream.set_nodelay(true).ok();
        // SAFETY: null callbacks select libssh2's default allocator.
        let pointer = NonNull::new(unsafe {
            libssh2_session_init_ex(
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        })
        .ok_or_else(|| ssh_error("libssh2_session_init failed", None))?;
        let session = Self {
            pointer,
            stream,
            _not_send_or_sync: PhantomData,
        };
        // SAFETY: valid session; nonblocking mode enables bounded retry loops.
        unsafe {
            libssh2_session_set_blocking(session.pointer(), 0);
            libssh2_session_set_timeout(session.pointer(), 5000);
            if std::env::var_os("AGENT_VM_SSH_TRACE").is_some() {
                // KEX, AUTH, ERROR and SOCKET only; never enable payload tracing here.
                let _ = libssh2_trace(session.pointer(), (1 << 2) | (1 << 3) | (1 << 7) | (1 << 9));
            }
        }
        let deadline = deadline(config.timeout_seconds);
        session.retry(deadline, "SSH handshake", || {
            // SAFETY: socket remains owned by session for the entire libssh2 session lifetime.
            unsafe { libssh2_session_handshake(session.pointer(), raw_socket(&session.stream)) }
        })?;
        session.verify_host_key(config)?;
        session.authenticate(config, deadline)?;
        Ok(session)
    }

    fn pointer(&self) -> *mut c_void {
        self.pointer.as_ptr()
    }

    fn retry<F>(&self, deadline: Instant, operation: &str, mut call: F) -> Result<()>
    where
        F: FnMut() -> c_int,
    {
        loop {
            let result = call();
            if result == 0 {
                return Ok(());
            }
            if result != EAGAIN {
                return Err(ssh_error(operation, Some(self)));
            }
            if Instant::now() >= deadline {
                return Err(Error::new(
                    ErrorCode::Timeout,
                    format!("{} timed out", operation),
                ));
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn verify_host_key(&self, config: &ConnectionConfig) -> Result<()> {
        // SAFETY: SHA-256 hostkey hash returns 32 bytes owned by the live session.
        let pointer = unsafe { libssh2_hostkey_hash(self.pointer(), HOSTKEY_HASH_SHA256) };
        if pointer.is_null() {
            return Err(ssh_error(
                "server supplied no SHA-256 host-key hash",
                Some(self),
            ));
        }
        // SAFETY: libssh2 guarantees 32 bytes for LIBSSH2_HOSTKEY_HASH_SHA256.
        let actual = unsafe { std::slice::from_raw_parts(pointer, 32) };
        match std::fs::read_to_string(&config.host_key_file) {
            Ok(expected) => {
                let expected = hash::parse_hex_32(expected.trim())?;
                if !hash::constant_time_eq(&expected, actual) {
                    return Err(Error::new(
                        ErrorCode::Integrity,
                        format!(
                            "SSH host key mismatch; expected {}, got {}",
                            hash::hex(&expected),
                            hash::hex(actual)
                        ),
                    ));
                }
            }
            Err(error)
                if error.kind() == std::io::ErrorKind::NotFound && config.trust_on_first_use =>
            {
                if let Some(parent) = config.host_key_file.parent() {
                    std::fs::create_dir_all(parent)
                        .map_err(|e| Error::io("create host-key directory", e))?;
                }
                let mut options = OpenOptions::new();
                options.write(true).create_new(true);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt;
                    options.mode(0o600);
                }
                let mut file = options
                    .open(&config.host_key_file)
                    .map_err(|e| Error::io("store first-use SSH host key", e))?;
                writeln!(file, "{}", hash::hex(actual))
                    .and_then(|_| file.sync_all())
                    .map_err(|e| Error::io("persist SSH host key", e))?;
                eprintln!(
                    "agent-vm: trusted new SSH host key SHA256:{}",
                    hash::hex(actual)
                );
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err(Error::new(ErrorCode::Integrity, format!("SSH host key file {} is absent; use --trust-on-first-use only after checking the serial console", config.host_key_file.display())));
            }
            Err(error) => return Err(Error::io("read SSH host key", error)),
        }
        Ok(())
    }

    fn authenticate(&self, config: &ConnectionConfig, deadline: Instant) -> Result<()> {
        check_private_key_permissions(&config.private_key)?;
        let key =
            std::fs::read(&config.private_key).map_err(|e| Error::io("read SSH private key", e))?;
        if key.is_empty() || key.len() > 4 * 1024 * 1024 {
            return Err(Error::new(
                ErrorCode::Configuration,
                "SSH private key is empty or exceeds 4 MiB",
            ));
        }
        let user = CString::new(config.user.as_str()).unwrap();
        self.retry(deadline, "SSH public-key authentication", || {
            // SAFETY: all buffers remain live and immutable during the synchronous call.
            unsafe {
                libssh2_userauth_publickey_frommemory(
                    self.pointer(),
                    user.as_ptr(),
                    config.user.len(),
                    std::ptr::null(),
                    0,
                    key.as_ptr().cast(),
                    key.len(),
                    std::ptr::null(),
                )
            }
        })
    }

    fn channel(&self, deadline: Instant) -> Result<Channel<'_>> {
        let kind = b"session";
        let pointer = loop {
            // SAFETY: session is live and channel type is a static string with explicit length.
            let pointer = unsafe {
                libssh2_channel_open_ex(
                    self.pointer(),
                    kind.as_ptr().cast(),
                    kind.len() as c_uint,
                    2 * 1024 * 1024,
                    32768,
                    std::ptr::null(),
                    0,
                )
            };
            if !pointer.is_null() {
                break NonNull::new(pointer).unwrap();
            }
            // SAFETY: live session.
            let error = unsafe { libssh2_session_last_errno(self.pointer()) };
            if error != EAGAIN {
                return Err(ssh_error("open SSH session channel", Some(self)));
            }
            if Instant::now() >= deadline {
                return Err(Error::new(ErrorCode::Timeout, "open SSH channel timed out"));
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        Ok(Channel {
            pointer,
            session: self,
        })
    }

    fn exec(
        &self,
        command: &str,
        input: &[u8],
        timeout_seconds: u64,
        output_limit: usize,
    ) -> Result<ExecOutput> {
        let deadline = deadline(timeout_seconds);
        let mut channel = self.channel(deadline)?;
        channel.start(command, deadline)?;
        channel.exchange(input, deadline, output_limit)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let description = CString::new("agent-vm shutdown").unwrap();
        // SAFETY: live session; bounded blocking timeout was configured at connection.
        unsafe {
            libssh2_session_set_blocking(self.pointer(), 1);
            let _ = libssh2_session_disconnect_ex(
                self.pointer(),
                11,
                description.as_ptr(),
                std::ptr::null(),
            );
            let _ = libssh2_session_free(self.pointer());
        }
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}

struct Channel<'a> {
    pointer: NonNull<c_void>,
    session: &'a Session,
}

impl Channel<'_> {
    fn pointer(&self) -> *mut c_void {
        self.pointer.as_ptr()
    }

    fn start(&mut self, command: &str, deadline: Instant) -> Result<()> {
        let request = b"exec";
        let command = CString::new(command)
            .map_err(|_| Error::new(ErrorCode::Configuration, "SSH command contains NUL"))?;
        self.session.retry(deadline, "start remote command", || {
            // SAFETY: request/command are valid for the call and channel is live.
            unsafe {
                libssh2_channel_process_startup(
                    self.pointer(),
                    request.as_ptr().cast(),
                    request.len() as c_uint,
                    command.as_ptr().cast(),
                    command.as_bytes().len() as c_uint,
                )
            }
        })
    }

    fn exchange(
        &mut self,
        input: &[u8],
        deadline: Instant,
        output_limit: usize,
    ) -> Result<ExecOutput> {
        let mut offset = 0usize;
        let mut sent_eof = false;
        let mut stdout = BoundedBuffer::new(output_limit);
        let mut stderr = BoundedBuffer::new(output_limit);
        loop {
            let mut progressed = false;
            if offset < input.len() {
                // SAFETY: input slice remains live; channel is valid.
                let result = unsafe {
                    libssh2_channel_write_ex(
                        self.pointer(),
                        0,
                        input[offset..].as_ptr(),
                        input.len() - offset,
                    )
                };
                if result > 0 {
                    offset += result as usize;
                    progressed = true;
                } else if result == 0 {
                    return Err(ssh_error("remote command closed stdin", Some(self.session)));
                } else if result as c_int != EAGAIN {
                    return Err(ssh_error("write remote stdin", Some(self.session)));
                }
            } else if !sent_eof {
                // SAFETY: channel is live.
                let result = unsafe { libssh2_channel_send_eof(self.pointer()) };
                if result == 0 {
                    sent_eof = true;
                    progressed = true;
                } else if result != EAGAIN {
                    return Err(ssh_error("send remote EOF", Some(self.session)));
                }
            }
            progressed |= drain_one(self.pointer(), 0, &mut stdout)?;
            progressed |= drain_one(self.pointer(), STDERR_STREAM, &mut stderr)?;
            // SAFETY: channel is live.
            let eof = unsafe { libssh2_channel_eof(self.pointer()) };
            if eof < 0 {
                return Err(ssh_error("read remote EOF status", Some(self.session)));
            }
            if eof > 0 && sent_eof {
                break;
            }
            if Instant::now() >= deadline {
                return Err(Error::new(
                    ErrorCode::Timeout,
                    "remote command timed out; use task-cancel with the known task id",
                ));
            }
            if !progressed {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        self.finish(deadline, stdout, stderr)
    }

    fn send_eof(&mut self, deadline: Instant) -> Result<()> {
        self.session.retry(deadline, "send remote EOF", || {
            // SAFETY: channel is live and EOF is sent once by the caller.
            unsafe { libssh2_channel_send_eof(self.pointer()) }
        })
    }

    fn finish(
        &mut self,
        deadline: Instant,
        mut stdout: BoundedBuffer,
        mut stderr: BoundedBuffer,
    ) -> Result<ExecOutput> {
        loop {
            let mut progressed = drain_one(self.pointer(), 0, &mut stdout)?;
            progressed |= drain_one(self.pointer(), STDERR_STREAM, &mut stderr)?;
            // SAFETY: channel is live.
            let eof = unsafe { libssh2_channel_eof(self.pointer()) };
            if eof < 0 {
                return Err(ssh_error(
                    "read final remote EOF status",
                    Some(self.session),
                ));
            }
            if eof > 0 {
                break;
            }
            if Instant::now() >= deadline {
                return Err(Error::new(
                    ErrorCode::Timeout,
                    "waiting for remote command completion timed out",
                ));
            }
            if !progressed {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        // SAFETY: channel has reached EOF.
        let status = unsafe { libssh2_channel_get_exit_status(self.pointer()) };
        self.session.retry(deadline, "close SSH channel", || {
            // SAFETY: channel is live and closed once.
            unsafe { libssh2_channel_close(self.pointer()) }
        })?;
        self.session
            .retry(deadline, "wait for remote channel close", || {
                // SAFETY: channel remains live until Drop after the peer acknowledges close.
                unsafe { libssh2_channel_wait_closed(self.pointer()) }
            })?;
        let (stdout, stdout_truncated) = stdout.finish();
        let (stderr, stderr_truncated) = stderr.finish();
        Ok(ExecOutput {
            status,
            stdout,
            stderr,
            stdout_truncated,
            stderr_truncated,
        })
    }
}

struct ChannelWriter<'a, 'session> {
    channel: &'a mut Channel<'session>,
    deadline: Instant,
    stdout: &'a mut BoundedBuffer,
    stderr: &'a mut BoundedBuffer,
}

impl Write for ChannelWriter<'_, '_> {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        loop {
            // SAFETY: channel and input slice remain valid for the synchronous call.
            let result = unsafe {
                libssh2_channel_write_ex(self.channel.pointer(), 0, data.as_ptr(), data.len())
            };
            if result > 0 {
                return Ok(result as usize);
            }
            if result == 0 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::BrokenPipe,
                    "remote import closed stdin",
                ));
            }
            if result as c_int != EAGAIN {
                return Err(std::io::Error::other(format!(
                    "libssh2 write failed with {}",
                    result
                )));
            }
            drain_one(self.channel.pointer(), 0, self.stdout)
                .and_then(|_| drain_one(self.channel.pointer(), STDERR_STREAM, self.stderr))
                .map_err(to_io)?;
            if Instant::now() >= self.deadline {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "remote import timed out",
                ));
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

struct ChannelReader<'a, 'session> {
    channel: &'a mut Channel<'session>,
    deadline: Instant,
    stderr: BoundedBuffer,
}

impl<'a, 'session> ChannelReader<'a, 'session> {
    fn into_parts(self) -> (&'a mut Channel<'session>, BoundedBuffer) {
        (self.channel, self.stderr)
    }
}

impl Read for ChannelReader<'_, '_> {
    fn read(&mut self, output: &mut [u8]) -> std::io::Result<usize> {
        loop {
            // SAFETY: channel and output buffer remain valid for the synchronous call.
            let result = unsafe {
                libssh2_channel_read_ex(
                    self.channel.pointer(),
                    0,
                    output.as_mut_ptr(),
                    output.len(),
                )
            };
            if result > 0 {
                return Ok(result as usize);
            }
            if result < 0 && result as c_int != EAGAIN {
                return Err(std::io::Error::other(format!(
                    "libssh2 read failed with {}",
                    result
                )));
            }
            // SAFETY: channel is live.
            let eof = unsafe { libssh2_channel_eof(self.channel.pointer()) };
            if eof > 0 {
                return Ok(0);
            }
            if eof < 0 {
                return Err(std::io::Error::other("failed to query remote EOF"));
            }
            drain_one(self.channel.pointer(), STDERR_STREAM, &mut self.stderr).map_err(to_io)?;
            if Instant::now() >= self.deadline {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "remote export timed out",
                ));
            }
            if result == 0 || result as c_int == EAGAIN {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
}

fn to_io(error: Error) -> std::io::Error {
    std::io::Error::other(error.message)
}

impl Drop for Channel<'_> {
    fn drop(&mut self) {
        // SAFETY: channel pointer is owned and freed once; session outlives channel.
        unsafe {
            let _ = libssh2_channel_free(self.pointer());
        }
    }
}

fn drain_one(channel: *mut c_void, stream: c_int, output: &mut BoundedBuffer) -> Result<bool> {
    let mut buffer = [0u8; 16384];
    // SAFETY: channel is live and buffer is writable for its full length.
    let result =
        unsafe { libssh2_channel_read_ex(channel, stream, buffer.as_mut_ptr(), buffer.len()) };
    if result > 0 {
        output.push(&buffer[..result as usize]);
        Ok(true)
    } else if result == 0 || result as c_int == EAGAIN {
        Ok(false)
    } else {
        Err(Error::new(
            ErrorCode::Remote,
            format!("libssh2 channel read failed with {}", result),
        ))
    }
}

pub fn start_task(config: &ConnectionConfig, spec: &TaskSpec) -> Result<String> {
    let session = Session::connect(config)?;
    let description = spec.to_json()?;
    let output = session.exec("agent-task start", description.as_bytes(), 30, 64 * 1024)?;
    if output.status != 0 {
        return Err(remote_failure("agent-task start", &output));
    }
    let id = String::from_utf8(output.stdout)
        .map_err(|_| Error::new(ErrorCode::Remote, "agent-task start returned non-UTF-8 id"))?;
    let id = id.trim();
    if id != spec.id {
        return Err(Error::new(
            ErrorCode::Remote,
            "agent-task start returned a mismatched task id",
        ));
    }
    Ok(id.to_owned())
}

pub fn wait_task(config: &ConnectionConfig, id: &str, output_limit: usize) -> Result<TaskOutput> {
    super::validate_task_id(id)?;
    let session = Session::connect(config)?;
    let output = session.exec(&format!("agent-task wait {}", id), &[], 86400, output_limit)?;
    task_output(&session, id, output)
}

pub fn run_task(config: &ConnectionConfig, spec: &TaskSpec) -> Result<TaskOutput> {
    let session = Session::connect(config)?;
    let description = spec.to_json()?;
    let timeout = spec.timeout_seconds.saturating_add(30);
    let output = match session.exec(
        "agent-task run",
        description.as_bytes(),
        timeout,
        spec.output_limit,
    ) {
        Ok(output) => output,
        Err(error) if error.code == ErrorCode::Timeout => {
            if let Ok(other) = Session::connect(config) {
                let command = format!("agent-task cancel {}", super::shell_quote(&spec.id));
                let _ = other.exec(&command, &[], 15, 16384);
            }
            return Err(error);
        }
        Err(error) => return Err(error),
    };
    task_output(&session, &spec.id, output)
}

fn task_output(session: &Session, id: &str, output: ExecOutput) -> Result<TaskOutput> {
    let status = session.exec(
        &format!("agent-task status {}", super::shell_quote(id)),
        &[],
        15,
        64 * 1024,
    )?;
    if status.status != 0 {
        return Err(remote_failure("agent-task status", &status));
    }
    let metadata = String::from_utf8_lossy(&status.stdout);
    Ok(TaskOutput {
        status: output.status,
        stdout: output.stdout,
        stderr: output.stderr,
        stdout_truncated: output.stdout_truncated || json_bool(&metadata, "stdout", "truncated"),
        stderr_truncated: output.stderr_truncated || json_bool(&metadata, "stderr", "truncated"),
        timed_out: json_bool(&metadata, "", "timed_out"),
    })
}

pub fn import_workspace(
    config: &ConnectionConfig,
    source: &Path,
    limits: crate::transfer::TransferLimits,
) -> Result<crate::transfer::TransferSummary> {
    let session = Session::connect(config)?;
    let deadline = deadline(config.timeout_seconds.max(3600));
    let mut channel = session.channel(deadline)?;
    channel.start("agent-task import", deadline)?;
    let mut stdout = BoundedBuffer::new(64 * 1024);
    let mut stderr = BoundedBuffer::new(1024 * 1024);
    let produced = {
        let mut writer = ChannelWriter {
            channel: &mut channel,
            deadline,
            stdout: &mut stdout,
            stderr: &mut stderr,
        };
        crate::transfer::import_archive(source, &mut writer, limits)
    };
    let eof = channel.send_eof(deadline);
    let completed = channel.finish(deadline, stdout, stderr);
    match produced {
        Err(error) => {
            let _ = eof;
            let _ = completed;
            Err(error.context("project import failed"))
        }
        Ok(summary) => {
            eof?;
            let output = completed?;
            if output.status != 0 {
                return Err(remote_failure("agent-task import", &output));
            }
            Ok(summary)
        }
    }
}

pub fn export_workspace(
    config: &ConnectionConfig,
    destination: &Path,
    limits: crate::transfer::TransferLimits,
) -> Result<crate::transfer::TransferSummary> {
    let session = Session::connect(config)?;
    let deadline = deadline(config.timeout_seconds.max(3600));
    let mut channel = session.channel(deadline)?;
    channel.start("agent-task export", deadline)?;
    channel.send_eof(deadline)?;
    let mut reader = ChannelReader {
        channel: &mut channel,
        deadline,
        stderr: BoundedBuffer::new(1024 * 1024),
    };
    let extracted = crate::transfer::export_archive(&mut reader, destination, limits);
    let (channel, stderr) = reader.into_parts();
    let completed = channel.finish(deadline, BoundedBuffer::new(1024 * 1024), stderr);
    match extracted {
        Err(error) => {
            let _ = completed;
            Err(error.context("project export failed"))
        }
        Ok(summary) => {
            let output = completed?;
            if output.stdout.iter().any(|&byte| byte != 0) {
                return Err(Error::new(
                    ErrorCode::Integrity,
                    "remote sent non-padding data after the archive terminator",
                ));
            }
            if output.status != 0 {
                return Err(remote_failure("agent-task export", &output));
            }
            Ok(summary)
        }
    }
}

pub fn task_status(config: &ConnectionConfig, id: &str) -> Result<String> {
    super::validate_task_id(id)?;
    simple_utf8(config, &format!("agent-task status {}", id))
}

pub fn task_cancel(config: &ConnectionConfig, id: &str) -> Result<String> {
    super::validate_task_id(id)?;
    simple_utf8(config, &format!("agent-task cancel {}", id))
}

pub fn health(config: &ConnectionConfig) -> Result<String> {
    simple_utf8(config, "agent-task health")
}

fn simple_utf8(config: &ConnectionConfig, command: &str) -> Result<String> {
    let session = Session::connect(config)?;
    let output = session.exec(command, &[], config.timeout_seconds, 1024 * 1024)?;
    if output.status != 0 {
        return Err(remote_failure(command, &output));
    }
    String::from_utf8(output.stdout).map_err(|_| {
        Error::new(
            ErrorCode::Remote,
            "remote command returned non-UTF-8 metadata",
        )
    })
}

fn remote_failure(command: &str, output: &ExecOutput) -> Error {
    Error::new(
        ErrorCode::Remote,
        format!(
            "remote command '{}' exited {}: {}",
            command,
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ),
    )
}

fn json_bool(json: &str, object: &str, key: &str) -> bool {
    let needle = if object.is_empty() {
        format!("\"{}\":true", key)
    } else {
        format!("\"{}\":{{\"bytes\":", object)
    };
    if object.is_empty() {
        return json.replace(' ', "").contains(&needle);
    }
    let compact = json.replace(' ', "");
    let Some(start) = compact.find(&needle) else {
        return false;
    };
    compact[start..]
        .split('}')
        .next()
        .is_some_and(|section| section.contains(&format!("\"{}\":true", key)))
}

fn deadline(seconds: u64) -> Instant {
    Instant::now() + Duration::from_secs(seconds)
}

fn ssh_error(operation: &str, session: Option<&Session>) -> Error {
    let mut message = operation.to_owned();
    if let Some(session) = session {
        let mut text = std::ptr::null_mut();
        let mut length = 0;
        // SAFETY: live session and valid output pointers; message remains session-owned.
        unsafe {
            libssh2_session_last_error(session.pointer(), &mut text, &mut length, 0);
        }
        if !text.is_null() && length > 0 {
            // SAFETY: libssh2 returned a message of the specified length.
            let bytes = unsafe { std::slice::from_raw_parts(text.cast::<u8>(), length as usize) };
            message.push_str(": ");
            message.push_str(&String::from_utf8_lossy(bytes));
        }
    }
    Error::new(ErrorCode::Remote, message)
}

#[cfg(unix)]
fn raw_socket(stream: &TcpStream) -> usize {
    use std::os::fd::AsRawFd;
    stream.as_raw_fd() as usize
}
#[cfg(windows)]
fn raw_socket(stream: &TcpStream) -> usize {
    use std::os::windows::io::AsRawSocket;
    stream.as_raw_socket() as usize
}

#[cfg(unix)]
fn check_private_key_permissions(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let metadata = std::fs::metadata(path).map_err(|e| Error::io("inspect SSH private key", e))?;
    if metadata.permissions().mode() & 0o077 != 0 {
        return Err(Error::new(
            ErrorCode::Configuration,
            "SSH private key is accessible by group/other; chmod 600 is required",
        ));
    }
    Ok(())
}
#[cfg(windows)]
fn check_private_key_permissions(_path: &Path) -> Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn status_parser_does_not_confuse_stdout_and_stderr() {
        let json = r#"{"state":"finished","timed_out":true,"stdout":{"bytes":9,"stored":4,"truncated":true},"stderr":{"bytes":2,"stored":2,"truncated":false}}"#;
        assert!(json_bool(json, "", "timed_out"));
        assert!(json_bool(json, "stdout", "truncated"));
        assert!(!json_bool(json, "stderr", "truncated"));
    }
}
