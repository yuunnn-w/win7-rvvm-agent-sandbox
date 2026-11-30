// SPDX-License-Identifier: GPL-3.0-only
use crate::error::{Error, Result};
use crate::platform::existing_ancestor;
use std::ffi::c_int;
use std::fs::File;
use std::path::Path;

pub fn allocated_size(path: &Path) -> Result<u64> {
    use std::os::unix::fs::MetadataExt;
    let metadata =
        std::fs::metadata(path).map_err(|e| Error::io(format!("stat {}", path.display()), e))?;
    Ok(metadata.blocks().saturating_mul(512))
}

pub fn available_space(path: &Path) -> Result<u64> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let existing = existing_ancestor(path)?;
    let cpath = CString::new(existing.as_os_str().as_bytes()).map_err(|_| {
        Error::new(
            crate::error::ErrorCode::Configuration,
            "path contains an embedded NUL",
        )
    })?;
    // statvfs layout is platform-owned; use the libc declaration for Linux targets.
    #[cfg(target_os = "linux")]
    #[repr(C)]
    struct Statvfs {
        bsize: u64,
        frsize: u64,
        blocks: u64,
        bfree: u64,
        bavail: u64,
        files: u64,
        ffree: u64,
        favail: u64,
        fsid: u64,
        flag: u64,
        namemax: u64,
        __spare: [i32; 6],
    }
    #[cfg(target_os = "linux")]
    unsafe extern "C" {
        fn statvfs(path: *const i8, output: *mut Statvfs) -> i32;
    }
    #[cfg(target_os = "linux")]
    {
        let mut value = std::mem::MaybeUninit::<Statvfs>::uninit();
        // SAFETY: cpath is NUL terminated and output points to sufficient writable storage.
        let result = unsafe { statvfs(cpath.as_ptr(), value.as_mut_ptr()) };
        if result != 0 {
            return Err(Error::io(
                format!("query free space for {}", existing.display()),
                std::io::Error::last_os_error(),
            ));
        }
        // SAFETY: statvfs returned success and initialized the structure.
        let value = unsafe { value.assume_init() };
        Ok(value.bavail.saturating_mul(value.frsize))
    }
    #[cfg(not(target_os = "linux"))]
    Err(Error::new(
        crate::error::ErrorCode::Unsupported,
        "free-space preflight is currently implemented for Linux and Windows",
    ))
}

pub fn make_sparse(_file: &File) -> Result<()> {
    Ok(())
}

pub fn preflight_host(_path: &Path) -> Result<()> {
    Ok(())
}

/// Whether a process id is no longer running: `kill(pid, 0)` reports ESRCH once it is gone.
/// EPERM means the process exists but belongs to someone else, which counts as running.
pub fn process_exited(pid: u32) -> bool {
    const ESRCH: i32 = 3;
    let target = c_int::try_from(pid).unwrap_or(0);
    if target <= 0 {
        return true;
    }
    // SAFETY: signal 0 performs error checking only and does not deliver a signal.
    unsafe {
        extern "C" {
            fn kill(pid: c_int, signal: c_int) -> c_int;
        }
        kill(target, 0) != 0 && std::io::Error::last_os_error().raw_os_error() == Some(ESRCH)
    }
}

/// POSIX has no mandatory share modes, so a plain read open is already shareable.
pub fn open_shared_read(path: &Path) -> Result<File> {
    File::open(path)
        .map_err(|error| Error::io(format!("open {} for reading", path.display()), error))
}

/// Ends this process. The Windows path has to ask the OS directly because a VM process
/// that finished its own shutdown has been measured hanging in the C runtime exit path
/// (see `docs/TROUBLESHOOTING.md`); on Unix the ordinary process exit is used, which has
/// never shown that behaviour.
pub fn terminate_self(code: i32) -> ! {
    std::process::exit(code)
}
