// SPDX-License-Identifier: GPL-3.0-only
use crate::error::{Error, ErrorCode, Result};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(feature = "ssh")]
pub mod ssh;

static TASK_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug)]
pub struct ConnectionConfig {
    pub endpoint: crate::config::SshEndpoint,
    pub user: String,
    pub private_key: std::path::PathBuf,
    pub host_key_file: std::path::PathBuf,
    pub trust_on_first_use: bool,
    pub timeout_seconds: u64,
}

impl ConnectionConfig {
    pub fn validate(&self) -> Result<()> {
        if self.user.is_empty()
            || !self
                .user
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.')
        {
            return Err(Error::new(
                ErrorCode::Configuration,
                "SSH user must be a simple ASCII account name",
            ));
        }
        if self.timeout_seconds == 0 || self.timeout_seconds > 86400 {
            return Err(Error::new(
                ErrorCode::Configuration,
                "SSH timeout must be between 1 and 86400 seconds",
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct TaskSpec {
    pub id: String,
    pub cwd: String,
    pub environment: BTreeMap<String, String>,
    pub command: Vec<String>,
    pub timeout_seconds: u64,
    pub output_limit: usize,
    pub memory_limit_mib: Option<u64>,
    pub pid_limit: Option<u32>,
    pub stdin: Vec<u8>,
}

impl TaskSpec {
    pub fn new(command: Vec<String>) -> Result<Self> {
        let spec = Self {
            id: new_task_id(),
            cwd: "/workspace".into(),
            environment: BTreeMap::new(),
            command,
            timeout_seconds: 3600,
            output_limit: 1024 * 1024,
            memory_limit_mib: None,
            pid_limit: None,
            stdin: Vec::new(),
        };
        spec.validate()?;
        Ok(spec)
    }

    pub fn validate(&self) -> Result<()> {
        validate_task_id(&self.id)?;
        if self.command.is_empty() || self.command.iter().any(|arg| arg.as_bytes().contains(&0)) {
            return Err(Error::new(
                ErrorCode::Configuration,
                "task command must be non-empty and contain no NUL",
            ));
        }
        validate_guest_directory(&self.cwd)?;
        if self.timeout_seconds == 0 || self.timeout_seconds > 86400 {
            return Err(Error::new(
                ErrorCode::Configuration,
                "task timeout must be between 1 and 86400 seconds",
            ));
        }
        if self.output_limit < 4096 || self.output_limit > 64 * 1024 * 1024 {
            return Err(Error::new(
                ErrorCode::Configuration,
                "task output limit must be between 4 KiB and 64 MiB",
            ));
        }
        if self.stdin.len() > 64 * 1024 * 1024 {
            return Err(Error::new(
                ErrorCode::Configuration,
                "task stdin exceeds 64 MiB",
            ));
        }
        if self
            .memory_limit_mib
            .is_some_and(|v| !(16..=16384).contains(&v))
        {
            return Err(Error::new(
                ErrorCode::Configuration,
                "task memory limit must be between 16 and 16384 MiB",
            ));
        }
        if self.pid_limit.is_some_and(|v| !(1..=4096).contains(&v)) {
            return Err(Error::new(
                ErrorCode::Configuration,
                "task PID limit must be between 1 and 4096",
            ));
        }
        for (key, value) in &self.environment {
            if !allowed_environment(key) || value.as_bytes().contains(&0) {
                return Err(Error::new(
                    ErrorCode::Configuration,
                    format!(
                        "environment variable {} is not allowed or contains NUL",
                        key
                    ),
                ));
            }
        }
        Ok(())
    }

    pub fn to_json(&self) -> Result<String> {
        self.validate()?;
        let mut json = String::with_capacity(1024 + self.stdin.len() * 4 / 3);
        write!(
            json,
            "{{\"format\":1,\"id\":\"{}\",\"cwd\":\"{}\",\"command\":[",
            json_escape(&self.id),
            json_escape(&self.cwd)
        )
        .unwrap();
        for (index, argument) in self.command.iter().enumerate() {
            if index != 0 {
                json.push(',');
            }
            write!(json, "\"{}\"", json_escape(argument)).unwrap();
        }
        json.push_str("],\"environment\":{");
        for (index, (key, value)) in self.environment.iter().enumerate() {
            if index != 0 {
                json.push(',');
            }
            write!(json, "\"{}\":\"{}\"", json_escape(key), json_escape(value)).unwrap();
        }
        writeln!(json, "}},\"timeout_seconds\":{},\"output_limit\":{},\"memory_limit_mib\":{},\"pid_limit\":{},\"stdin_base64\":\"{}\"}}",
            self.timeout_seconds, self.output_limit,
            self.memory_limit_mib.map(|v| v.to_string()).unwrap_or_else(|| "null".into()),
            self.pid_limit.map(|v| v.to_string()).unwrap_or_else(|| "null".into()),
            base64(&self.stdin)).unwrap();
        Ok(json)
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TaskOutput {
    pub status: i32,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub stdout_truncated: bool,
    pub stderr_truncated: bool,
    pub timed_out: bool,
}

#[derive(Debug)]
pub struct BoundedBuffer {
    bytes: Vec<u8>,
    limit: usize,
    truncated: bool,
}

impl BoundedBuffer {
    pub fn new(limit: usize) -> Self {
        Self {
            bytes: Vec::new(),
            limit,
            truncated: false,
        }
    }
    pub fn push(&mut self, data: &[u8]) {
        let remaining = self.limit.saturating_sub(self.bytes.len());
        let count = remaining.min(data.len());
        self.bytes.extend_from_slice(&data[..count]);
        if count != data.len() {
            self.truncated = true;
        }
    }
    pub fn finish(self) -> (Vec<u8>, bool) {
        (self.bytes, self.truncated)
    }
}

pub fn validate_task_id(id: &str) -> Result<()> {
    if id.is_empty()
        || id.len() > 64
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.')
        || id.starts_with('.')
    {
        return Err(Error::new(
            ErrorCode::Configuration,
            "task ID must be 1-64 ASCII alphanumerics, '-', '_' or '.', and cannot start with '.'",
        ));
    }
    Ok(())
}

pub fn validate_guest_directory(path: &str) -> Result<()> {
    if path != "/workspace" && !path.starts_with("/workspace/") {
        return Err(Error::new(
            ErrorCode::Configuration,
            "guest working directory must be /workspace or one of its descendants",
        ));
    }
    if path.as_bytes().contains(&0)
        || path.split('/').any(|part| part == "." || part == "..")
        || path.contains("//")
    {
        return Err(Error::new(
            ErrorCode::Configuration,
            "guest working directory contains a non-canonical component",
        ));
    }
    Ok(())
}

pub fn shell_quote(value: &str) -> String {
    if !value.is_empty()
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_./:=+,-".contains(&b))
    {
        return value.to_owned();
    }
    format!("'{}'", value.replace('\'', "'\"'\"'"))
}

fn json_escape(value: &str) -> String {
    let mut out = String::new();
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            c if c.is_control() => write!(out, "\\u{:04x}", c as u32).unwrap(),
            c => out.push(c),
        }
    }
    out
}

fn base64(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let value = ((chunk[0] as u32) << 16)
            | ((chunk.get(1).copied().unwrap_or(0) as u32) << 8)
            | chunk.get(2).copied().unwrap_or(0) as u32;
        out.push(TABLE[((value >> 18) & 63) as usize] as char);
        out.push(TABLE[((value >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((value >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(value & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn allowed_environment(key: &str) -> bool {
    const ALLOWED: &[&str] = &[
        "PATH",
        "HOME",
        "LANG",
        "LC_ALL",
        "CC",
        "CXX",
        "AR",
        "CFLAGS",
        "CXXFLAGS",
        "LDFLAGS",
        "CARGO_HOME",
        "RUSTFLAGS",
        "GOPATH",
        "GOPROXY",
        "GOFLAGS",
        "GOOS",
        "GOARCH",
        "GOAMD64",
        "GORISCV64",
        "CGO_ENABLED",
        "CARGO_NET_OFFLINE",
        "NPM_CONFIG_OFFLINE",
        "SOURCE_DATE_EPOCH",
        "PYTHONPATH",
        "PIP_NO_INDEX",
        "PIP_FIND_LINKS",
    ];
    ALLOWED.contains(&key)
        || key.starts_with("AGENT_")
            && key
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
}

fn new_task_id() -> String {
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let sequence = TASK_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    format!("agent-{}-{}-{}", time, std::process::id(), sequence)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_description_is_structured_json_not_shell_code() {
        let mut spec = TaskSpec::new(vec![
            "sh".into(),
            "-c".into(),
            "printf '%s' \"$(id)\"".into(),
        ])
        .unwrap();
        spec.environment
            .insert("GOPROXY".into(), "off; touch /bad".into());
        spec.stdin = b"abc".to_vec();
        let rendered = spec.to_json().unwrap();
        assert!(rendered.contains("\"GOPROXY\":\"off; touch /bad\""));
        assert!(rendered.contains("printf '%s' \\\"$(id)\\\""));
        assert!(rendered.contains("\"stdin_base64\":\"YWJj\""));
        assert!(!rendered.contains("agent-task start"));
        assert_eq!(shell_quote("a; id"), "'a; id'");
    }

    #[test]
    fn task_spec_rejects_escape_and_unbounded_resources() {
        for id in ["", ".hidden", "../x", "a/b", "a b"] {
            assert!(validate_task_id(id).is_err());
        }
        for cwd in [
            "/",
            "/workspace/../etc",
            "/workspace//x",
            "/tmp",
            "workspace",
        ] {
            assert!(validate_guest_directory(cwd).is_err());
        }
        let mut spec = TaskSpec::new(vec!["true".into()]).unwrap();
        spec.timeout_seconds = 0;
        assert!(spec.validate().is_err());
        spec.timeout_seconds = 1;
        spec.environment
            .insert("LD_PRELOAD".into(), "/tmp/evil.so".into());
        assert!(spec.validate().is_err());
    }

    #[test]
    fn output_limit_keeps_memory_bounded_and_records_truncation() {
        let mut output = BoundedBuffer::new(4);
        output.push(b"ab");
        output.push(b"cdef");
        assert_eq!(output.finish(), (b"abcd".to_vec(), true));
    }
}
