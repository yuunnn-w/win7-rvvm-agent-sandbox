// SPDX-License-Identifier: GPL-3.0-only
use crate::error::{Error, ErrorCode, Result};
use std::fs::File;
#[cfg(test)]
use std::io::Write;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const GIB: u64 = 1024 * 1024 * 1024;
const EXT4_SUPERBLOCK_OFFSET: u64 = 1024;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CapacityReport {
    pub raw_bytes: u64,
    pub filesystem_total_bytes: u64,
    pub filesystem_used_bytes: u64,
    pub minimum_with_headroom_bytes: u64,
}

pub fn validate_capacity(path: &Path, requested_gib: u64) -> Result<CapacityReport> {
    let report = inspect_capacity(path)?;
    let requested_bytes = requested_gib.checked_mul(GIB).ok_or_else(|| {
        Error::new(
            ErrorCode::Configuration,
            "configured disk size overflows host offsets",
        )
    })?;
    let minimum = report
        .raw_bytes
        .max(report.filesystem_total_bytes)
        .max(report.minimum_with_headroom_bytes);
    if requested_bytes < minimum {
        let detail = if report.minimum_with_headroom_bytes
            > report.raw_bytes.max(report.filesystem_total_bytes)
        {
            format!(
                "guest filesystem uses {} bytes; capacity must be at least 120% = {} bytes",
                report.filesystem_used_bytes, report.minimum_with_headroom_bytes
            )
        } else {
            format!(
                "raw disk/filesystem currently require at least {} bytes",
                report.raw_bytes.max(report.filesystem_total_bytes)
            )
        };
        return Err(Error::new(
            ErrorCode::Configuration,
            format!(
                "configured disk size {} GiB ({} bytes) is too small: {}. Increase disk_size_gib or --disk-size-gib; automatic shrink is forbidden",
                requested_gib, requested_bytes, detail
            ),
        ));
    }
    Ok(report)
}

pub fn inspect_capacity(path: &Path) -> Result<CapacityReport> {
    let mut file = File::open(path).map_err(|error| {
        Error::io(
            format!("open disk for capacity check {}", path.display()),
            error,
        )
    })?;
    let raw_bytes = file
        .metadata()
        .map_err(|error| Error::io("read raw disk size", error))?
        .len();
    let (filesystem_total_bytes, filesystem_used_bytes) =
        ext4_usage(&mut file)?.unwrap_or_default();
    let minimum_with_headroom_bytes = checked_headroom(filesystem_used_bytes)?;
    Ok(CapacityReport {
        raw_bytes,
        filesystem_total_bytes,
        filesystem_used_bytes,
        minimum_with_headroom_bytes,
    })
}

fn checked_headroom(used: u64) -> Result<u64> {
    used.checked_mul(6)
        .and_then(|value| value.checked_add(4))
        .map(|value| value / 5)
        .ok_or_else(|| {
            Error::new(
                ErrorCode::Configuration,
                "guest used-space calculation overflow",
            )
        })
}

fn ext4_usage(file: &mut File) -> Result<Option<(u64, u64)>> {
    let mut offsets = partition_offsets(file)?;
    offsets.extend([1024 * 1024, 0, 512 * 1024]);
    offsets.sort_unstable();
    offsets.dedup();
    for offset in offsets {
        let start = offset + EXT4_SUPERBLOCK_OFFSET;
        if start + 1024
            > file
                .metadata()
                .map_err(|error| Error::io("stat image", error))?
                .len()
        {
            continue;
        }
        let mut superblock = [0u8; 1024];
        file.seek(SeekFrom::Start(start))
            .and_then(|_| file.read_exact(&mut superblock))
            .map_err(|error| Error::io("read ext4 superblock", error))?;
        if le16(&superblock[56..58]) != 0xef53 {
            continue;
        }
        let block_log = le32(&superblock[24..28]);
        if block_log > 6 {
            return Err(Error::new(
                ErrorCode::Integrity,
                "invalid ext4 block size logarithm",
            ));
        }
        let block_size = 1024u64
            .checked_shl(block_log)
            .ok_or_else(|| Error::new(ErrorCode::Integrity, "ext4 block size overflow"))?;
        let free_blocks = le32(&superblock[12..16]) as u64;
        let blocks =
            (le32(&superblock[4..8]) as u64) | ((le32(&superblock[0x150..0x154]) as u64) << 32);
        let free_high = le32(&superblock[0x158..0x15c]) as u64;
        let free_blocks = free_blocks | (free_high << 32);
        if blocks == 0 || free_blocks > blocks {
            return Err(Error::new(
                ErrorCode::Integrity,
                "ext4 superblock has impossible free/block counts",
            ));
        }
        let total = blocks.checked_mul(block_size).ok_or_else(|| {
            Error::new(
                ErrorCode::Integrity,
                "ext4 logical capacity overflows offsets",
            )
        })?;
        let used = (blocks - free_blocks)
            .checked_mul(block_size)
            .ok_or_else(|| {
                Error::new(ErrorCode::Integrity, "ext4 used capacity overflows offsets")
            })?;
        return Ok(Some((total, used)));
    }
    Ok(None)
}

fn partition_offsets(file: &mut File) -> Result<Vec<u64>> {
    let mut mbr = [0u8; 512];
    file.seek(SeekFrom::Start(0))
        .and_then(|_| file.read_exact(&mut mbr))
        .map_err(|error| Error::io("read disk partition table", error))?;
    let mut offsets = Vec::new();
    if mbr[510..512] == [0x55, 0xaa] {
        for entry in 0..4 {
            let offset = 446 + entry * 16;
            if mbr[offset + 4] != 0 {
                let start = le32(&mbr[offset + 8..offset + 12]) as u64;
                if start > 0 {
                    offsets.push(start * 512);
                }
            }
        }
    }
    let mut header = [0u8; 512];
    file.seek(SeekFrom::Start(512))
        .and_then(|_| file.read_exact(&mut header))
        .map_err(|error| Error::io("read GPT header", error))?;
    if &header[..8] == b"EFI PART" {
        let first_lba = le64(&header[72..80]);
        let count = le32(&header[80..84]) as usize;
        let entry_size = le32(&header[84..88]) as usize;
        if !(128..=4096).contains(&entry_size) || count > 16384 {
            return Err(Error::new(
                ErrorCode::Integrity,
                "invalid GPT entry geometry",
            ));
        }
        for index in 0..count {
            let position = first_lba
                .checked_mul(512)
                .and_then(|base| base.checked_add((index * entry_size) as u64))
                .ok_or_else(|| Error::new(ErrorCode::Integrity, "GPT entry offset overflow"))?;
            let mut entry = vec![0u8; entry_size];
            file.seek(SeekFrom::Start(position))
                .and_then(|_| file.read_exact(&mut entry))
                .map_err(|error| Error::io("read GPT partition entry", error))?;
            if entry[..16].iter().all(|byte| *byte == 0) {
                continue;
            }
            let first_sector = le64(&entry[32..40]);
            if first_sector > 0 {
                offsets.push(first_sector.checked_mul(512).ok_or_else(|| {
                    Error::new(ErrorCode::Integrity, "GPT partition offset overflow")
                })?);
            }
        }
    }
    Ok(offsets)
}

fn le16(bytes: &[u8]) -> u16 {
    u16::from_le_bytes(bytes.try_into().unwrap())
}

fn le32(bytes: &[u8]) -> u32 {
    u32::from_le_bytes(bytes.try_into().unwrap())
}

fn le64(bytes: &[u8]) -> u64 {
    u64::from_le_bytes(bytes.try_into().unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn superblock(total_blocks: u32, free_blocks: u32, block_size: u32) -> [u8; 1024] {
        let mut value = [0u8; 1024];
        value[4..8].copy_from_slice(&total_blocks.to_le_bytes());
        value[12..16].copy_from_slice(&free_blocks.to_le_bytes());
        value[24..28].copy_from_slice(&(block_size / 1024).trailing_zeros().to_le_bytes());
        value[56..58].copy_from_slice(&0xef53u16.to_le_bytes());
        value
    }

    #[test]
    fn capacity_counts_used_blocks_not_free_space() {
        let path =
            std::env::temp_dir().join(format!("agent-vm-capacity-{}.img", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut file = File::create(&path).unwrap();
        file.set_len(16 * GIB).unwrap();
        file.seek(SeekFrom::Start(1024 * 1024 + 1024)).unwrap();
        // 8 GiB total, 3 GiB used, at 4096-byte blocks.
        file.write_all(&superblock(2 * 1024 * 1024, 1024 * 1024 + 262144, 4096))
            .unwrap();
        drop(file);
        let report = inspect_capacity(&path).unwrap();
        assert_eq!(report.filesystem_used_bytes, 3 * GIB);
        assert_eq!(report.minimum_with_headroom_bytes, (18 * GIB).div_ceil(5));
        assert!(validate_capacity(&path, 2).is_err());
        assert!(validate_capacity(&path, 4).is_err());
        assert!(validate_capacity(&path, 16).is_ok());
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn mbr_partition_offset_is_discovered() {
        let path =
            std::env::temp_dir().join(format!("agent-vm-mbr-capacity-{}.img", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut file = File::create(&path).unwrap();
        file.set_len(8 * GIB).unwrap();
        file.seek(SeekFrom::Start(0)).unwrap();
        let mut mbr = [0u8; 512];
        mbr[446 + 4] = 0x83;
        mbr[446 + 8..446 + 12].copy_from_slice(&8192u32.to_le_bytes());
        mbr[510] = 0x55;
        mbr[511] = 0xaa;
        file.write_all(&mbr).unwrap();
        file.seek(SeekFrom::Start(4 * 1024 * 1024 + 1024)).unwrap();
        file.write_all(&superblock(2 * 1024 * 1024, 1536 * 1024, 4096))
            .unwrap();
        drop(file);
        let report = inspect_capacity(&path).unwrap();
        assert_eq!(report.filesystem_used_bytes, 2 * GIB);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn gpt_partition_offset_is_discovered() {
        let path =
            std::env::temp_dir().join(format!("agent-vm-gpt-capacity-{}.img", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut file = File::create(&path).unwrap();
        file.set_len(16 * GIB).unwrap();
        let mut header = [0u8; 512];
        header[..8].copy_from_slice(b"EFI PART");
        header[72..80].copy_from_slice(&2u64.to_le_bytes());
        header[80..84].copy_from_slice(&1u32.to_le_bytes());
        header[84..88].copy_from_slice(&128u32.to_le_bytes());
        file.seek(SeekFrom::Start(512)).unwrap();
        file.write_all(&header).unwrap();
        let mut entry = [0u8; 128];
        entry[0] = 1;
        entry[32..40].copy_from_slice(&16384u64.to_le_bytes());
        file.seek(SeekFrom::Start(1024)).unwrap();
        file.write_all(&entry).unwrap();
        file.seek(SeekFrom::Start(8 * 1024 * 1024 + 1024)).unwrap();
        file.write_all(&superblock(2 * 1024 * 1024, 1536 * 1024, 4096))
            .unwrap();
        drop(file);
        let report = inspect_capacity(&path).unwrap();
        assert_eq!(report.filesystem_used_bytes, 2 * GIB);
        let _ = std::fs::remove_file(path);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn real_ext4_superblock_matches_expected_geometry() {
        let mkfs = Path::new("/usr/sbin/mkfs.ext4");
        if !mkfs.exists() {
            return;
        }
        let path =
            std::env::temp_dir().join(format!("agent-vm-real-ext4-{}.img", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let status = std::process::Command::new(mkfs)
            .args(["-q", "-F", "-b", "4096", "-O", "^has_journal"])
            .arg(&path)
            .arg("16384")
            .status()
            .unwrap();
        assert!(status.success());
        let report = inspect_capacity(&path).unwrap();
        assert_eq!(report.filesystem_total_bytes, 64 * 1024 * 1024);
        assert!(report.filesystem_used_bytes > 0);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn truncated_raw_disk_is_rejected_even_if_filesystem_is_small() {
        let path =
            std::env::temp_dir().join(format!("agent-vm-truncated-{}.img", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut file = File::create(&path).unwrap();
        file.set_len(3 * GIB).unwrap();
        file.seek(SeekFrom::Start(1024 * 1024 + 1024)).unwrap();
        file.write_all(&superblock(262144, 262144, 4096)).unwrap();
        drop(file);
        assert!(validate_capacity(&path, 2).is_err());
        assert!(validate_capacity(&path, 3).is_ok());
        let _ = std::fs::remove_file(path);
    }
}
