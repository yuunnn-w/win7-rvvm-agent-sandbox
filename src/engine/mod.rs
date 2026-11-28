// SPDX-License-Identifier: GPL-3.0-only
use crate::config::RunConfig;
use crate::error::Result;
use std::path::PathBuf;

#[cfg(feature = "rvvm")]
mod rvvm;

#[derive(Debug)]
pub struct RunReport {
    pub disk: PathBuf,
    pub created: bool,
    pub ephemeral: bool,
    pub interrupted: bool,
}

#[cfg(feature = "rvvm")]
pub fn run(config: &RunConfig) -> Result<RunReport> {
    rvvm::run(config)
}

#[cfg(not(feature = "rvvm"))]
pub fn run(_config: &RunConfig) -> Result<RunReport> {
    Err(crate::error::Error::new(crate::error::ErrorCode::Unsupported, "this binary was built without the rvvm feature; use scripts/build-rvvm.sh and a pinned firmware payload"))
}
