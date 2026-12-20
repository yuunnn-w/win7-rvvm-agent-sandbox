// SPDX-License-Identifier: GPL-3.0-only
use crate::error::{Error, ErrorCode, Result};
use crate::hash::{self, Sha256};
use crate::platform::{self, DiskLock};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);
const COPY_BUFFER: usize = 1024 * 1024;
const SPACE_MARGIN: u64 = 16 * 1024 * 1024;

#[derive(Debug)]
pub struct BackupInfo {
    pub image: PathBuf,
    pub manifest: PathBuf,
    pub sha256: String,
    pub logical_bytes: u64,
}

#[derive(Debug)]
pub struct DiskInfo {
    pub path: PathBuf,
    pub logical_bytes: u64,
    pub allocated_bytes: u64,
    pub sha256: String,
}

pub fn ensure_work_disk(template: &Path, disk: &Path) -> Result<bool> {
    if disk.exists() {
        let metadata = fs::metadata(disk)
            .map_err(|e| Error::io(format!("inspect work disk {}", disk.display()), e))?;
        if !metadata.is_file() || metadata.len() == 0 {
            return Err(Error::new(
                ErrorCode::Integrity,
                "work disk must be a non-empty regular file",
            ));
        }
        return Ok(false);
    }
    clone_image_sized(template, disk, None)?;
    Ok(true)
}

pub fn clone_image_sized(template: &Path, disk: &Path, size_gib: Option<u64>) -> Result<()> {
    trace_disk("clone:start");
    if template == disk || same_existing_file(template, disk) {
        return Err(Error::new(
            ErrorCode::Configuration,
            "template and destination must be different files",
        ));
    }
    let metadata = regular_file(template, "golden template")?;
    if metadata.len() == 0 {
        return Err(Error::new(ErrorCode::Integrity, "golden template is empty"));
    }
    if disk.exists() {
        return Err(Error::new(
            ErrorCode::Busy,
            format!(
                "refusing to overwrite existing work disk {}",
                disk.display()
            ),
        ));
    }
    let _lock = DiskLock::acquire(disk)?;
    trace_disk("clone:locked");
    if disk.exists() {
        return Err(Error::new(
            ErrorCode::Busy,
            "work disk appeared while acquiring its lock",
        ));
    }
    copy_new_sparse(template, disk)?;
    if let Some(size_gib) = size_gib {
        let prepared = grow_image_unlocked(disk, size_gib)
            .and_then(|_| crate::capacity::validate_capacity(disk, size_gib));
        if let Err(error) = prepared {
            let _ = fs::remove_file(disk);
            let _ = fs::remove_file(crate::platform::lock_path(disk));
            return Err(error.context("new work disk was rejected; removed incomplete disk"));
        }
    }
    Ok(())
}

pub fn grow_image(disk: &Path, new_size_gib: u64) -> Result<bool> {
    let _lock = DiskLock::acquire(disk)?;
    crate::capacity::validate_capacity(disk, new_size_gib)?;
    grow_image_unlocked(disk, new_size_gib)
}

fn grow_image_unlocked(disk: &Path, new_size_gib: u64) -> Result<bool> {
    let new_size = new_size_gib
        .checked_mul(1024 * 1024 * 1024)
        .ok_or_else(|| Error::new(ErrorCode::Configuration, "disk size overflows host offsets"))?;
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(disk)
        .map_err(|error| Error::io("open disk for expansion", error))?;
    let old_size = file
        .metadata()
        .map_err(|error| Error::io("read disk size", error))?
        .len();
    if new_size < old_size {
        return Err(Error::new(
            ErrorCode::Configuration,
            format!(
                "refusing to shrink disk from {} to {} bytes; use a larger --disk-size-gib",
                old_size, new_size
            ),
        ));
    }
    if new_size == old_size {
        return Ok(false);
    }
    file.set_len(new_size)
        .and_then(|_| file.sync_all())
        .map_err(|error| Error::io("expand virtual disk", error))?;
    eprintln!(
        "agent-vm: expanded raw disk from {} to {} GiB; native guest growpart/resize2fs runs at boot",
        old_size / (1024 * 1024 * 1024),
        new_size_gib
    );
    Ok(true)
}

pub fn inspect_disk(disk: &Path, with_hash: bool) -> Result<DiskInfo> {
    let _lock = DiskLock::acquire(disk).map_err(explain_busy)?;
    let metadata = regular_file(disk, "work disk")?;
    let digest = if with_hash {
        hash::hex(&hash::file(disk)?)
    } else {
        String::from("not-computed")
    };
    Ok(DiskInfo {
        path: disk.to_path_buf(),
        logical_bytes: metadata.len(),
        allocated_bytes: platform::allocated_size(disk)?,
        sha256: digest,
    })
}

pub fn backup(disk: &Path, backups: &Path) -> Result<BackupInfo> {
    regular_file(disk, "work disk")?;
    let _lock = DiskLock::acquire(disk)?;
    fs::create_dir_all(backups)
        .map_err(|e| Error::io(format!("create backup directory {}", backups.display()), e))?;
    require_space(disk, backups)?;
    let temporary = unique_sibling(&backups.join("backup.tmp"), "tmp");
    let (digest, logical_bytes) = match copy_sparse_contents(disk, &temporary, true, true) {
        Ok(value) => value,
        Err(error) => {
            let _ = fs::remove_file(&temporary);
            return Err(error.context("backup failed"));
        }
    };
    let digest = hash::hex(&digest);
    let name = format!(
        "backup-{}-{}-{}.img",
        unix_time(),
        std::process::id(),
        &digest[..16]
    );
    let image = backups.join(name);
    rename_new(&temporary, &image)?;
    let manifest = image.with_extension("json");
    let body = format!(
        "{{\n  \"format\": 1,\n  \"image\": \"{}\",\n  \"logical_bytes\": {},\n  \"sha256\": \"{}\",\n  \"created_unix\": {},\n  \"agent_vm_version\": \"{}\",\n  \"rvvm_commit\": \"{}\"\n}}\n",
        json_escape(image.file_name().and_then(|s| s.to_str()).ok_or_else(|| Error::new(ErrorCode::Unsupported, "backup filename must be valid UTF-8"))?),
        logical_bytes, digest, unix_time(), crate::VERSION, crate::RVVM_COMMIT,
    );
    if let Err(error) = write_new_sync(&manifest, body.as_bytes()) {
        return Err(error.context(
            "backup image was created but its manifest failed; retain both paths for diagnosis",
        ));
    }
    Ok(BackupInfo {
        image,
        manifest,
        sha256: digest,
        logical_bytes,
    })
}

pub fn restore(disk: &Path, backup_image: &Path) -> Result<PathBuf> {
    regular_file(disk, "work disk")?;
    regular_file(backup_image, "backup image")?;
    if same_existing_file(disk, backup_image) {
        return Err(Error::new(
            ErrorCode::Configuration,
            "backup and work disk must be different files",
        ));
    }
    let _lock = DiskLock::acquire(disk)?;
    require_space(disk, disk.parent().unwrap_or_else(|| Path::new(".")))?;
    let preserved = unique_sibling(disk, "pre-restore");
    copy_new_sparse(disk, &preserved)?;
    if let Err(error) = replace_from_image(backup_image, disk, false) {
        return Err(error.context(format!(
            "restore failed; original disk retained at {}",
            preserved.display()
        )));
    }
    let expected = hash::file(backup_image)?;
    let actual = hash::file(disk)?;
    if !hash::constant_time_eq(&expected, &actual) {
        return Err(Error::new(
            ErrorCode::Integrity,
            format!(
                "restored disk hash mismatch; previous disk retained at {}",
                preserved.display()
            ),
        ));
    }
    Ok(preserved)
}

pub fn reset(template: &Path, disk: &Path, confirmed: bool) -> Result<PathBuf> {
    if !confirmed {
        return Err(Error::new(ErrorCode::Configuration, "reset requires --yes; back up the work disk first because reset destroys current guest state"));
    }
    regular_file(template, "golden template")?;
    regular_file(disk, "work disk")?;
    if same_existing_file(template, disk) {
        return Err(Error::new(
            ErrorCode::Configuration,
            "refusing to reset a disk from itself",
        ));
    }
    let _lock = DiskLock::acquire(disk)?;
    let preserved = unique_sibling(disk, "pre-reset");
    fs::rename(disk, &preserved).map_err(|e| Error::io("preserve current disk before reset", e))?;
    match copy_new_sparse(template, disk) {
        Ok(_) => Ok(preserved),
        Err(error) => {
            let rollback = fs::rename(&preserved, disk);
            if let Err(rollback_error) = rollback {
                return Err(error.context(format!(
                    "automatic rollback also failed ({}); previous disk remains at {}",
                    rollback_error,
                    preserved.display()
                )));
            }
            Err(error.context("reset failed and the original disk was restored"))
        }
    }
}

pub fn verify_backup(image: &Path, expected_sha256: &str) -> Result<u64> {
    let expected = hash::parse_hex_32(expected_sha256)?;
    let actual = hash::file(image)?;
    if !hash::constant_time_eq(&expected, &actual) {
        return Err(Error::new(
            ErrorCode::Integrity,
            format!(
                "backup SHA-256 mismatch: expected {}, got {}",
                expected_sha256,
                hash::hex(&actual)
            ),
        ));
    }
    Ok(regular_file(image, "backup image")?.len())
}

fn replace_from_image(
    source: &Path,
    destination: &Path,
    keep_rollback: bool,
) -> Result<Option<PathBuf>> {
    require_space(
        source,
        destination.parent().unwrap_or_else(|| Path::new(".")),
    )?;
    let temporary = unique_sibling(destination, "tmp");
    copy_new_sparse(source, &temporary)?;
    let rollback = unique_sibling(destination, "rollback");
    fs::rename(destination, &rollback)
        .map_err(|e| Error::io("move current disk aside for atomic replacement", e))?;
    if let Err(error) = fs::rename(&temporary, destination) {
        let restore_result = fs::rename(&rollback, destination);
        let _ = fs::remove_file(&temporary);
        if let Err(restore_error) = restore_result {
            return Err(Error::io(
                format!(
                    "install restored image; rollback also failed ({})",
                    restore_error
                ),
                error,
            ));
        }
        return Err(Error::io(
            "install restored image; original disk rolled back",
            error,
        ));
    }
    if keep_rollback {
        Ok(Some(rollback))
    } else {
        fs::remove_file(&rollback)
            .map_err(|e| Error::io("remove rollback after verified replacement", e))?;
        Ok(None)
    }
}

fn copy_new_sparse(source: &Path, destination: &Path) -> Result<()> {
    trace_disk("copy:require-space");
    require_space(
        source,
        destination.parent().unwrap_or_else(|| Path::new(".")),
    )?;
    let temporary = unique_sibling(destination, "tmp");
    trace_disk("copy:contents");
    if let Err(error) = copy_sparse_contents(source, &temporary, true, false) {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    if let Err(error) = rename_new(&temporary, destination) {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    Ok(())
}

fn copy_sparse_contents(
    source: &Path,
    destination: &Path,
    create_new: bool,
    compute_hash: bool,
) -> Result<([u8; 32], u64)> {
    trace_disk("copy:open-source");
    let mut input = File::open(source)
        .map_err(|e| Error::io(format!("open source image {}", source.display()), e))?;
    let logical_bytes = input
        .metadata()
        .map_err(|e| Error::io("read source image metadata", e))?
        .len();
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true);
    if create_new {
        options.create_new(true);
    }
    let mut output = options.open(destination).map_err(|e| {
        Error::io(
            format!("create destination image {}", destination.display()),
            e,
        )
    })?;
    trace_disk("copy:opened-output");
    platform::make_sparse(&output)?;
    trace_disk("copy:sparse-enabled");
    let mut buffer = vec![0u8; COPY_BUFFER];
    let mut offset = 0u64;
    let mut digest = Sha256::new();
    let mut use_extents = true;
    while offset < logical_bytes {
        if use_extents {
            trace_disk("copy:query-extent");
            match data_extent(&input, offset, logical_bytes) {
                Ok(Some((start, end))) => {
                    if start < offset || end <= start || end > logical_bytes {
                        return Err(Error::new(
                            ErrorCode::Integrity,
                            "filesystem returned an invalid allocated extent",
                        ));
                    }
                    hash_zeroes(&mut digest, offset, start, compute_hash);
                    offset = start;
                    copy_data_range(
                        &mut input,
                        &mut output,
                        &mut buffer,
                        &mut digest,
                        offset,
                        end,
                        compute_hash,
                    )?;
                    offset = end;
                    continue;
                }
                Ok(None) => {
                    hash_zeroes(&mut digest, offset, logical_bytes, compute_hash);
                    break;
                }
                Err(error) if offset == 0 && extent_unsupported(&error) => {
                    use_extents = false;
                    input
                        .seek(SeekFrom::Start(0))
                        .map_err(|e| Error::io("rewind after extent fallback", e))?;
                }
                Err(error) => return Err(Error::io("query allocated image extents", error)),
            }
        }
        let end = if use_extents { offset } else { logical_bytes };
        if !use_extents {
            copy_data_range(
                &mut input,
                &mut output,
                &mut buffer,
                &mut digest,
                offset,
                end,
                compute_hash,
            )?;
            offset = end;
        }
    }
    output
        .set_len(logical_bytes)
        .map_err(|e| Error::io("set destination image length", e))?;
    output.sync_all().map_err(|e| {
        Error::io(
            "flush destination image; backup or clone is not complete",
            e,
        )
    })?;
    Ok((digest.finalize(), logical_bytes))
}

fn copy_data_range(
    input: &mut File,
    output: &mut File,
    buffer: &mut [u8],
    digest: &mut Sha256,
    mut start: u64,
    end: u64,
    compute_hash: bool,
) -> Result<()> {
    input
        .seek(SeekFrom::Start(start))
        .map_err(|e| Error::io("seek source allocated extent", e))?;
    while start < end {
        let wanted = (end - start).min(buffer.len() as u64) as usize;
        input
            .read_exact(&mut buffer[..wanted])
            .map_err(|e| Error::io(format!("read source image at byte {}", start), e))?;
        if compute_hash {
            digest.update(&buffer[..wanted]);
        }
        if buffer[..wanted].iter().any(|&byte| byte != 0) {
            output
                .seek(SeekFrom::Start(start))
                .and_then(|_| output.write_all(&buffer[..wanted]))
                .map_err(|e| {
                    Error::io(
                        format!(
                            "write destination image at byte {}; check free space",
                            start
                        ),
                        e,
                    )
                })?;
        }
        start = start
            .checked_add(wanted as u64)
            .ok_or_else(|| Error::new(ErrorCode::Integrity, "image extent size overflow"))?;
    }
    Ok(())
}

fn hash_zeroes(digest: &mut Sha256, start: u64, end: u64, enabled: bool) {
    if !enabled {
        return;
    }
    static ZEROES: [u8; COPY_BUFFER] = [0u8; COPY_BUFFER];
    let mut remaining = end - start;
    while remaining != 0 {
        let count = remaining.min(COPY_BUFFER as u64) as usize;
        digest.update(&ZEROES[..count]);
        remaining -= count as u64;
    }
}

#[cfg(unix)]
fn data_extent(file: &File, offset: u64, logical: u64) -> std::io::Result<Option<(u64, u64)>> {
    use std::os::fd::AsRawFd;
    unsafe extern "C" {
        fn lseek(fd: i32, offset: i64, whence: i32) -> i64;
    }
    const SEEK_DATA: i32 = 3;
    const SEEK_HOLE: i32 = 4;
    // SAFETY: valid open descriptor and 64-bit offsets on supported Unix targets.
    let start = unsafe { lseek(file.as_raw_fd(), offset as i64, SEEK_DATA) };
    if start == -1 {
        let error = std::io::Error::last_os_error();
        if error.raw_os_error() == Some(6) {
            return Ok(None);
        }
        return Err(error);
    }
    // SAFETY: valid open descriptor and a known data offset.
    let end = unsafe { lseek(file.as_raw_fd(), start, SEEK_HOLE) };
    if end == -1 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(Some((start as u64, (end as u64).min(logical))))
}

#[cfg(windows)]
fn data_extent(file: &File, offset: u64, logical: u64) -> std::io::Result<Option<(u64, u64)>> {
    use std::os::windows::io::AsRawHandle;
    #[repr(C)]
    struct Range {
        offset: i64,
        length: i64,
    }
    #[derive(Clone, Copy)]
    struct OutputRange {
        offset: i64,
        length: i64,
    }
    unsafe extern "system" {
        fn DeviceIoControl(
            handle: *mut core::ffi::c_void,
            code: u32,
            input: *mut core::ffi::c_void,
            input_size: u32,
            output: *mut core::ffi::c_void,
            output_size: u32,
            returned: *mut u32,
            overlapped: *mut core::ffi::c_void,
        ) -> i32;
    }
    let mut input = Range {
        offset: offset as i64,
        length: (logical - offset) as i64,
    };
    let mut output: [OutputRange; 64] = unsafe { std::mem::zeroed() };
    let mut returned = 0u32;
    // SAFETY: handles and range buffers are valid; output capacity is exactly 64 entries.
    let result = unsafe {
        DeviceIoControl(
            file.as_raw_handle(),
            0x000940CF,
            (&mut input as *mut Range).cast(),
            std::mem::size_of::<Range>() as u32,
            output.as_mut_ptr().cast(),
            std::mem::size_of_val(&output) as u32,
            &mut returned,
            std::ptr::null_mut(),
        )
    };
    let count = returned as usize / std::mem::size_of::<Range>();
    if result == 0 && count == 0 {
        let error = std::io::Error::last_os_error();
        if error.raw_os_error() == Some(234) {
            return Err(error);
        }
        return Err(error);
    }
    if count == 0 {
        return Ok(None);
    }
    let start = output[0].offset.max(offset as i64) as u64;
    let last = output[count - 1];
    let end = (last.offset + last.length).min(logical as i64) as u64;
    Ok(Some((start, end)))
}

#[cfg(unix)]
fn extent_unsupported(error: &std::io::Error) -> bool {
    matches!(error.raw_os_error(), Some(22) | Some(95))
}
#[cfg(windows)]
fn extent_unsupported(error: &std::io::Error) -> bool {
    matches!(error.raw_os_error(), Some(1) | Some(50) | Some(87))
}

fn require_space(source: &Path, destination_directory: &Path) -> Result<()> {
    let allocated = platform::allocated_size(source)?;
    let available = platform::available_space(destination_directory)?;
    let needed = allocated
        .checked_add(SPACE_MARGIN)
        .ok_or_else(|| Error::new(ErrorCode::Integrity, "required space overflow"))?;
    if available < needed {
        return Err(Error::new(ErrorCode::Io, format!("insufficient free space: need approximately {} MiB plus metadata, only {} MiB available", needed / 1024 / 1024, available / 1024 / 1024)));
    }
    Ok(())
}

fn regular_file(path: &Path, role: &str) -> Result<fs::Metadata> {
    let metadata = fs::symlink_metadata(path)
        .map_err(|e| Error::io(format!("inspect {} {}", role, path.display()), e))?;
    if !metadata.file_type().is_file() || metadata.file_type().is_symlink() {
        return Err(Error::new(
            ErrorCode::Integrity,
            format!("{} must be a regular non-symlink file", role),
        ));
    }
    Ok(metadata)
}

fn same_existing_file(left: &Path, right: &Path) -> bool {
    match (fs::canonicalize(left), fs::canonicalize(right)) {
        (Ok(left), Ok(right)) => left == right,
        _ => false,
    }
}

/// `inspect` only reads, but it still takes the disk lock so every number it prints describes one
/// settled state. When a running VM holds that lock, the answer has to say what to do about it:
/// `inspect` is listed in the delivered package as an everyday command, and a bare "disk is in use"
/// left a real Windows 7 acceptance wondering.
fn explain_busy(error: Error) -> Error {
    if error.code == ErrorCode::Busy {
        return Error::new(
            ErrorCode::Busy,
            format!(
                "{}; inspect describes a work disk the VM is not using - stop it first (agent-vm stop), or inspect a backup copy",
                error.message
            ),
        );
    }
    error
}

fn trace_disk(stage: &str) {
    if std::env::var_os("AGENT_VM_DISK_TRACE").is_some() {
        eprintln!("agent-vm-disk: {}", stage);
    }
}

fn unique_sibling(path: &Path, role: &str) -> PathBuf {
    let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let mut value = path.as_os_str().to_os_string();
    value.push(format!(".{}-{}-{}", role, std::process::id(), sequence));
    PathBuf::from(value)
}

fn rename_new(source: &Path, destination: &Path) -> Result<()> {
    if destination.exists() {
        return Err(Error::new(
            ErrorCode::Busy,
            format!("destination already exists: {}", destination.display()),
        ));
    }
    fs::rename(source, destination)
        .map_err(|e| Error::io(format!("atomically install {}", destination.display()), e))
}

fn write_new_sync(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| Error::io(format!("create {}", path.display()), e))?;
    file.write_all(bytes)
        .and_then(|_| file.sync_all())
        .map_err(|e| Error::io(format!("write {}", path.display()), e))
}

fn unix_time() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn json_escape(value: &str) -> String {
    let mut out = String::new();
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "agent-vm-disk-test-{}-{}",
                std::process::id(),
                TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn clone_backup_restore_and_reset_preserve_data_and_hashes() {
        let temp = Temp::new();
        let template = temp.0.join("template.img");
        let disk = temp.0.join("work.img");
        let backups = temp.0.join("backups");
        {
            let mut file = File::create(&template).unwrap();
            file.write_all(&[7u8; 1024 * 1024 + 17]).unwrap();
            file.set_len(3 * 1024 * 1024 + 17).unwrap();
        }
        assert!(clone_image_sized(&template, &disk, None).is_ok());
        assert_eq!(fs::metadata(&disk).unwrap().len(), 3 * 1024 * 1024 + 17);
        assert!(clone_image_sized(&template, &disk, None).is_err());
        OpenOptions::new()
            .append(true)
            .open(&disk)
            .unwrap()
            .write_all(b"user-data")
            .unwrap();
        let backup = backup(&disk, &backups).unwrap();
        verify_backup(&backup.image, &backup.sha256).unwrap();
        OpenOptions::new()
            .write(true)
            .open(&disk)
            .unwrap()
            .write_all(b"bad")
            .unwrap();
        let preserved = restore(&disk, &backup.image).unwrap();
        assert!(preserved.exists());
        assert_eq!(
            hash::file(&disk).unwrap(),
            hash::file(&backup.image).unwrap()
        );
        let old = reset(&template, &disk, true).unwrap();
        assert!(old.exists());
        assert_eq!(hash::file(&disk).unwrap(), hash::file(&template).unwrap());
        assert!(reset(&template, &disk, false).is_err());
    }

    #[test]
    fn large_sparse_template_clones_without_full_allocation() {
        let temp = Temp::new();
        let source = temp.0.join("large-sparse.img");
        let destination = temp.0.join("large-sparse-copy.img");
        let mut file = File::create(&source).unwrap();
        file.write_all(b"agent-sparse-marker").unwrap();
        file.set_len(8 * 1024 * 1024 * 1024).unwrap();
        drop(file);
        clone_image_sized(&source, &destination, None).unwrap();
        assert_eq!(
            fs::metadata(&destination).unwrap().len(),
            8 * 1024 * 1024 * 1024
        );
        assert!(platform::allocated_size(&destination).unwrap() < 16 * 1024 * 1024);
        let mut marker = [0u8; 19];
        File::open(&destination)
            .unwrap()
            .read_exact(&mut marker)
            .unwrap();
        assert_eq!(&marker, b"agent-sparse-marker");
    }

    #[test]
    fn sparse_growth_is_allowed_and_shrink_is_refused() {
        let temp = Temp::new();
        let source = temp.0.join("source.img");
        let destination = temp.0.join("grown.img");
        let mut file = File::create(&source).unwrap();
        file.write_all(b"grow-marker").unwrap();
        file.set_len(1024 * 1024).unwrap();
        drop(file);
        clone_image_sized(&source, &destination, Some(1)).unwrap();
        assert_eq!(
            fs::metadata(&destination).unwrap().len(),
            1024 * 1024 * 1024
        );
        assert!(!grow_image(&destination, 1).unwrap());
        assert!(grow_image(&destination, 0).is_err());
        assert_eq!(
            fs::metadata(&destination).unwrap().len(),
            1024 * 1024 * 1024
        );
    }

    #[test]
    fn rejected_new_disk_is_removed() {
        let temp = Temp::new();
        let source = temp.0.join("large-template.img");
        let destination = temp.0.join("too-small.img");
        let file = File::create(&source).unwrap();
        file.set_len(2 * 1024 * 1024 * 1024).unwrap();
        drop(file);
        assert!(clone_image_sized(&source, &destination, Some(1)).is_err());
        assert!(!destination.exists());
    }

    #[test]
    fn sparse_zero_blocks_round_trip_exactly() {
        let temp = Temp::new();
        let source = temp.0.join("source.img");
        let destination = temp.0.join("destination.img");
        let mut data = vec![0u8; 3 * COPY_BUFFER + 31];
        data[COPY_BUFFER + 99] = 42;
        fs::write(&source, data).unwrap();
        clone_image_sized(&source, &destination, None).unwrap();
        assert_eq!(
            hash::file(&source).unwrap(),
            hash::file(&destination).unwrap()
        );
    }
}
