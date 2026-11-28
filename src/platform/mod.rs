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
pub use windows::{allocated_size, available_space, make_sparse, preflight_host};
