// SPDX-License-Identifier: GPL-3.0-only
use crate::config::{ConsoleMode, NetworkMode, RunConfig};
use crate::disk;
use crate::engine::RunReport;
use crate::error::{Error, ErrorCode, Result};
use crate::instance::InstanceGuard;
use crate::platform::{self, DiskLock};
use crate::publisher::Publisher;
use crate::settings::Settings;
use std::ffi::{CStr, CString};
use std::marker::PhantomData;
use std::os::raw::{c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

static ENGINE_ACTIVE: AtomicBool = AtomicBool::new(false);
static CANCELLED: AtomicBool = AtomicBool::new(false);
static STOP_MONITOR: AtomicBool = AtomicBool::new(false);
static FIRMWARE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/firmware.bin"));

const RVVM_ABI_VERSION: c_int = -1;
const RVVM_OPT_JIT: u32 = 0x06;
const RVVM_OPT_JIT_CACHE: u32 = 0x07;

unsafe extern "C" {
    fn rvvm_check_abi(abi: c_int) -> bool;
    fn rvvm_create_machine(memory: usize, harts: usize, isa: *const c_char) -> *mut c_void;
    fn rvvm_set_opt(machine: *mut c_void, option: u32, value: u64) -> bool;
    fn rvvm_write_ram(
        machine: *mut c_void,
        destination: u64,
        source: *const c_void,
        size: usize,
    ) -> bool;
    fn rvvm_start_machine(machine: *mut c_void) -> bool;
    fn rvvm_load_firmware(machine: *mut c_void, path: *const c_char) -> bool;
    fn rvvm_run_eventloop();
    fn rvvm_reset_machine(machine: *mut c_void, reset: bool);
    fn rvvm_machine_powered(machine: *mut c_void) -> bool;
    fn rvvm_free_machine(machine: *mut c_void);
    fn agent_board_init(machine: *mut c_void) -> bool;
    fn agent_serial_stdio_init(machine: *mut c_void) -> bool;
    fn agent_serial_file_init(machine: *mut c_void, path: *const c_char, limit: u64) -> bool;
    fn agent_disk_init(machine: *mut c_void, path: *const c_char, writeback: bool) -> bool;
    fn agent_net_init(machine: *mut c_void, control_port: u16) -> bool;
    fn agent_shim_had_io_error() -> bool;
    fn agent_shim_reset_io_error();
    fn agent_rvvm_pinned_commit() -> *const c_char;
}

struct EngineGuard;
impl EngineGuard {
    fn acquire() -> Result<Self> {
        if ENGINE_ACTIVE.swap(true, Ordering::AcqRel) {
            Err(Error::new(
                ErrorCode::Busy,
                "only one RVVM machine may run in an agent-vm process",
            ))
        } else {
            Ok(Self)
        }
    }
}
impl Drop for EngineGuard {
    fn drop(&mut self) {
        ENGINE_ACTIVE.store(false, Ordering::Release);
    }
}

struct Machine {
    pointer: NonNull<c_void>,
    /// Where the embedded firmware image was materialized so librvvm can re-read it.
    firmware_file: Option<PathBuf>,
    _not_send_or_sync: PhantomData<Rc<()>>,
}

impl Machine {
    fn new(config: &RunConfig, disk: &Path, control_port: u16) -> Result<Self> {
        // SAFETY: ABI check has no preconditions.
        if !unsafe { rvvm_check_abi(RVVM_ABI_VERSION) } {
            return Err(Error::new(
                ErrorCode::Backend,
                "librvvm ABI mismatch; rebuild against the pinned commit",
            ));
        }
        let isa = CString::new("rv64").unwrap();
        let memory = config
            .hardware
            .memory_mib
            .checked_mul(1024 * 1024)
            .ok_or_else(|| Error::new(ErrorCode::Configuration, "memory size overflow"))?
            as usize;
        // SAFETY: isa is a valid C string and memory/hart counts are validated profile values.
        let pointer = NonNull::new(unsafe {
            rvvm_create_machine(memory, config.hardware.cpus as usize, isa.as_ptr())
        })
        .ok_or_else(|| Error::new(ErrorCode::Backend, "rvvm_create_machine failed"))?;
        let mut machine = Self {
            pointer,
            firmware_file: None,
            _not_send_or_sync: PhantomData,
        };
        machine.initialize(config, disk, control_port)?;
        Ok(machine)
    }

    fn pointer(&self) -> *mut c_void {
        self.pointer.as_ptr()
    }

    fn initialize(&mut self, config: &RunConfig, disk: &Path, control_port: u16) -> Result<()> {
        // SAFETY: machine is live; all strings remain alive for each synchronous call.
        unsafe {
            agent_shim_reset_io_error();
        }
        // SAFETY: machine is a valid pointer owned by self.
        if !unsafe { agent_board_init(self.pointer()) } {
            return Err(backend("RISC-V board initialization failed"));
        }
        match config.console {
            ConsoleMode::Stdio => {
                // SAFETY: machine is live and stdio is process-owned by RVVM's terminal adapter.
                if !unsafe { agent_serial_stdio_init(self.pointer()) } {
                    return Err(backend("stdio serial initialization failed"));
                }
            }
            ConsoleMode::File => {
                if let Some(parent) = config
                    .console_log
                    .parent()
                    .filter(|parent| !parent.as_os_str().is_empty())
                {
                    std::fs::create_dir_all(parent)
                        .map_err(|e| Error::io("create console log directory", e))?;
                }
                let path = path_cstring(&config.console_log)?;
                // SAFETY: path is a valid C string; ownership transfers only on successful device registration.
                if !unsafe {
                    agent_serial_file_init(self.pointer(), path.as_ptr(), config.console_log_limit)
                } {
                    return Err(backend(&format!(
                        "file serial initialization failed for console log {}",
                        config.console_log.display()
                    )));
                }
            }
        }
        let disk_path = path_cstring(disk)?;
        // SAFETY: disk_path is UTF-8 on Windows/native bytes on Unix and remains live for the call.
        if !unsafe {
            agent_disk_init(
                self.pointer(),
                disk_path.as_ptr(),
                config.hardware.disk_writeback,
            )
        } {
            return Err(backend("exclusive NVMe work disk initialization failed"));
        }
        if config.network != NetworkMode::Off {
            // SAFETY: the private control forward is bound before the NIC starts its TAP thread.
            if !unsafe { agent_net_init(self.pointer(), control_port) } {
                return Err(backend(
                    "user-mode network or private control forward failed",
                ));
            }
        }
        if FIRMWARE.is_empty() {
            return Err(Error::new(
                ErrorCode::Integrity,
                "embedded firmware is empty",
            ));
        }
        if FIRMWARE.len() > config.hardware.memory_mib as usize * 1024 * 1024 {
            return Err(Error::new(
                ErrorCode::Integrity,
                "firmware exceeds guest RAM",
            ));
        }
        // The firmware has to be loadable from a file, not only copied into RAM once:
        // librvvm's reset path re-reads `machine->fw_file` to put the cold-boot image back at
        // the reset vector. Copying bytes into RAM ourselves leaves a machine that "resets" into
        // whatever the first boot left behind, which is why a guest `reboot` used to hang with
        // no further console output. `rvvm_load_firmware` keeps the handle open for the life of
        // the machine; `rvvm_start_machine` performs the first load.
        self.firmware_file = firmware_image()?;
        if let Some(path) = &self.firmware_file {
            let path = path_cstring(path)?;
            // SAFETY: the machine is live and the path is a valid C string for the call.
            if !unsafe { rvvm_load_firmware(self.pointer(), path.as_ptr()) } {
                return Err(backend(&format!(
                    "loading firmware image {} failed",
                    self.firmware_file.as_ref().expect("present").display()
                )));
            }
        } else {
            eprintln!(
                "agent-vm: no writable place for the firmware image; falling back to a one-time \
                 RAM copy, so a guest-initiated reboot will not come back up"
            );
            // SAFETY: firmware is a valid immutable slice and destination is the guest RAM base.
            if !unsafe {
                rvvm_write_ram(
                    self.pointer(),
                    0x80000000,
                    FIRMWARE.as_ptr().cast(),
                    FIRMWARE.len(),
                )
            } {
                return Err(backend("firmware does not fit guest RAM"));
            }
        }
        // SAFETY: options are valid for this live machine and are set before start.
        // The code cache is per vCPU and is committed host memory; 0 asks for RVVM's own default.
        let jit_cache = if config.hardware.jit_cache_mib == 0 {
            16 * 1024 * 1024
        } else {
            config.hardware.jit_cache_mib * 1024 * 1024
        };
        if !unsafe { rvvm_set_opt(self.pointer(), RVVM_OPT_JIT, 1) }
            || !unsafe { rvvm_set_opt(self.pointer(), RVVM_OPT_JIT_CACHE, jit_cache) }
        {
            return Err(backend("failed to configure RVJIT"));
        }
        Ok(())
    }

    fn start(&mut self) -> Result<()> {
        // SAFETY: fully initialized live machine, started exactly once.
        if unsafe { rvvm_start_machine(self.pointer()) } {
            Ok(())
        } else {
            Err(backend("rvvm_start_machine failed"))
        }
    }
}

impl Drop for Machine {
    fn drop(&mut self) {
        // SAFETY: pointer is owned and freed exactly once after event loop and monitor stop.
        unsafe { rvvm_free_machine(self.pointer()) }
        // The image belongs to this machine only; librvvm closed the handle with it.
        if let Some(path) = &self.firmware_file {
            let _ = std::fs::remove_file(path);
        }
    }
}

struct EphemeralDisk(Option<PathBuf>);
impl Drop for EphemeralDisk {
    fn drop(&mut self) {
        if let Some(path) = &self.0 {
            let _ = std::fs::remove_file(path);
            let _ = std::fs::remove_file(crate::platform::lock_path(path));
        }
    }
}

pub fn run(config: &RunConfig) -> Result<RunReport> {
    config.validate()?;
    config.prepare_console_log()?;
    let _guard = EngineGuard::acquire()?;
    platform::preflight_host(&config.disk)?;
    let global_lock = config
        .settings_file
        .as_deref()
        .and_then(|path| path.parent())
        .unwrap_or_else(|| Path::new("."))
        .join("agent-vm.global.lock");
    let _global_guard = DiskLock::acquire_at(
        global_lock,
        "another agent-vm instance is already running; double-click attaches a root console instead",
    )?;
    CANCELLED.store(false, Ordering::Release);
    STOP_MONITOR.store(false, Ordering::Release);

    let actual_disk = if config.ephemeral {
        crate::config::ephemeral_path(&config.disk, std::process::id())
    } else {
        config.disk.clone()
    };
    let _ephemeral = EphemeralDisk(if config.ephemeral {
        Some(actual_disk.clone())
    } else {
        None
    });
    let created = if config.ephemeral || !actual_disk.exists() {
        disk::clone_image_sized(
            &config.image,
            &actual_disk,
            Some(config.hardware.disk_size_gib),
        )?;
        true
    } else {
        // Even without expansion, configuration can be smaller than the guest's used bytes.
        crate::capacity::validate_capacity(&actual_disk, config.hardware.disk_size_gib)?;
        disk::ensure_work_disk(&config.image, &actual_disk)?;
        false
    };
    if let Some(size) = config.expand_disk {
        disk::grow_image(&actual_disk, size)?;
    }
    let _disk_lock = DiskLock::acquire(&actual_disk)?;
    // Revalidate under the final boot lock so a concurrent resize cannot bypass the check.
    crate::capacity::validate_capacity(&actual_disk, config.hardware.disk_size_gib)?;
    if !config.ephemeral {
        if let Some(settings_file) = &config.settings_file {
            let settings = Settings::load(settings_file, false)?;
            if created || settings.disk.as_deref() != Some(config.disk.as_path()) {
                settings.persist_disk(&config.disk)?;
            }
        }
    }
    let control_port = if config.network == NetworkMode::On {
        reserve_control_port()?
    } else {
        0
    };
    let _instance = if control_port != 0 {
        Some(InstanceGuard::create(
            &config.instance_file,
            &config.ports_file,
            control_port,
            Some(&actual_disk),
        )?)
    } else {
        None
    };
    let mut machine = Machine::new(config, &actual_disk, control_port)?;
    machine.start()?;
    let publisher = if control_port != 0 {
        Some(Publisher::start(control_port, config.ports_file.clone())?)
    } else {
        None
    };
    let address = machine.pointer() as usize;
    let monitor = std::thread::Builder::new()
        .name("agent-vm-cancel".into())
        .spawn(move || {
            while !STOP_MONITOR.load(Ordering::Acquire) {
                if CANCELLED.load(Ordering::Acquire) {
                    // SAFETY: main thread joins this monitor before freeing the machine.
                    unsafe {
                        rvvm_reset_machine(address as *mut c_void, false);
                    }
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        })
        .map_err(|e| {
            Error::new(
                ErrorCode::Backend,
                format!("cannot start cancellation monitor: {}", e),
            )
        })?;
    let eventloop = std::thread::Builder::new()
        .name("agent-vm-service".into())
        .spawn(move || {
            // SAFETY: the machine outlives this service thread; it is freed only after join.
            unsafe { rvvm_run_eventloop() }
        })
        .map_err(|error| Error::io("start background VM service", error))?;
    install_cancel_handler()?;
    if config.attach_console && control_port != 0 {
        // Match WSL behavior: the persistent serial console remains visible during image setup.
        if created && config.console == ConsoleMode::File {
            eprintln!(
                "agent-vm: image boot output is in {}; SSH console attaches when ready",
                config.console_log.display()
            );
        }
        let mut settings = config.console_settings.clone().ok_or_else(|| {
            Error::new(
                ErrorCode::Configuration,
                "console requires its initial settings",
            )
        })?;
        settings.disk = Some(config.disk.clone());
        let serial_stop = Arc::new(AtomicBool::new(false));
        let serial_thread = if created {
            let path = config.console_log.clone();
            let stop = Arc::clone(&serial_stop);
            std::thread::Builder::new()
                .name("agent-vm-serial-console".into())
                .spawn(move || crate::console::mirror_serial(&path, &stop))
                .ok()
        } else {
            None
        };
        if let Err(error) = crate::console::run(&settings) {
            eprintln!(
                "agent-vm: console closed: {}; VM remains running",
                error.message
            );
        }
        serial_stop.store(true, Ordering::Release);
        if let Some(thread) = serial_thread {
            let _ = thread.join();
        }
    } else {
        eprintln!("agent-vm: service running; root console: ssh root@127.0.0.1");
    }
    let _ = eventloop.join();
    CANCELLED.store(true, Ordering::Release);
    STOP_MONITOR.store(true, Ordering::Release);
    monitor
        .join()
        .map_err(|_| Error::new(ErrorCode::Backend, "cancellation monitor panicked"))?;
    // SAFETY: event loop has stopped and monitor is joined.
    let powered = unsafe { rvvm_machine_powered(machine.pointer()) };
    drop(publisher);
    drop(machine);
    // SAFETY: global diagnostic flag remains valid after machine cleanup.
    if unsafe { agent_shim_had_io_error() } {
        return Err(Error::new(
            ErrorCode::Io,
            "serial log I/O failed; inspect host storage and permissions",
        ));
    }
    if powered && !CANCELLED.load(Ordering::Acquire) {
        return Err(backend(
            "RVVM event loop returned while the machine remained powered",
        ));
    }
    Ok(RunReport {
        disk: actual_disk,
        created,
        ephemeral: config.ephemeral,
        interrupted: CANCELLED.load(Ordering::Acquire),
    })
}

fn reserve_control_port() -> Result<u16> {
    use std::net::{Ipv4Addr, SocketAddrV4, TcpListener};
    let reservation = TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0))
        .map_err(|error| Error::io("reserve private control port", error))?;
    let port = reservation
        .local_addr()
        .map_err(|error| Error::io("read private control port", error))?
        .port();
    drop(reservation);
    Ok(port)
}

fn backend(message: &str) -> Error {
    Error::new(ErrorCode::Backend, message)
}

/// Materialize the embedded firmware image at a path, because a reset re-loads it from there.
///
/// Candidates: beside the executable (that is where the tool already writes its config), then the
/// system temporary directory. Returns `None` when neither is writable, in which case the caller
/// falls back to a one-time RAM copy.
fn firmware_image() -> Result<Option<PathBuf>> {
    let name = format!("agent-vm-{}.fw.bin", crate::VERSION);
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(directory) = exe.parent() {
            candidates.push(directory.join(&name));
        }
    }
    candidates.push(std::env::temp_dir().join(&name));
    for path in candidates {
        if let Ok(metadata) = std::fs::metadata(&path) {
            // A same-length leftover is only reusable if it is this exact image.
            if metadata.len() == FIRMWARE.len() as u64
                && std::fs::read(&path).is_ok_and(|bytes| bytes == FIRMWARE)
            {
                return Ok(Some(path));
            }
        }
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if std::fs::write(&path, FIRMWARE).is_ok() {
            return Ok(Some(path));
        }
    }
    Ok(None)
}

#[cfg(unix)]
fn path_cstring(path: &Path) -> Result<CString> {
    use std::os::unix::ffi::OsStrExt;
    CString::new(path.as_os_str().as_bytes())
        .map_err(|_| Error::new(ErrorCode::Configuration, "path contains an embedded NUL"))
}
#[cfg(windows)]
fn path_cstring(path: &Path) -> Result<CString> {
    let value = path.to_str().ok_or_else(|| {
        Error::new(
            ErrorCode::Unsupported,
            "Windows path contains unpaired UTF-16 surrogate",
        )
    })?;
    CString::new(value)
        .map_err(|_| Error::new(ErrorCode::Configuration, "path contains an embedded NUL"))
}

#[cfg(unix)]
fn install_cancel_handler() -> Result<()> {
    unsafe extern "C" fn handler(_signal: c_int) {
        CANCELLED.store(true, Ordering::Release);
    }
    unsafe extern "C" {
        fn signal(signal: c_int, handler: usize) -> usize;
    }
    const SIGINT: c_int = 2;
    const SIGTERM: c_int = 15;
    const SIG_ERR: usize = usize::MAX;
    // SAFETY: handler has C signal ABI and only performs an atomic store.
    if unsafe { signal(SIGINT, handler as *const () as usize) } == SIG_ERR
        || unsafe { signal(SIGTERM, handler as *const () as usize) } == SIG_ERR
    {
        return Err(backend("failed to install Ctrl-C/termination handlers"));
    }
    Ok(())
}

#[cfg(windows)]
fn install_cancel_handler() -> Result<()> {
    unsafe extern "system" fn handler(kind: u32) -> i32 {
        if kind == 0 || kind == 1 {
            CANCELLED.store(true, Ordering::Release);
            1
        } else {
            0
        }
    }
    unsafe extern "system" {
        fn SetConsoleCtrlHandler(handler: unsafe extern "system" fn(u32) -> i32, add: i32) -> i32;
    }
    // SAFETY: handler has the required ABI and static lifetime.
    if unsafe { SetConsoleCtrlHandler(handler, 1) } == 0 {
        Err(Error::io(
            "install console control handler",
            std::io::Error::last_os_error(),
        ))
    } else {
        Ok(())
    }
}

#[allow(dead_code)]
fn pinned_commit() -> String {
    // SAFETY: shim returns a static NUL-terminated string.
    unsafe { CStr::from_ptr(agent_rvvm_pinned_commit()) }
        .to_string_lossy()
        .into_owned()
}
