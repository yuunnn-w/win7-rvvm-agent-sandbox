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
    allocated_size, available_space, make_sparse, open_shared_read, preflight_host, process_exited,
    replace_file, terminate_self,
};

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
