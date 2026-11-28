// SPDX-License-Identifier: GPL-3.0-only
use crate::config::{ConsoleMode, NetworkMode, RunConfig};
use crate::disk;
use crate::engine::RunReport;
use crate::error::{Error, ErrorCode, Result};
use crate::platform::{self, DiskLock};
use std::ffi::{CStr, CString};
use std::marker::PhantomData;
use std::os::raw::{c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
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
    fn rvvm_run_eventloop();
    fn rvvm_reset_machine(machine: *mut c_void, reset: bool);
    fn rvvm_machine_powered(machine: *mut c_void) -> bool;
    fn rvvm_free_machine(machine: *mut c_void);
    fn agent_board_init(machine: *mut c_void) -> bool;
    fn agent_serial_stdio_init(machine: *mut c_void) -> bool;
    fn agent_serial_file_init(machine: *mut c_void, path: *const c_char, limit: u64) -> bool;
    fn agent_disk_init(machine: *mut c_void, path: *const c_char) -> bool;
    fn agent_net_init(machine: *mut c_void, mode: u32, forward: *const c_char) -> bool;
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
    _not_send_or_sync: PhantomData<Rc<()>>,
}

impl Machine {
    fn new(config: &RunConfig, disk: &Path) -> Result<Self> {
        // SAFETY: ABI check has no preconditions.
        if !unsafe { rvvm_check_abi(RVVM_ABI_VERSION) } {
            return Err(Error::new(
                ErrorCode::Backend,
                "librvvm ABI mismatch; rebuild against the pinned commit",
            ));
        }
        let isa = CString::new("rv64").unwrap();
        let memory = config
            .profile
            .memory_mib()
            .checked_mul(1024 * 1024)
            .ok_or_else(|| Error::new(ErrorCode::Configuration, "memory size overflow"))?
            as usize;
        // SAFETY: isa is a valid C string and memory/hart counts are validated profile values.
        let pointer = NonNull::new(unsafe {
            rvvm_create_machine(memory, config.profile.vcpus() as usize, isa.as_ptr())
        })
        .ok_or_else(|| Error::new(ErrorCode::Backend, "rvvm_create_machine failed"))?;
        let mut machine = Self {
            pointer,
            _not_send_or_sync: PhantomData,
        };
        machine.initialize(config, disk)?;
        Ok(machine)
    }

    fn pointer(&self) -> *mut c_void {
        self.pointer.as_ptr()
    }

    fn initialize(&mut self, config: &RunConfig, disk: &Path) -> Result<()> {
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
                if let Some(parent) = config.console_log.parent() {
                    std::fs::create_dir_all(parent)
                        .map_err(|e| Error::io("create console log directory", e))?;
                }
                let path = path_cstring(&config.console_log)?;
                // SAFETY: path is a valid C string; ownership transfers only on successful device registration.
                if !unsafe {
                    agent_serial_file_init(self.pointer(), path.as_ptr(), config.console_log_limit)
                } {
                    return Err(backend("file serial initialization failed"));
                }
            }
        }
        let disk_path = path_cstring(disk)?;
        // SAFETY: disk_path is UTF-8 on Windows/native bytes on Unix and remains live for the call.
        if !unsafe { agent_disk_init(self.pointer(), disk_path.as_ptr()) } {
            return Err(backend("exclusive NVMe work disk initialization failed"));
        }
        if config.network != NetworkMode::Off {
            let mode = match config.network {
                NetworkMode::Nat => 0,
                NetworkMode::Isolated => 1,
                NetworkMode::Off => unreachable!(),
            };
            let endpoint = config
                .ssh
                .as_ref()
                .ok_or_else(|| Error::new(ErrorCode::Configuration, "missing SSH endpoint"))?;
            let forward = CString::new(endpoint.forward_spec()).unwrap();
            // SAFETY: forward is a valid C string; policy is installed before the TAP thread starts.
            if !unsafe { agent_net_init(self.pointer(), mode, forward.as_ptr()) } {
                return Err(backend(
                    "network initialization failed; refusing insecure fallback",
                ));
            }
        }
        if FIRMWARE.is_empty() {
            return Err(Error::new(
                ErrorCode::Integrity,
                "embedded firmware is empty",
            ));
        }
        if FIRMWARE.len() > config.profile.memory_mib() as usize * 1024 * 1024 {
            return Err(Error::new(
                ErrorCode::Integrity,
                "firmware exceeds guest RAM",
            ));
        }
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
        // SAFETY: options are valid for this live machine and are set before start.
        if !unsafe { rvvm_set_opt(self.pointer(), RVVM_OPT_JIT, 1) }
            || !unsafe {
                rvvm_set_opt(
                    self.pointer(),
                    RVVM_OPT_JIT_CACHE,
                    config.profile.jit_cache_mib() * 1024 * 1024,
                )
            }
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
    let _guard = EngineGuard::acquire()?;
    platform::preflight_host(&config.disk)?;
    if platform::available_space(config.disk.parent().unwrap_or_else(|| Path::new(".")))?
        < 64 * 1024 * 1024
    {
        return Err(Error::new(
            ErrorCode::Io,
            "less than 64 MiB host free space; refusing to start a writable VM",
        ));
    }
    CANCELLED.store(false, Ordering::Release);
    STOP_MONITOR.store(false, Ordering::Release);

    let mut actual_disk = config.disk.clone();
    let mut ephemeral = EphemeralDisk(None);
    if config.ephemeral {
        actual_disk = unique_ephemeral(&config.disk);
        disk::clone_image(&config.template, &actual_disk)?;
        ephemeral.0 = Some(actual_disk.clone());
    }
    let created = if config.ephemeral {
        true
    } else {
        disk::ensure_work_disk(&config.template, &actual_disk)?
    };
    let _disk_lock = DiskLock::acquire(&actual_disk)?;
    let mut machine = Machine::new(config, &actual_disk)?;
    machine.start()?;
    install_cancel_handler()?;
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
    // SAFETY: process contains one active machine guarded by EngineGuard.
    unsafe {
        rvvm_run_eventloop();
    }
    STOP_MONITOR.store(true, Ordering::Release);
    monitor
        .join()
        .map_err(|_| Error::new(ErrorCode::Backend, "cancellation monitor panicked"))?;
    // SAFETY: event loop has stopped and monitor is joined.
    let powered = unsafe { rvvm_machine_powered(machine.pointer()) };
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

fn backend(message: &str) -> Error {
    Error::new(ErrorCode::Backend, message)
}

fn unique_ephemeral(path: &Path) -> PathBuf {
    let mut value = path.as_os_str().to_os_string();
    value.push(format!(".ephemeral-{}", std::process::id()));
    PathBuf::from(value)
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
