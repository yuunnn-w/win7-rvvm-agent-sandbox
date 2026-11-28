// SPDX-License-Identifier: GPL-3.0-only
#![deny(unsafe_op_in_unsafe_fn)]
// Unsafe is confined to platform handles and explicitly featured FFI adapters.

pub mod cli;
pub mod config;
pub mod disk;
pub mod engine;
pub mod error;
pub mod hash;
pub mod platform;
pub mod task;
pub mod transfer;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const RVVM_COMMIT: &str = "abb3ace2cd5a8ed7be00394212551abd630745e1";
