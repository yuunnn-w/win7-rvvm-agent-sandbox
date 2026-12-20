// SPDX-License-Identifier: GPL-3.0-only
use std::path::{Path, PathBuf};

use crate::error::{Error, ErrorCode, Result};

mod lock;

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

pub use lock::{lock_path, DiskLock};

#[cfg(unix)]
pub use unix::{
    allocated_size, available_space, make_sparse, open_shared_read, preflight_host, process_exited,
    terminate_self,
};
#[cfg(windows)]
pub use windows::{
    absolute_path, allocated_size, available_space, install_crash_reporter, make_sparse,
    mark_handle_inheritable, open_shared_read, preflight_host, process_exited,
    repair_standard_handles, replace_file, suppress_standard_handle_inheritance, terminate_self,
    StdioInheritanceGuard,
};

/// Absolute and normalized, in the plain form a person would write in a config file.
#[cfg(unix)]
pub fn absolute_path(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Unix has no standard-handle hole to repair and no inheritable-handle leak to close: a forked
/// child gets exactly the descriptors it was given.
#[cfg(unix)]
pub fn repair_standard_handles() {}

#[cfg(unix)]
pub fn install_crash_reporter() {}

#[cfg(unix)]
pub struct StdioInheritanceGuard;

#[cfg(unix)]
pub fn suppress_standard_handle_inheritance() -> StdioInheritanceGuard {
    StdioInheritanceGuard
}

#[cfg(unix)]
pub fn mark_handle_inheritable(_file: &std::fs::File) {}

/// The nearest existing path at or above `path`.
///
/// Both platforms need this before asking the filesystem about free space or the
/// volume of a file that does not exist yet. A bare name ("work.img") has no
/// directory component, and its ancestor is the current directory — not an error.
pub(crate) fn existing_ancestor(path: &Path) -> Result<PathBuf> {
    let mut current = path;
    loop {
        if current.as_os_str().is_empty() {
            return std::env::current_dir()
                .map_err(|error| Error::io("resolve current directory", error));
        }
        if current.exists() {
            return Ok(current.to_path_buf());
        }
        current = match current.parent() {
            Some(parent) => parent,
            None => {
                return Err(Error::new(
                    ErrorCode::Configuration,
                    format!("no existing ancestor for {}", path.display()),
                ))
            }
        };
    }
}

#[cfg(unix)]
pub fn replace_file(
    source: &std::path::Path,
    destination: &std::path::Path,
) -> crate::error::Result<()> {
    std::fs::rename(source, destination)
        .map_err(|error| crate::error::Error::io("atomically replace file", error))
}

#[cfg(test)]
mod tests {
    use super::{existing_ancestor, open_shared_read};
    use std::io::Read;

    #[test]
    fn a_shared_read_handle_does_not_block_a_writer() {
        // The console mirror holds the serial log open while the emulator writes to it. On
        // Windows the reader's share modes decide whether that is allowed at all, which is what
        // a `start` right after a `stop` used to fail on.
        let directory = std::env::temp_dir().join(format!("agent-vm-share-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("serial.log");
        std::fs::write(
            &path,
            b"first boot
",
        )
        .unwrap();

        let mut reader = open_shared_read(&path).expect("shared read open");
        let writer = std::fs::OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(&path)
            .expect("the reader must not block a writer");
        drop(writer);

        let mut text = String::new();
        reader.read_to_string(&mut text).ok();
        let _ = std::fs::remove_dir_all(&directory);
    }

    use std::path::Path;

    #[cfg(windows)]
    #[test]
    fn a_verbatim_path_is_read_in_the_plain_form() {
        let plain = super::absolute_path(Path::new("\\\\?\\C:\\Windows\\explorer.exe"));
        assert_eq!(plain, Path::new("C:\\Windows\\explorer.exe"));
        // `\\?\UNC\` and `\\.\` are the same namespace in a different spelling.
        assert_eq!(
            super::absolute_path(Path::new("\\\\?\\UNC\\server\\share\\work.img")),
            Path::new("\\\\server\\share\\work.img")
        );
        assert_eq!(
            super::absolute_path(Path::new("\\\\.\\C:\\work.img")),
            Path::new("C:\\work.img")
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_relative_path_becomes_absolute_without_inheriting_a_verbatim_prefix() {
        let absolute = super::absolute_path(Path::new("nested/../work.img"));
        assert!(absolute.is_absolute());
        assert!(absolute.ends_with("work.img"));
        assert!(!absolute.to_string_lossy().starts_with("\\\\?\\"));
        let current = std::env::current_dir().expect("current directory");
        assert_eq!(absolute, current.join("work.img"));
    }

    #[cfg(unix)]
    #[test]
    fn a_relative_path_becomes_absolute() {
        // Only "absolute" is promised on this side. The Windows implementation also rewrites the
        // string (GetFullPathNameW resolves `.` and `..`), which is what keeps a config value
        // comparable with its own directory; a hand-written `..` here stays exactly as written and
        // still resolves to the same file.
        let absolute = super::absolute_path(Path::new("work.img"));
        assert!(absolute.is_absolute());
        assert_eq!(
            absolute,
            std::env::current_dir()
                .expect("current directory")
                .join("work.img")
        );
    }

    #[test]
    fn bare_name_falls_back_to_the_current_directory() {
        let expected = std::env::current_dir().expect("current directory");
        assert_eq!(
            existing_ancestor(Path::new("work.img")).expect("ancestor"),
            expected
        );
    }

    #[test]
    fn missing_directories_walk_up_to_the_nearest_existing_one() {
        let root = std::env::temp_dir().join(format!("agent-vm-ancestor-{}", std::process::id()));
        std::fs::create_dir_all(&root).expect("create temp root");
        let deep = root.join("a").join("b").join("file.img");
        assert_eq!(existing_ancestor(&deep).expect("ancestor"), root);
        std::fs::remove_dir_all(&root).expect("remove temp root");
    }
}
