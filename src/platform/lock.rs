// SPDX-License-Identifier: GPL-3.0-only
use crate::error::{Error, ErrorCode, Result};
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub struct DiskLock {
    file: File,
}

impl DiskLock {
    pub fn acquire(disk: &Path) -> Result<Self> {
        Self::acquire_at(
            lock_path(disk),
            &format!("disk is in use: {}", disk.display()),
        )
    }

    pub fn acquire_at(path: PathBuf, message: &str) -> Result<Self> {
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            std::fs::create_dir_all(parent)
                .map_err(|e| Error::io(format!("create lock directory {}", parent.display()), e))?;
        }
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .map_err(|e| Error::io(format!("open disk lock {}", path.display()), e))?;
        lock_file(&file).map_err(|e| {
            if e.raw_os_error().map(is_contended).unwrap_or(false) {
                Error::new(ErrorCode::Busy, message)
            } else {
                Error::io(format!("lock {}", path.display()), e)
            }
        })?;
        Ok(Self { file })
    }
}

impl Drop for DiskLock {
    fn drop(&mut self) {
        let _ = unlock_file(&self.file);
    }
}

pub fn lock_path(disk: &Path) -> PathBuf {
    let mut value = disk.as_os_str().to_os_string();
    value.push(".lock");
    PathBuf::from(value)
}

#[cfg(unix)]
fn lock_file(file: &File) -> std::io::Result<()> {
    use std::os::fd::AsRawFd;
    use std::os::raw::c_int;
    unsafe extern "C" {
        fn flock(fd: c_int, operation: c_int) -> c_int;
    }
    const LOCK_EX: c_int = 2;
    const LOCK_NB: c_int = 4;
    // SAFETY: the descriptor remains open; flock locks the open file description,
    // including against another descriptor in this same process.
    let result = unsafe { flock(file.as_raw_fd(), LOCK_EX | LOCK_NB) };
    if result == -1 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(unix)]
fn unlock_file(file: &File) -> std::io::Result<()> {
    use std::os::fd::AsRawFd;
    use std::os::raw::c_int;
    unsafe extern "C" {
        fn flock(fd: c_int, operation: c_int) -> c_int;
    }
    const LOCK_UN: c_int = 8;
    // SAFETY: the descriptor remains open and refers to the previously locked file.
    let result = unsafe { flock(file.as_raw_fd(), LOCK_UN) };
    if result == -1 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(unix)]
fn is_contended(code: i32) -> bool {
    code == 11 || code == 13 || code == 35
}

#[cfg(windows)]
#[repr(C)]
struct Overlapped {
    internal: usize,
    internal_high: usize,
    offset: u32,
    offset_high: u32,
    event: *mut std::ffi::c_void,
}

#[cfg(windows)]
unsafe extern "system" {
    fn LockFileEx(
        file: *mut std::ffi::c_void,
        flags: u32,
        reserved: u32,
        low: u32,
        high: u32,
        overlapped: *mut Overlapped,
    ) -> i32;
    fn UnlockFileEx(
        file: *mut std::ffi::c_void,
        reserved: u32,
        low: u32,
        high: u32,
        overlapped: *mut Overlapped,
    ) -> i32;
}

#[cfg(windows)]
fn lock_file(file: &File) -> std::io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    let mut overlapped = Overlapped {
        internal: 0,
        internal_high: 0,
        offset: 0,
        offset_high: 0,
        event: std::ptr::null_mut(),
    };
    // SAFETY: valid open handle and Overlapped, synchronous non-overlapped lock request.
    let result = unsafe {
        LockFileEx(
            file.as_raw_handle(),
            0x2 | 0x1,
            0,
            u32::MAX,
            u32::MAX,
            &mut overlapped,
        )
    };
    if result == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(windows)]
fn unlock_file(file: &File) -> std::io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    let mut overlapped = Overlapped {
        internal: 0,
        internal_high: 0,
        offset: 0,
        offset_high: 0,
        event: std::ptr::null_mut(),
    };
    // SAFETY: valid open handle and matching lock range.
    let result =
        unsafe { UnlockFileEx(file.as_raw_handle(), 0, u32::MAX, u32::MAX, &mut overlapped) };
    if result == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[cfg(windows)]
fn is_contended(code: i32) -> bool {
    code == 32 || code == 33
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn global_lock_rejects_another_vm_and_releases_on_drop() {
        let path =
            std::env::temp_dir().join(format!("agent-vm-global-{}.lock", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let first = DiskLock::acquire_at(path.clone(), "another VM").unwrap();
        assert!(DiskLock::acquire_at(path.clone(), "another VM").is_err());
        drop(first);
        assert!(DiskLock::acquire_at(path.clone(), "another VM").is_ok());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn second_lock_is_rejected_and_first_can_be_reacquired() {
        let root = std::env::temp_dir().join(format!("agent-vm-lock-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let disk = root.join("disk.img");
        std::fs::write(&disk, b"test").unwrap();
        let first = DiskLock::acquire(&disk).unwrap();
        assert_eq!(DiskLock::acquire(&disk).unwrap_err().code, ErrorCode::Busy);
        drop(first);
        let second = DiskLock::acquire(&disk).unwrap();
        drop(second);
        std::fs::remove_dir_all(root).unwrap();
    }
}
