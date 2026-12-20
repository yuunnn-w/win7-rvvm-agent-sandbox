// SPDX-License-Identifier: GPL-3.0-only
use crate::error::{Error, ErrorCode, Result};
use crate::platform::existing_ancestor;
use std::ffi::OsString;
use std::fs::File;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};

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
    fn GetStdHandle(kind: u32) -> *mut core::ffi::c_void;
    fn SetStdHandle(kind: u32, handle: *mut core::ffi::c_void) -> i32;
    fn GetHandleInformation(handle: *mut core::ffi::c_void, flags: *mut u32) -> i32;
    fn SetHandleInformation(handle: *mut core::ffi::c_void, mask: u32, flags: u32) -> i32;
    fn GetFullPathNameW(
        path: *const u16,
        buffer_size: u32,
        buffer: *mut u16,
        file_part: *mut *mut u16,
    ) -> u32;
    fn GetModuleHandleW(name: *const u16) -> *mut core::ffi::c_void;
    fn WriteFile(
        file: *mut core::ffi::c_void,
        buffer: *const u8,
        bytes: u32,
        written: *mut u32,
        overlapped: *mut core::ffi::c_void,
    ) -> i32;
    fn ExitProcess(code: u32);
    fn SetUnhandledExceptionFilter(
        filter: Option<unsafe extern "system" fn(*mut ExceptionPointers) -> i32>,
    ) -> Option<unsafe extern "system" fn(*mut ExceptionPointers) -> i32>;
}

/// `STD_INPUT_HANDLE`, `STD_OUTPUT_HANDLE`, `STD_ERROR_HANDLE`.
const STD_HANDLE_KINDS: [u32; 3] = [u32::MAX - 10, u32::MAX - 11, u32::MAX - 12];
const HANDLE_FLAG_INHERIT: u32 = 0x1;
const EXCEPTION_CONTINUE_SEARCH: i32 = 0;
const EXCEPTION_EXECUTE_HANDLER: i32 = 1;

/// `EXCEPTION_RECORD` as Windows lays it out on x86_64.
///
/// The offsets were checked against `<windows.h>` in a C probe rather than remembered:
/// `sizeof(EXCEPTION_RECORD) = 152`, `offsetof(ExceptionInformation) = 32` (so
/// `NumberParameters` is at 24), and reading the fields through this shape reports
/// `parameters=2, information[0]=0 (read), information[1]=0x10` for a read at address 0x10 —
/// exactly what a real access violation should look like. `_slot16` holds the 8 bytes the header
/// puts between the nested-record pointer and the parameter count; nothing here reads it.
#[repr(C)]
pub struct ExceptionRecord {
    code: u32,
    /// Set by the OS for a nested exception record; never read here, and the leading underscore
    /// keeps it out of the dead-field lint while holding the 8 bytes it occupies.
    _nested: *mut ExceptionRecord,
    _slot16: u64,
    number_parameters: u32,
    _unused: u32,
    information: [u64; 15],
}

const _: () = assert!(std::mem::size_of::<ExceptionRecord>() == 152);

#[repr(C)]
pub struct ExceptionPointers {
    exception_record: *mut ExceptionRecord,
    exception_context: *mut core::ffi::c_void,
}

/// `offsetof(CONTEXT, Rip)` on x86_64, from the same C probe (`sizeof(CONTEXT) = 1232`).
const X64_CONTEXT_RIP_OFFSET: usize = 0xF8;
const STATUS_ACCESS_VIOLATION: u32 = 0xC000_0005;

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

fn usable(handle: *mut core::ffi::c_void) -> bool {
    !handle.is_null() && handle as isize != -1
}

/// Replace a standard handle the parent left empty with a real one.
///
/// `DETACHED_PROCESS` (or a parent that closed its own descriptor) gives the child
/// `GetStdHandle(..) == NULL`. Nothing in this crate writes through a handle it did not ask for,
/// so the repair runs once at startup and every later diagnostic has somewhere to go.
pub fn repair_standard_handles() {
    const GENERIC_READ_WRITE: u32 = 0x8000_0000 | 0x4000_0000;
    const FILE_SHARE_READ_WRITE_DELETE: u32 = 0x1 | 0x2 | 0x4;
    const OPEN_EXISTING: u32 = 3;
    const FILE_ATTRIBUTE_NORMAL: u32 = 0x80;
    let mut nul: Vec<u16> = std::ffi::OsStr::new("NUL").encode_wide().collect();
    nul.push(0);
    for kind in STD_HANDLE_KINDS {
        // SAFETY: GetStdHandle takes a pseudo-index; the NUL open uses a NUL-terminated literal
        // and the returned handle is installed with SetStdHandle, which does not take ownership.
        let current = unsafe { GetStdHandle(kind) };
        if usable(current) {
            continue;
        }
        let replacement = unsafe {
            CreateFileW(
                nul.as_ptr(),
                GENERIC_READ_WRITE,
                FILE_SHARE_READ_WRITE_DELETE,
                core::ptr::null_mut(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                core::ptr::null_mut(),
            )
        };
        if usable(replacement) {
            unsafe { SetStdHandle(kind, replacement) };
        }
    }
}

fn strip_verbatim(path: &Path) -> Option<PathBuf> {
    let wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    const VERBATIM: [u16; 4] = [0x5C, 0x5C, 0x3F, 0x5C];
    const DEVICE: [u16; 4] = [0x5C, 0x5C, 0x2E, 0x5C];
    if !wide.starts_with(&VERBATIM) && !wide.starts_with(&DEVICE) {
        return None;
    }
    let mut plain = Vec::with_capacity(wide.len());
    if wide[4..].starts_with(&[0x55, 0x4E, 0x43, 0x5C]) {
        // `\\?\UNC\server\share` is the same namespace as `\\server\share`.
        plain.extend_from_slice(&[0x5C, 0x5C]);
        plain.extend_from_slice(&wide[8..]);
    } else {
        plain.extend_from_slice(&wide[4..]);
    }
    Some(PathBuf::from(OsString::from_wide(&plain)))
}

/// Absolute and normalized, in the plain form a configuration file and a human expect.
///
/// `std::fs::canonicalize` returns `\\?\D:\…`, which does not compare equal to the directory from
/// `agent-vm.ini` — that is how a verbatim path ended up written back into the delivered config.
/// `GetFullPathNameW` normalizes instead and keeps the path comparable with its own base.
/// Paths that no longer fit the legacy limit keep the verbatim prefix, because on Windows 7 that
/// is the only form the file APIs accept for them.
pub fn absolute_path(path: &Path) -> PathBuf {
    let plain = strip_verbatim(path).unwrap_or_else(|| path.to_path_buf());
    let Ok(wide) = wide(&plain) else {
        return plain;
    };
    // SAFETY: `wide` is NUL terminated; a zero buffer length asks for the required size.
    let needed = unsafe {
        GetFullPathNameW(
            wide.as_ptr(),
            0,
            core::ptr::null_mut(),
            core::ptr::null_mut(),
        )
    };
    if needed == 0 || needed > 32_000 {
        return plain;
    }
    let mut buffer = vec![0u16; needed as usize + 1];
    // SAFETY: the buffer was sized by the call above; `file_part` is an optional output.
    let written = unsafe {
        GetFullPathNameW(
            wide.as_ptr(),
            buffer.len() as u32,
            buffer.as_mut_ptr(),
            core::ptr::null_mut(),
        )
    };
    if written == 0 || written as usize >= buffer.len() {
        return plain;
    }
    let wide: Vec<u16> = OsString::from_wide(&buffer[..written as usize])
        .encode_wide()
        .collect();
    if wide.len() > 259 {
        // Over the legacy limit the plain form is not openable on Windows 7; keep the verbatim
        // namespace and say so with the prefix rather than returning a path that cannot be used.
        let mut verbatim: Vec<u16> = Vec::with_capacity(wide.len() + 4);
        verbatim.extend_from_slice(&[0x5C, 0x5C, 0x3F, 0x5C]);
        verbatim.extend_from_slice(&wide);
        return PathBuf::from(OsString::from_wide(&verbatim));
    }
    PathBuf::from(OsString::from_wide(&wide))
}

/// Keeps our own inherited standard handles out of a child process we are starting.
///
/// `start` gives the VM process its own stdin/stdout/stderr, but CreateProcess also copies every
/// *inheritable* handle of the parent into the child. A pipe owned by the caller — a Python
/// `subprocess` with `capture_output=True`, or a shell `$(...)` capture — is inheritable, so the
/// background VM held a second write end of it: the caller's read did not see end-of-file until
/// the VM exited, which a real Win7 acceptance measured as "`start` resides until the VM exits"
/// (14 m 51 s) and which the test scripts had to work around by redirecting to a file. The guard
/// clears the flag for the duration of the spawn and restores it afterwards.
pub struct StdioInheritanceGuard {
    cleared: [*mut core::ffi::c_void; 3],
}

pub fn suppress_standard_handle_inheritance() -> StdioInheritanceGuard {
    let mut guard = StdioInheritanceGuard {
        cleared: [core::ptr::null_mut(); 3],
    };
    for (index, kind) in STD_HANDLE_KINDS.iter().enumerate() {
        // SAFETY: pseudo-indices and handles taken from GetStdHandle, which this guard does not
        // close; SetHandleInformation only toggles a flag on them.
        let handle = unsafe { GetStdHandle(*kind) };
        if !usable(handle) {
            continue;
        }
        let mut flags = 0u32;
        if unsafe { GetHandleInformation(handle, &mut flags) } == 0 {
            continue;
        }
        if flags & HANDLE_FLAG_INHERIT == 0 {
            continue;
        }
        if unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0) } != 0 {
            guard.cleared[index] = handle;
        }
    }
    guard
}

impl Drop for StdioInheritanceGuard {
    fn drop(&mut self) {
        for handle in self.cleared {
            if !handle.is_null() {
                // SAFETY: these handles were cleared by the guard and are still open here: the
                // spawn that needed them has already returned.
                unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) };
            }
        }
    }
}

/// Mark a handle we are about to hand to a child as inheritable, whatever the CRT set.
pub fn mark_handle_inheritable(file: &File) {
    // SAFETY: a valid open handle; only the inherit flag is changed.
    unsafe {
        SetHandleInformation(
            file.as_raw_handle(),
            HANDLE_FLAG_INHERIT,
            HANDLE_FLAG_INHERIT,
        )
    };
}

/// Report an exception the process cannot handle instead of dying silently.
///
/// A real Windows 7 acceptance found CLI calls made from a Python parent ending in
/// `0xC0000005 STATUS_ACCESS_VIOLATION` with no output at all, which a monitor reads as a hard
/// failure it cannot explain. The filter names the exception, the bad address and the offset of
/// the faulting instruction inside this image, so the next such crash can be located instead of
/// re-guessed, and exits with code 7 (`Backend`), which the exit-code table already means.
///
/// It writes with `WriteFile` rather than the Rust stdio stack on purpose: the crash may itself
/// be a problem in that stack.
pub fn install_crash_reporter() {
    // SAFETY: the filter is a process-lifetime callback with no borrowed state; installing it
    // replaces the runtime's own, which for a `panic = "abort"` build reports nothing extra.
    unsafe { SetUnhandledExceptionFilter(Some(report_unhandled)) };
}

unsafe extern "system" fn report_unhandled(pointers: *mut ExceptionPointers) -> i32 {
    // SAFETY: the OS owns EXCEPTION_POINTERS and EXCEPTION_RECORD for the whole callback.
    let Some(pointers) = (unsafe { pointers.as_ref() }) else {
        return EXCEPTION_CONTINUE_SEARCH;
    };
    let Some(record) = (unsafe { pointers.exception_record.as_ref() }) else {
        return EXCEPTION_CONTINUE_SEARCH;
    };
    let mut line = [0u8; 256];
    let mut used = 0usize;
    write_text(
        &mut line,
        &mut used,
        b"agent-vm[Backend]: unhandled exception 0x",
    );
    write_hex(&mut line, &mut used, record.code as u64);
    let parameters = (record.number_parameters as usize).min(record.information.len());
    if record.code == STATUS_ACCESS_VIOLATION && parameters >= 2 {
        // An access violation documents its two parameters: the kind of access and the address
        // that was touched. Any other exception gets its parameters raw, which only mean
        // something next to the exception code.
        let kind = match record.information[0] {
            0 => &b"read"[..],
            1 => &b"write"[..],
            8 => &b"execute"[..],
            _ => &b"unknown"[..],
        };
        write_text(&mut line, &mut used, b" access=");
        write_text(&mut line, &mut used, kind);
        write_text(&mut line, &mut used, b" address=0x");
        write_hex(&mut line, &mut used, record.information[1]);
    } else {
        for (index, value) in record.information[..parameters].iter().enumerate() {
            write_text(&mut line, &mut used, b" info");
            write_hex(&mut line, &mut used, index as u64);
            write_text(&mut line, &mut used, b"=0x");
            write_hex(&mut line, &mut used, *value);
        }
    }
    if !pointers.exception_context.is_null() {
        // SAFETY: a NULL module name means the module of this process.
        let image = unsafe { GetModuleHandleW(core::ptr::null()) };
        // SAFETY: CONTEXT is 8-byte aligned and the constant is its measured `Rip` offset; the
        // value is only printed. Reporting it relative to the image base survives ASLR and can be
        // looked up in the same PE with `llvm-objdump`.
        let rip = unsafe {
            *pointers
                .exception_context
                .cast::<u8>()
                .add(X64_CONTEXT_RIP_OFFSET)
                .cast::<u64>()
        };
        write_text(&mut line, &mut used, b" image_offset=0x");
        write_hex(
            &mut line,
            &mut used,
            (rip as isize - image as isize).max(0) as u64,
        );
    }
    write_text(&mut line, &mut used, b"\n");

    for kind in [STD_HANDLE_KINDS[2], STD_HANDLE_KINDS[1]] {
        // SAFETY: GetStdHandle/WriteFile on a borrowed handle that stays owned by the process.
        let handle = unsafe { GetStdHandle(kind) };
        if !usable(handle) {
            continue;
        }
        let mut written = 0u32;
        if unsafe {
            WriteFile(
                handle,
                line.as_ptr(),
                used as u32,
                &mut written,
                core::ptr::null_mut(),
            )
        } != 0
        {
            break;
        }
    }
    // SAFETY: ending the process here is the point of taking the exception.
    unsafe { ExitProcess(7) };
    EXCEPTION_EXECUTE_HANDLER
}

fn write_text(line: &mut [u8], used: &mut usize, text: &[u8]) {
    let take = text.len().min(line.len() - *used);
    line[*used..*used + take].copy_from_slice(&text[..take]);
    *used += take;
}

fn write_hex(line: &mut [u8], used: &mut usize, value: u64) {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    // Skip leading zero nibbles, but always print at least one digit.
    let mut started = false;
    for shift in (0..16).rev() {
        let digit = ((value >> (shift * 4)) & 0xF) as usize;
        if digit == 0 && !started && shift != 0 {
            continue;
        }
        started = true;
        if *used < line.len() {
            line[*used] = DIGITS[digit];
            *used += 1;
        }
    }
}
