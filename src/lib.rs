// SPDX-License-Identifier: GPL-3.0-only
#![deny(unsafe_op_in_unsafe_fn)]
// Unsafe is confined to platform handles and explicitly featured FFI adapters.

pub mod capacity;
pub mod cli;
pub mod config;
pub mod console;
pub mod control;
pub mod disk;
pub mod engine;
pub mod error;
pub mod hash;
pub mod instance;
pub mod json;
pub mod platform;
pub mod publisher;
pub mod settings;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const RVVM_COMMIT: &str = "0056633b9a759ec833bf4f957258f202ed5daf1f";
