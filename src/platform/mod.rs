// SPDX-License-Identifier: GPL-3.0-only
mod lock;

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

pub use lock::{lock_path, DiskLock};

#[cfg(unix)]
pub use unix::{allocated_size, available_space, make_sparse, preflight_host};
#[cfg(windows)]
pub use windows::{allocated_size, available_space, make_sparse, preflight_host, replace_file};

#[cfg(unix)]
pub fn replace_file(
    source: &std::path::Path,
    destination: &std::path::Path,
) -> crate::error::Result<()> {
    std::fs::rename(source, destination)
        .map_err(|error| crate::error::Error::io("atomically replace file", error))
}
