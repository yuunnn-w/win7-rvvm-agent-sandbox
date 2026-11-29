// SPDX-License-Identifier: GPL-3.0-only
use crate::error::{Error, ErrorCode, Result};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static SEQUENCE: AtomicU64 = AtomicU64::new(0);
const BLOCK: usize = 512;

#[derive(Clone, Copy, Debug)]
pub struct TransferLimits {
    pub max_entries: usize,
    pub max_file_bytes: u64,
    pub max_total_bytes: u64,
}

impl Default for TransferLimits {
    fn default() -> Self {
        Self {
            max_entries: 100_000,
            max_file_bytes: 4 * 1024 * 1024 * 1024,
            max_total_bytes: 16 * 1024 * 1024 * 1024,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TransferSummary {
    pub entries: usize,
    pub files: usize,
    pub bytes: u64,
}

pub fn export_archive<R: Read>(
    mut reader: R,
    destination: &Path,
    limits: TransferLimits,
) -> Result<TransferSummary> {
    if destination.exists() {
        return Err(Error::new(
            ErrorCode::Busy,
            format!(
                "export destination already exists: {}",
                destination.display()
            ),
        ));
    }
    let parent = destination.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)
        .map_err(|e| Error::io(format!("create export parent {}", parent.display()), e))?;
    let staging = unique_staging(destination);
    fs::create_dir(&staging)
        .map_err(|e| Error::io("create private export staging directory", e))?;
    match extract_inner(&mut reader, &staging, limits) {
        Ok(summary) => {
            fs::rename(&staging, destination)
                .map_err(|e| Error::io("atomically publish verified export", e))?;
            Ok(summary)
        }
        Err(error) => {
            let _ = fs::remove_dir_all(&staging);
            Err(error)
        }
    }
}

fn extract_inner<R: Read>(
    reader: &mut R,
    root: &Path,
    limits: TransferLimits,
) -> Result<TransferSummary> {
    let mut summary = TransferSummary::default();
    let mut zero_blocks = 0u32;
    let mut pax_path = None::<String>;
    let mut pax_size = None::<u64>;
    let mut gnu_path = None::<String>;
    loop {
        let mut header = [0u8; BLOCK];
        reader
            .read_exact(&mut header)
            .map_err(|e| Error::io("read tar header (truncated archive)", e))?;
        if header.iter().all(|&b| b == 0) {
            zero_blocks += 1;
            if zero_blocks == 2 {
                return if summary.entries == 0 {
                    Err(Error::new(
                        ErrorCode::Integrity,
                        "archive contains no entries",
                    ))
                } else {
                    Ok(summary)
                };
            }
            continue;
        }
        if zero_blocks != 0 {
            return Err(Error::new(
                ErrorCode::Integrity,
                "tar entry follows an end marker",
            ));
        }
        verify_checksum(&header)?;
        let kind = header[156];
        let mut size = octal(&header[124..136])?;
        let name = tar_path(&header)?;
        if kind == b'x' || kind == b'g' {
            let data = read_payload(reader, size, 1024 * 1024)?;
            if kind == b'x' {
                let values = parse_pax(&data)?;
                if let Some(path) = values.path {
                    pax_path = Some(path);
                }
                if let Some(value) = values.size {
                    pax_size = Some(value);
                }
            }
            continue;
        }
        if kind == b'L' {
            let data = read_payload(reader, size, 64 * 1024)?;
            let end = data.iter().position(|&b| b == 0).unwrap_or(data.len());
            gnu_path = Some(
                String::from_utf8(data[..end].to_vec())
                    .map_err(|_| Error::new(ErrorCode::Integrity, "GNU long path is not UTF-8"))?,
            );
            continue;
        }
        let selected = pax_path.take().or_else(|| gnu_path.take()).unwrap_or(name);
        let selected = if kind == b'5' {
            selected.strip_suffix('/').unwrap_or(selected.as_str())
        } else {
            selected.as_str()
        };
        if let Some(override_size) = pax_size.take() {
            size = override_size;
        }
        let relative = safe_relative_path(selected)?;
        if kind != 0 && kind != b'0' && kind != b'5' {
            return Err(Error::new(
                ErrorCode::Integrity,
                format!("links and special tar entries are forbidden: {}", selected),
            ));
        }
        if size > limits.max_file_bytes
            || summary.bytes.saturating_add(size) > limits.max_total_bytes
        {
            return Err(Error::new(
                ErrorCode::Integrity,
                "archive size limit exceeded",
            ));
        }
        summary.entries = summary
            .entries
            .checked_add(1)
            .filter(|&v| v <= limits.max_entries)
            .ok_or_else(|| Error::new(ErrorCode::Integrity, "archive entry limit exceeded"))?;
        let destination = root.join(relative);
        if kind == b'5' {
            if size != 0 {
                return Err(Error::new(
                    ErrorCode::Integrity,
                    "directory tar entry has payload",
                ));
            }
            fs::create_dir_all(&destination).map_err(|e| {
                Error::io(
                    format!("create exported directory {}", destination.display()),
                    e,
                )
            })?;
            skip_payload(reader, 0)?;
            continue;
        }
        summary.files += 1;
        summary.bytes += size;
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent).map_err(|e| Error::io("create exported file parent", e))?;
        }
        let mode = octal(&header[100..108]).unwrap_or(0);
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&destination)
            .map_err(|e| Error::io(format!("create exported file {}", destination.display()), e))?;
        copy_exact(reader, &mut file, size)?;
        file.sync_all()
            .map_err(|e| Error::io("flush exported file", e))?;
        set_executable(&destination, mode & 0o100 != 0)?;
        let padding = (BLOCK as u64 - size % BLOCK as u64) % BLOCK as u64;
        skip_payload(reader, padding)?;
    }
}

pub fn import_archive<W: Write>(
    source: &Path,
    writer: &mut W,
    limits: TransferLimits,
) -> Result<TransferSummary> {
    let metadata = fs::symlink_metadata(source)
        .map_err(|e| Error::io(format!("inspect import root {}", source.display()), e))?;
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err(Error::new(
            ErrorCode::Configuration,
            "import source must be a regular directory without a symlink root",
        ));
    }
    let mut summary = TransferSummary::default();
    write_directory_contents(source, source, writer, limits, &mut summary)?;
    if summary.entries == 0 {
        return Err(Error::new(
            ErrorCode::Configuration,
            "refusing to import an empty directory as a project archive",
        ));
    }
    writer
        .write_all(&[0u8; BLOCK * 2])
        .and_then(|_| writer.flush())
        .map_err(|e| Error::io("finish import archive", e))?;
    Ok(summary)
}

fn write_directory_contents<W: Write>(
    root: &Path,
    directory: &Path,
    writer: &mut W,
    limits: TransferLimits,
    summary: &mut TransferSummary,
) -> Result<()> {
    let mut entries = fs::read_dir(directory)
        .map_err(|e| Error::io(format!("read import directory {}", directory.display()), e))?
        .collect::<std::io::Result<Vec<_>>>()
        .map_err(|e| Error::io("enumerate import directory", e))?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        let path = entry.path();
        let file_type = entry
            .file_type()
            .map_err(|e| Error::io("inspect import entry type", e))?;
        if file_type.is_symlink() || !(file_type.is_file() || file_type.is_dir()) {
            return Err(Error::new(
                ErrorCode::Unsupported,
                format!(
                    "import only supports regular files and directories, not {}",
                    path.display()
                ),
            ));
        }
        let relative = path
            .strip_prefix(root)
            .map_err(|_| Error::new(ErrorCode::Integrity, "import path escaped its root"))?;
        let name = relative
            .to_str()
            .ok_or_else(|| {
                Error::new(ErrorCode::Unsupported, "import paths must be valid Unicode")
            })?
            .replace('\\', "/");
        safe_relative_path(&name)?;
        summary.entries = summary
            .entries
            .checked_add(1)
            .filter(|&v| v <= limits.max_entries)
            .ok_or_else(|| Error::new(ErrorCode::Integrity, "import entry limit exceeded"))?;
        let metadata = entry
            .metadata()
            .map_err(|e| Error::io("read import metadata", e))?;
        let size = if file_type.is_file() {
            metadata.len()
        } else {
            0
        };
        if size > limits.max_file_bytes
            || summary.bytes.saturating_add(size) > limits.max_total_bytes
        {
            return Err(Error::new(
                ErrorCode::Integrity,
                "import size limit exceeded",
            ));
        }
        let mtime = metadata
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let mode = if is_executable(&metadata) {
            0o755
        } else {
            0o644
        };
        write_header(writer, &name, size, mode, mtime, file_type.is_dir())?;
        if file_type.is_file() {
            summary.files += 1;
            summary.bytes += size;
            let mut file = File::open(&path)
                .map_err(|e| Error::io(format!("open import file {}", path.display()), e))?;
            let mut limited = (&mut file).take(size);
            let copied = std::io::copy(&mut limited, writer)
                .map_err(|e| Error::io("stream import file", e))?;
            if copied != size
                || file
                    .metadata()
                    .map_err(|e| Error::io("recheck import file", e))?
                    .len()
                    != size
            {
                return Err(Error::new(
                    ErrorCode::Integrity,
                    format!("file changed while being imported: {}", path.display()),
                ));
            }
            write_padding(writer, size)?;
        } else {
            write_directory_contents(root, &path, writer, limits, summary)?;
        }
    }
    Ok(())
}

fn write_header<W: Write>(
    writer: &mut W,
    path: &str,
    size: u64,
    mode: u32,
    mtime: u64,
    directory: bool,
) -> Result<()> {
    let mut header = [0u8; BLOCK];
    if path_fits_ustar(path) {
        set_ustar_path(&mut header, path)?;
    } else {
        let record = pax_record("path", path);
        let pax_name = "PaxHeaders/agent-entry";
        write_raw_header(writer, pax_name, record.len() as u64, 0o600, mtime, b'x')?;
        writer
            .write_all(&record)
            .map_err(|e| Error::io("write PAX path", e))?;
        write_padding(writer, record.len() as u64)?;
        set_ustar_path(&mut header, "agent-long-entry")?;
    }
    if path_fits_ustar(path) {
        set_ustar_path(&mut header, path)?;
    }
    write_octal(&mut header[100..108], mode as u64)?;
    write_octal(&mut header[108..116], 0)?;
    write_octal(&mut header[116..124], 0)?;
    write_octal(&mut header[124..136], size)?;
    write_octal(&mut header[136..148], mtime)?;
    header[148..156].fill(b' ');
    header[156] = if directory { b'5' } else { b'0' };
    header[257..263].copy_from_slice(b"ustar\0");
    header[263..265].copy_from_slice(b"00");
    header[265..270].copy_from_slice(b"agent");
    header[297..302].copy_from_slice(b"agent");
    let checksum: u64 = header.iter().map(|&b| b as u64).sum();
    let text = format!("{:06o}\0 ", checksum);
    header[148..156].copy_from_slice(text.as_bytes());
    writer
        .write_all(&header)
        .map_err(|e| Error::io("write tar header", e))
}

fn write_raw_header<W: Write>(
    writer: &mut W,
    path: &str,
    size: u64,
    mode: u32,
    mtime: u64,
    kind: u8,
) -> Result<()> {
    let mut header = [0u8; BLOCK];
    set_ustar_path(&mut header, path)?;
    write_octal(&mut header[100..108], mode as u64)?;
    write_octal(&mut header[124..136], size)?;
    write_octal(&mut header[136..148], mtime)?;
    header[148..156].fill(b' ');
    header[156] = kind;
    header[257..263].copy_from_slice(b"ustar\0");
    header[263..265].copy_from_slice(b"00");
    let checksum: u64 = header.iter().map(|&b| b as u64).sum();
    let text = format!("{:06o}\0 ", checksum);
    header[148..156].copy_from_slice(text.as_bytes());
    writer
        .write_all(&header)
        .map_err(|e| Error::io("write raw tar header", e))
}

fn write_octal(field: &mut [u8], value: u64) -> Result<()> {
    let text = format!("{:0width$o}\0", value, width = field.len() - 1);
    if text.len() != field.len() {
        return Err(Error::new(
            ErrorCode::Integrity,
            "numeric field exceeds portable USTAR range",
        ));
    }
    field.copy_from_slice(text.as_bytes());
    Ok(())
}

fn path_fits_ustar(path: &str) -> bool {
    path.len() <= 100
        || path
            .rsplit_once('/')
            .is_some_and(|(prefix, name)| prefix.len() <= 155 && name.len() <= 100)
}

fn set_ustar_path(header: &mut [u8; BLOCK], path: &str) -> Result<()> {
    if path.len() <= 100 {
        header[..path.len()].copy_from_slice(path.as_bytes());
    } else if let Some((prefix, name)) = path.rsplit_once('/') {
        if prefix.len() > 155 || name.len() > 100 {
            return Err(Error::new(ErrorCode::Integrity, "USTAR path overflow"));
        }
        header[..name.len()].copy_from_slice(name.as_bytes());
        header[345..345 + prefix.len()].copy_from_slice(prefix.as_bytes());
    } else {
        return Err(Error::new(ErrorCode::Integrity, "USTAR path overflow"));
    }
    Ok(())
}

fn pax_record(key: &str, value: &str) -> Vec<u8> {
    let body = format!(" {}={}\n", key, value);
    let mut length = body.len() + 1;
    loop {
        let actual = length.to_string().len() + body.len();
        if actual == length {
            return format!("{}{}", length, body).into_bytes();
        }
        length = actual;
    }
}

fn tar_path(header: &[u8; BLOCK]) -> Result<String> {
    let name = nul_string(&header[0..100])?;
    let prefix = nul_string(&header[345..500])?;
    Ok(if prefix.is_empty() {
        name
    } else {
        format!("{}/{}", prefix, name)
    })
}

fn nul_string(field: &[u8]) -> Result<String> {
    let end = field.iter().position(|&b| b == 0).unwrap_or(field.len());
    String::from_utf8(field[..end].to_vec())
        .map_err(|_| Error::new(ErrorCode::Integrity, "tar path must be valid UTF-8"))
}

fn octal(field: &[u8]) -> Result<u64> {
    if field.first().is_some_and(|b| b & 0x80 != 0) {
        return Err(Error::new(
            ErrorCode::Integrity,
            "base-256 tar numbers are not accepted",
        ));
    }
    let text = std::str::from_utf8(field)
        .map_err(|_| Error::new(ErrorCode::Integrity, "non-ASCII tar number"))?;
    let text = text.trim_matches(|c| c == '\0' || c == ' ');
    if text.is_empty() {
        return Ok(0);
    }
    if !text.bytes().all(|b| (b'0'..=b'7').contains(&b)) {
        return Err(Error::new(ErrorCode::Integrity, "invalid octal tar number"));
    }
    u64::from_str_radix(text, 8)
        .map_err(|_| Error::new(ErrorCode::Integrity, "tar number overflow"))
}

fn verify_checksum(header: &[u8; BLOCK]) -> Result<()> {
    let expected = octal(&header[148..156])?;
    let actual: u64 = header
        .iter()
        .enumerate()
        .map(|(i, &b)| {
            if (148..156).contains(&i) {
                32
            } else {
                b as u64
            }
        })
        .sum();
    if expected != actual {
        Err(Error::new(
            ErrorCode::Integrity,
            "tar header checksum mismatch",
        ))
    } else {
        Ok(())
    }
}

fn parse_pax(data: &[u8]) -> Result<PaxValues> {
    let mut values = PaxValues::default();
    let mut offset = 0usize;
    while offset < data.len() {
        let space = data[offset..]
            .iter()
            .position(|&b| b == b' ')
            .map(|p| offset + p)
            .ok_or_else(|| Error::new(ErrorCode::Integrity, "invalid PAX record length"))?;
        let length = std::str::from_utf8(&data[offset..space])
            .ok()
            .and_then(|s| s.parse::<usize>().ok())
            .ok_or_else(|| Error::new(ErrorCode::Integrity, "invalid PAX record number"))?;
        if length < 4
            || offset
                .checked_add(length)
                .is_none_or(|end| end > data.len())
            || data[offset + length - 1] != b'\n'
        {
            return Err(Error::new(
                ErrorCode::Integrity,
                "PAX record exceeds payload",
            ));
        }
        let record = std::str::from_utf8(&data[space + 1..offset + length - 1])
            .map_err(|_| Error::new(ErrorCode::Integrity, "PAX record is not UTF-8"))?;
        let (key, value) = record
            .split_once('=')
            .ok_or_else(|| Error::new(ErrorCode::Integrity, "PAX record lacks '='"))?;
        match key {
            "path" => values.path = Some(value.into()),
            "size" => {
                values.size = Some(
                    value
                        .parse()
                        .map_err(|_| Error::new(ErrorCode::Integrity, "invalid PAX size"))?,
                )
            }
            _ => {}
        }
        offset += length;
    }
    Ok(values)
}

#[derive(Default)]
struct PaxValues {
    path: Option<String>,
    size: Option<u64>,
}

fn safe_relative_path(value: &str) -> Result<PathBuf> {
    if value.is_empty()
        || value.starts_with('/')
        || value.contains('\\')
        || value.contains(':')
        || value.contains("//")
        || value
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
        || value.chars().any(|c| c.is_control())
    {
        return Err(Error::new(
            ErrorCode::Integrity,
            format!("unsafe archive path: {:?}", value),
        ));
    }
    let path = Path::new(value);
    let mut output = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => {
                let text = part.to_str().ok_or_else(|| {
                    Error::new(ErrorCode::Integrity, "path component is not Unicode")
                })?;
                let stem = text
                    .split('.')
                    .next()
                    .unwrap_or("")
                    .trim_end_matches([' ', '.']);
                let reserved = [
                    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6",
                    "COM7", "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7",
                    "LPT8", "LPT9",
                ];
                if text.ends_with([' ', '.'])
                    || reserved.iter().any(|name| stem.eq_ignore_ascii_case(name))
                {
                    return Err(Error::new(
                        ErrorCode::Integrity,
                        "Windows-reserved archive path",
                    ));
                }
                output.push(part);
            }
            _ => {
                return Err(Error::new(
                    ErrorCode::Integrity,
                    "absolute or parent archive component is forbidden",
                ))
            }
        }
    }
    if output.as_os_str().len() > 240 {
        return Err(Error::new(
            ErrorCode::Unsupported,
            "archive path exceeds the portable Win7 path budget",
        ));
    }
    Ok(output)
}

fn read_payload<R: Read>(reader: &mut R, size: u64, limit: u64) -> Result<Vec<u8>> {
    if size > limit {
        return Err(Error::new(
            ErrorCode::Integrity,
            "tar metadata payload exceeds limit",
        ));
    }
    let mut data = vec![0u8; size as usize];
    reader
        .read_exact(&mut data)
        .map_err(|e| Error::io("read tar metadata", e))?;
    skip_payload(reader, (BLOCK as u64 - size % BLOCK as u64) % BLOCK as u64)?;
    Ok(data)
}

fn skip_payload<R: Read>(reader: &mut R, mut size: u64) -> Result<()> {
    let mut buffer = [0u8; 8192];
    while size != 0 {
        let count = size.min(buffer.len() as u64) as usize;
        reader
            .read_exact(&mut buffer[..count])
            .map_err(|e| Error::io("read tar padding", e))?;
        size -= count as u64;
    }
    Ok(())
}

fn copy_exact<R: Read, W: Write>(reader: &mut R, writer: &mut W, mut size: u64) -> Result<()> {
    let mut buffer = [0u8; 128 * 1024];
    while size != 0 {
        let count = size.min(buffer.len() as u64) as usize;
        reader
            .read_exact(&mut buffer[..count])
            .map_err(|e| Error::io("read truncated tar file", e))?;
        writer
            .write_all(&buffer[..count])
            .map_err(|e| Error::io("write exported file; check free space", e))?;
        size -= count as u64;
    }
    Ok(())
}

fn write_padding<W: Write>(writer: &mut W, size: u64) -> Result<()> {
    let padding = (BLOCK as u64 - size % BLOCK as u64) % BLOCK as u64;
    if padding != 0 {
        writer
            .write_all(&vec![0u8; padding as usize])
            .map_err(|e| Error::io("write tar padding", e))?;
    }
    Ok(())
}

fn unique_staging(destination: &Path) -> PathBuf {
    let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let mut value = destination.as_os_str().to_os_string();
    value.push(format!(".staging-{}-{}", std::process::id(), sequence));
    PathBuf::from(value)
}

#[cfg(unix)]
fn is_executable(metadata: &fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    metadata.permissions().mode() & 0o100 != 0
}
#[cfg(windows)]
fn is_executable(_metadata: &fs::Metadata) -> bool {
    false
}
#[cfg(unix)]
fn set_executable(path: &Path, executable: bool) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(
        path,
        fs::Permissions::from_mode(if executable { 0o700 } else { 0o600 }),
    )
    .map_err(|e| Error::io("set exported file permissions", e))
}
#[cfg(windows)]
fn set_executable(_path: &Path, _executable: bool) -> Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "agent-vm-archive-test-{}-{}",
                std::process::id(),
                SEQUENCE.fetch_add(1, Ordering::Relaxed)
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

    fn round_trip(files: &[(&str, &[u8])]) -> (Vec<u8>, TransferSummary) {
        let temp = Temp::new();
        let source = temp.0.join("source");
        fs::create_dir(&source).unwrap();
        for (name, data) in files {
            let path = source.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, data).unwrap();
        }
        let mut archive = Vec::new();
        import_archive(&source, &mut archive, TransferLimits::default()).unwrap();
        let summary =
            export_archive(&*archive, &temp.0.join("output"), TransferLimits::default()).unwrap();
        for (name, data) in files {
            assert_eq!(fs::read(temp.0.join("output").join(name)).unwrap(), *data);
        }
        (archive, summary)
    }

    #[test]
    fn archive_round_trip_including_long_unicode_paths() {
        let long = "很长-".repeat(30);
        let (_, summary) = round_trip(&[
            ("hello.txt", b"hello"),
            ("dir/世界.txt", "内容".as_bytes()),
            (&format!("{}/file.bin", long), &[42u8; 8193]),
        ]);
        assert_eq!(summary.files, 3);
        assert!(summary.bytes > 8200);
    }

    #[test]
    fn malicious_entries_never_escape_destination() {
        for path in [
            "../escape",
            "/absolute",
            "C:/ads",
            "dir\\escape",
            "CON",
            "dir/./file",
            "dir/../file",
        ] {
            let mut archive = Vec::new();
            write_raw_header(&mut archive, path, 1, 0o644, 0, b'0').unwrap();
            archive.push(b'x');
            write_padding(&mut archive, 1).unwrap();
            archive.extend_from_slice(&[0u8; 1024]);
            let temp = Temp::new();
            let result = export_archive(&*archive, &temp.0.join("out"), TransferLimits::default());
            assert!(result.is_err(), "accepted {path}");
            assert!(!temp.0.join("escape").exists());
        }
    }

    #[test]
    fn links_and_truncated_payloads_are_rejected() {
        let mut archive = Vec::new();
        write_raw_header(&mut archive, "link", 0, 0o777, 0, b'2').unwrap();
        archive.extend_from_slice(&[0u8; 1024]);
        let temp = Temp::new();
        assert!(export_archive(&*archive, &temp.0.join("out"), TransferLimits::default()).is_err());
        assert!(export_archive(
            &archive[..512],
            &temp.0.join("out2"),
            TransferLimits::default()
        )
        .is_err());
    }

    #[test]
    fn checksum_corruption_is_detected() {
        let (mut archive, _) = round_trip(&[("file", b"contents")]);
        archive[0] ^= 1;
        let temp = Temp::new();
        assert!(export_archive(&*archive, &temp.0.join("out"), TransferLimits::default()).is_err());
    }
}
