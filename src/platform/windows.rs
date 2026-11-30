// SPDX-License-Identifier: GPL-3.0-only
use crate::error::{Error, ErrorCode, Result};
use crate::platform::existing_ancestor;
use std::fs::File;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;

unsafe extern "system" {
    fn CreateFileW(
        path: *const u16,
        access: u32,
        share: u32,
        security: *mut core::ffi::c_void,
        disposition: u32,
        flags: u32,
        template: *mut core::ffi::c_void,
    ) -> *mut core::ffi::c_void;
    fn TerminateProcess(process: *mut core::ffi::c_void, code: u32) -> i32;
    fn OpenProcess(access: u32, inherit: i32, process_id: u32) -> *mut core::ffi::c_void;
    fn GetExitCodeProcess(process: *mut core::ffi::c_void, code: *mut u32) -> i32;
    fn CloseHandle(handle: *mut core::ffi::c_void) -> i32;
    fn GetDiskFreeSpaceExW(
        path: *const u16,
        available: *mut u64,
        total: *mut u64,
        free: *mut u64,
    ) -> i32;
    fn GetCompressedFileSizeW(path: *const u16, high: *mut u32) -> u32;
    fn MoveFileExW(existing: *const u16, destination: *const u16, flags: u32) -> i32;
    fn DeviceIoControl(
        file: *mut core::ffi::c_void,
        code: u32,
        input: *mut core::ffi::c_void,
        input_size: u32,
        output: *mut core::ffi::c_void,
        output_size: u32,
        returned: *mut u32,
        overlapped: *mut core::ffi::c_void,
    ) -> i32;
    fn GetVolumePathNameW(path: *const u16, volume: *mut u16, size: u32) -> i32;
    fn GetVolumeInformationW(
        root: *const u16,
        name: *mut u16,
        name_size: u32,
        serial: *mut u32,
        max_component: *mut u32,
        flags: *mut u32,
        fs: *mut u16,
        fs_size: u32,
    ) -> i32;
    fn VirtualAlloc(
        address: *mut core::ffi::c_void,
        size: usize,
        kind: u32,
        protect: u32,
    ) -> *mut core::ffi::c_void;
    fn VirtualProtect(
        address: *mut core::ffi::c_void,
        size: usize,
        protect: u32,
        old: *mut u32,
    ) -> i32;
    fn VirtualFree(address: *mut core::ffi::c_void, size: usize, kind: u32) -> i32;
}

/// Open a file for reading the way the emulator does: readable by others at the same time.
///
/// `std::fs::File::open` shares only for reading on Windows, so the console mirror's handle
/// blocked the emulator from re-opening its own serial log for writing - a VM start after a
/// stop failed on nothing but our own file handle.
pub fn open_shared_read(path: &Path) -> Result<File> {
    const GENERIC_READ: u32 = 0x8000_0000;
    const FILE_SHARE_READ_WRITE_DELETE: u32 = 0x1 | 0x2 | 0x4;
    const OPEN_EXISTING: u32 = 3;
    const FILE_ATTRIBUTE_NORMAL: u32 = 0x80;
    let wide = wide(path)?;
    // SAFETY: `wide` is NUL terminated; the handle is either wrapped into an owning File or
    // closed on every error path below.
    unsafe {
        let handle = CreateFileW(
            wide.as_ptr(),
            GENERIC_READ,
            FILE_SHARE_READ_WRITE_DELETE,
            core::ptr::null_mut(),
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            core::ptr::null_mut(),
        );
        if handle.is_null() || handle as isize == -1 {
            return Err(Error::io(
                format!("open {} for shared reading", path.display()),
                std::io::Error::last_os_error(),
            ));
        }
        use std::os::windows::io::FromRawHandle;
        Ok(File::from_raw_handle(handle))
    }
}

/// Whether a process id is no longer running.
///
/// PROCESS_QUERY_LIMITED_INFORMATION (0x1000) works for a detached child regardless of the
/// access token it was started with; OpenProcess failing with ERROR_INVALID_PARAMETER (87) means
/// the id is not in use. A process that has exited reports a real exit code instead of the
/// STILL_ACTIVE sentinel (259), which is exactly the moment its handles - the work disk, its
/// serial log, the locks - are gone.
pub fn process_exited(pid: u32) -> bool {
    const QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const STILL_ACTIVE: u32 = 259;
    const ERROR_INVALID_PARAMETER: i32 = 87;
    unsafe {
        let handle = OpenProcess(QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return std::io::Error::last_os_error().raw_os_error() == Some(ERROR_INVALID_PARAMETER);
        }
        let mut code = 0u32;
        let queried = GetExitCodeProcess(handle, &mut code);
        CloseHandle(handle);
        // A failed query or a real exit code both mean it is not running any more.
        queried == 0 || code != STILL_ACTIVE
    }
}

/// Ends this process immediately, without running the C runtime's exit handlers.
///
/// Measured on Windows: after the guest powered off, the VM process had already removed
/// its instance record but stayed alive as a thread spinning at a full core, and neither
/// `taskkill /F` nor `Stop-Process -Force` could end it — so it kept holding the disk and
/// global locks and made the next `start` fail with Busy. The shutdown report is flushed
/// by the caller before this runs, and there is nothing left to clean up.
pub fn terminate_self(code: i32) -> ! {
    // SAFETY: -1 is the current-process pseudo-handle, which TerminateProcess accepts.
    // If it somehow returns or fails, the normal exit path below still ends the process.
    unsafe {
        TerminateProcess(-1_isize as *mut core::ffi::c_void, code as u32);
    }
    std::process::exit(code)
}

fn wide(path: &Path) -> Result<Vec<u16>> {
    let mut value: Vec<u16> = path.as_os_str().encode_wide().collect();
    if value.contains(&0) {
        return Err(Error::new(
            ErrorCode::Configuration,
            "path contains an embedded NUL",
        ));
    }
    value.push(0);
    Ok(value)
}

pub fn replace_file(source: &Path, destination: &Path) -> Result<()> {
    let source = wide(source)?;
    let destination = wide(destination)?;
    // MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH; available on Win7.
    let result = unsafe { MoveFileExW(source.as_ptr(), destination.as_ptr(), 0x1 | 0x8) };
    if result == 0 {
        Err(Error::io(
            "atomically replace file",
            std::io::Error::last_os_error(),
        ))
    } else {
        Ok(())
    }
}

pub fn allocated_size(path: &Path) -> Result<u64> {
    let path = wide(path)?;
    let mut high = 0u32;
    // SAFETY: valid NUL-terminated path and writable high DWORD.
    let low = unsafe { GetCompressedFileSizeW(path.as_ptr(), &mut high) };
    if low == u32::MAX {
        let error = std::io::Error::last_os_error();
        if error.raw_os_error() != Some(0) {
            return Err(Error::io("query allocated file size", error));
        }
    }
    Ok(((high as u64) << 32) | low as u64)
}

pub fn available_space(path: &Path) -> Result<u64> {
    let path = wide(&existing_ancestor(path)?)?;
    let mut available = 0u64;
    // SAFETY: valid path and writable output; null optional outputs are permitted by Win32.
    let result = unsafe {
        GetDiskFreeSpaceExW(
            path.as_ptr(),
            &mut available,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if result == 0 {
        Err(Error::io(
            "query free disk space",
            std::io::Error::last_os_error(),
        ))
    } else {
        Ok(available)
    }
}

pub fn make_sparse(file: &File) -> Result<()> {
    let mut returned = 0u32;
    // SAFETY: valid file handle; FSCTL_SET_SPARSE accepts null input/output on Win7.
    let result = unsafe {
        DeviceIoControl(
            file.as_raw_handle(),
            0x000900C4,
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
            0,
            &mut returned,
            std::ptr::null_mut(),
        )
    };
    if result == 0 {
        Err(Error::io(
            "mark work disk sparse (NTFS is required)",
            std::io::Error::last_os_error(),
        ))
    } else {
        Ok(())
    }
}

pub fn preflight_host(path: &Path) -> Result<()> {
    let path = wide(&existing_ancestor(path)?)?;
    let mut root = [0u16; 260];
    // SAFETY: fixed-size UTF-16 buffers have the sizes passed to Win32.
    if unsafe { GetVolumePathNameW(path.as_ptr(), root.as_mut_ptr(), root.len() as u32) } == 0 {
        return Err(Error::io(
            "resolve volume path",
            std::io::Error::last_os_error(),
        ));
    }
    let mut filesystem = [0u16; 32];
    // SAFETY: root and filesystem are valid writable UTF-16 buffers.
    if unsafe {
        GetVolumeInformationW(
            root.as_ptr(),
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            filesystem.as_mut_ptr(),
            filesystem.len() as u32,
        )
    } == 0
    {
        return Err(Error::io(
            "identify filesystem",
            std::io::Error::last_os_error(),
        ));
    }
    let end = filesystem
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(filesystem.len());
    let name = String::from_utf16_lossy(&filesystem[..end]);
    if !name.eq_ignore_ascii_case("NTFS") {
        return Err(Error::new(
            ErrorCode::Unsupported,
            format!(
                "{} is not supported; an NTFS work directory is required",
                name
            ),
        ));
    }
    // SAFETY: reserve/commit one RW page, transition it to RX, and release exactly once.
    let page = unsafe { VirtualAlloc(std::ptr::null_mut(), 4096, 0x1000 | 0x2000, 0x04) };
    if page.is_null() {
        return Err(Error::new(
            ErrorCode::Backend,
            "JIT memory allocation failed; check security software and DEP policy",
        ));
    }
    let mut old = 0u32;
    let protected = unsafe { VirtualProtect(page, 4096, 0x20, &mut old) };
    let freed = unsafe { VirtualFree(page, 0, 0x8000) };
    if protected == 0 || freed == 0 {
        return Err(Error::new(
            ErrorCode::Backend,
            "JIT RW-to-RX memory transition was blocked",
        ));
    }
    Ok(())
}
