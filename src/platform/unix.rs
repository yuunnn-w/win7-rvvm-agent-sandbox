// SPDX-License-Identifier: GPL-3.0-only
use crate::error::{Error, Result};
use std::fs::File;
use std::path::{Path, PathBuf};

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

fn existing_ancestor(path: &Path) -> Result<PathBuf> {
    let mut current = path;
    loop {
        if current.exists() {
            return Ok(current.to_path_buf());
        }
        current = current.parent().ok_or_else(|| {
            Error::new(
                crate::error::ErrorCode::Configuration,
                format!("no existing ancestor for {}", path.display()),
            )
        })?;
    }
}
