// SPDX-License-Identifier: GPL-3.0-only
use crate::error::{Error, ErrorCode, Result};
use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Profile {
    Minimal,
    AgentDev,
}

impl Profile {
    pub fn memory_mib(self) -> u64 {
        match self {
            Self::Minimal => 256,
            Self::AgentDev => 1024,
        }
    }
    pub fn jit_cache_mib(self) -> u64 {
        16
    }
    pub fn vcpus(self) -> u32 {
        1
    }
}

impl FromStr for Profile {
    type Err = Error;
    fn from_str(value: &str) -> Result<Self> {
        match value {
            "minimal" => Ok(Self::Minimal),
            "agent-dev" => Ok(Self::AgentDev),
            _ => Err(Error::new(
                ErrorCode::Configuration,
                format!("unknown profile '{}'; expected minimal or agent-dev", value),
            )),
        }
    }
}

impl fmt::Display for Profile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Minimal => "minimal",
            Self::AgentDev => "agent-dev",
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NetworkMode {
    Off,
    Isolated,
    Nat,
}

impl FromStr for NetworkMode {
    type Err = Error;
    fn from_str(value: &str) -> Result<Self> {
        match value {
            "off" => Ok(Self::Off),
            "isolated" => Ok(Self::Isolated),
            "nat" => Ok(Self::Nat),
            _ => Err(Error::new(
                ErrorCode::Configuration,
                format!(
                    "unknown network mode '{}'; expected off, isolated or nat",
                    value
                ),
            )),
        }
    }
}

impl fmt::Display for NetworkMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Off => "off",
            Self::Isolated => "isolated",
            Self::Nat => "nat",
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ConsoleMode {
    Stdio,
    File,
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

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SshEndpoint {
    pub address: [u8; 4],
    pub port: u16,
}

impl SshEndpoint {
    pub fn is_loopback(&self) -> bool {
        self.address[0] == 127
    }

    pub fn forward_spec(&self) -> String {
        format!("tcp/{}=22", self)
    }
}

impl FromStr for SshEndpoint {
    type Err = Error;
    fn from_str(value: &str) -> Result<Self> {
        let (host, port) = value.rsplit_once(':').ok_or_else(|| {
            Error::new(ErrorCode::Configuration, "SSH endpoint must be IPv4:port")
        })?;
        if host.contains(':') || host.contains('[') || host.contains(']') {
            return Err(Error::new(
                ErrorCode::Configuration,
                "only IPv4 SSH listen addresses are supported in v0.1",
            ));
        }
        let octets: std::result::Result<Vec<u8>, _> =
            host.split('.').map(str::parse::<u8>).collect();
        let octets =
            octets.map_err(|_| Error::new(ErrorCode::Configuration, "invalid SSH IPv4 address"))?;
        if octets.len() != 4 {
            return Err(Error::new(
                ErrorCode::Configuration,
                "invalid SSH IPv4 address",
            ));
        }
        let port = port
            .parse::<u16>()
            .map_err(|_| Error::new(ErrorCode::Configuration, "invalid SSH port"))?;
        if port == 0 {
            return Err(Error::new(
                ErrorCode::Configuration,
                "SSH port must be non-zero",
            ));
        }
        Ok(Self {
            address: [octets[0], octets[1], octets[2], octets[3]],
            port,
        })
    }
}

impl fmt::Display for SshEndpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}.{}.{}.{}:{}",
            self.address[0], self.address[1], self.address[2], self.address[3], self.port
        )
    }
}

#[derive(Clone, Debug)]
pub struct RunConfig {
    pub template: PathBuf,
    pub disk: PathBuf,
    pub profile: Profile,
    pub network: NetworkMode,
    pub ssh: Option<SshEndpoint>,
    pub console: ConsoleMode,
    pub console_log: PathBuf,
    pub console_log_limit: u64,
    pub ephemeral: bool,
    pub allow_remote_ssh: bool,
}

impl RunConfig {
    pub fn validate(&self) -> Result<()> {
        if self.template == self.disk {
            return Err(Error::new(
                ErrorCode::Configuration,
                "template and work disk must be different paths",
            ));
        }
        if self.network == NetworkMode::Off && self.ssh.is_some() {
            return Err(Error::new(
                ErrorCode::Configuration,
                "--network off cannot be combined with SSH forwarding",
            ));
        }
        if self.network != NetworkMode::Off && self.ssh.is_none() {
            return Err(Error::new(
                ErrorCode::Configuration,
                "network modes isolated and nat require an explicit SSH endpoint",
            ));
        }
        if self.ssh.as_ref().is_some_and(|ssh| !ssh.is_loopback()) && !self.allow_remote_ssh {
            return Err(Error::new(
                ErrorCode::Configuration,
                "non-loopback SSH requires --allow-remote-ssh after key and ACL review",
            ));
        }
        if self.console_log_limit < 4096 || self.console_log_limit > 1024 * 1024 * 1024 {
            return Err(Error::new(
                ErrorCode::Configuration,
                "console log limit must be between 4 KiB and 1 GiB",
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_budgets_are_explicit() {
        assert_eq!(Profile::AgentDev.memory_mib(), 1024);
        assert_eq!(Profile::Minimal.memory_mib(), 256);
        assert_eq!(Profile::Minimal.vcpus(), 1);
    }

    #[test]
    fn endpoint_rejects_ambiguous_or_invalid_values() {
        let endpoint = "127.0.0.1:2222".parse::<SshEndpoint>().unwrap();
        assert!(endpoint.is_loopback());
        assert_eq!(endpoint.forward_spec(), "tcp/127.0.0.1:2222=22");
        for value in [
            "localhost:22",
            "127.0.0.1",
            "127.0.0.1:0",
            "[::1]:22",
            "1.2.3:22",
            "1.2.3.4:65536",
        ] {
            assert!(value.parse::<SshEndpoint>().is_err(), "accepted {value}");
        }
    }

    #[test]
    fn isolated_network_has_no_implicit_open_egress() {
        assert_eq!(
            "isolated".parse::<NetworkMode>().unwrap(),
            NetworkMode::Isolated
        );
        assert!("public".parse::<NetworkMode>().is_err());
    }
}
