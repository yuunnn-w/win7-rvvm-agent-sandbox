// SPDX-License-Identifier: GPL-3.0-only
use crate::error::{Error, ErrorCode, Result};
use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NetworkMode {
    Off,
    On,
}

impl FromStr for NetworkMode {
    type Err = Error;
    fn from_str(value: &str) -> Result<Self> {
        match value {
            "off" => Ok(Self::Off),
            "on" | "nat" => Ok(Self::On),
            _ => Err(Error::new(
                ErrorCode::Configuration,
                "network must be on or off",
            )),
        }
    }
}

impl fmt::Display for NetworkMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Off => "off",
            Self::On => "on",
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConsoleMode {
    Stdio,
    File,
}

impl fmt::Display for ConsoleMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Stdio => "stdio",
            Self::File => "file",
        })
    }
}

impl FromStr for ConsoleMode {
    type Err = Error;
    fn from_str(value: &str) -> Result<Self> {
        match value {
            "stdio" => Ok(Self::Stdio),
            "file" => Ok(Self::File),
            _ => Err(Error::new(
                ErrorCode::Configuration,
                "console must be stdio or file",
            )),
        }
    }
}

#[derive(Clone, Debug)]
pub struct RunConfig {
    pub image: PathBuf,
    pub disk: PathBuf,
    pub hardware: crate::settings::Hardware,
    pub expand_disk: Option<u64>,
    pub network: NetworkMode,
    pub console: ConsoleMode,
    pub console_log: PathBuf,
    pub console_log_limit: u64,
    pub ephemeral: bool,
    pub instance_file: PathBuf,
    pub ports_file: PathBuf,
    pub settings_file: Option<PathBuf>,
    pub image_explicit: bool,
    pub disk_explicit: bool,
    pub attach_console: bool,
    pub console_settings: Option<crate::settings::Settings>,
}

impl Default for RunConfig {
    fn default() -> Self {
        let disk = PathBuf::from("agent-work.img");
        Self {
            image: PathBuf::from("agent-template.img"),
            instance_file: sibling_with_suffix(&disk, ".instance.json"),
            ports_file: sibling_with_suffix(
                &sibling_with_suffix(&disk, ".instance.json"),
                ".ports.json",
            ),
            disk,
            hardware: crate::settings::Hardware::default(),
            expand_disk: None,
            network: NetworkMode::On,
            console: ConsoleMode::File,
            console_log: PathBuf::from("logs/serial.log"),
            console_log_limit: 16 * 1024 * 1024,
            ephemeral: false,
            settings_file: None,
            image_explicit: false,
            disk_explicit: false,
            attach_console: false,
            console_settings: None,
        }
    }
}

impl RunConfig {
    pub fn set_disk(&mut self, path: PathBuf) {
        self.disk = path.clone();
        self.instance_file = sibling_with_suffix(&path, ".instance.json");
        self.ports_file = sibling_with_suffix(&self.instance_file, ".ports.json");
    }

    pub fn validate(&self) -> Result<()> {
        if self.image == self.disk {
            return Err(Error::new(
                ErrorCode::Configuration,
                "template and work disk must be different paths",
            ));
        }
        self.hardware.validate()?;
        if let Some(size) = self.expand_disk {
            if size == 0 {
                return Err(Error::new(
                    ErrorCode::Configuration,
                    "disk expansion size must be positive",
                ));
            }
        }
        if self.instance_file == self.disk || self.ports_file == self.disk {
            return Err(Error::new(
                ErrorCode::Configuration,
                "instance metadata and work disk must be different paths",
            ));
        }
        Ok(())
    }
}

pub fn sibling_with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut value = path.as_os_str().to_os_string();
    value.push(suffix);
    PathBuf::from(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_online_and_directly_configurable() {
        let config = RunConfig::default();
        assert_eq!(config.network, NetworkMode::On);
        assert_eq!(config.hardware.memory_mib, 2048);
        assert_eq!(config.hardware.cpus, 2);
        assert_eq!(
            config.instance_file,
            PathBuf::from("agent-work.img.instance.json")
        );
        assert!("isolated".parse::<NetworkMode>().is_err());
        assert_eq!("nat".parse::<NetworkMode>().unwrap(), NetworkMode::On);
    }

    #[test]
    fn only_structural_configuration_errors_remain() {
        let mut config = RunConfig {
            hardware: crate::settings::Hardware {
                memory_mib: 0,
                ..crate::settings::Hardware::default()
            },
            ..RunConfig::default()
        };
        assert!(config.validate().is_err());
        config.hardware.memory_mib = 8192;
        config.hardware.cpus = 8;
        config.console_log_limit = 0;
        assert!(config.validate().is_ok());
    }
}
