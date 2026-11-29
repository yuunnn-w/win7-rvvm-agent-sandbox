// SPDX-License-Identifier: GPL-3.0-only
use std::fmt;
use std::io;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ErrorCode {
    Usage,
    Configuration,
    Io,
    Busy,
    Timeout,
    Backend,
    Integrity,
    Unsupported,
    Remote,
}

#[derive(Debug)]
pub struct Error {
    pub code: ErrorCode,
    pub message: String,
}

impl ErrorCode {
    /// The exit code a process produces for this error, and the reverse. Kept next to
    /// `exit_code` so a message about a child process cannot drift away from the table
    /// in docs/OPERATIONS.md.
    pub fn from_exit_code(value: i32) -> Option<ErrorCode> {
        match value {
            2 => Some(ErrorCode::Usage),
            3 => Some(ErrorCode::Configuration),
            4 => Some(ErrorCode::Io),
            5 => Some(ErrorCode::Busy),
            6 => Some(ErrorCode::Timeout),
            7 => Some(ErrorCode::Backend),
            8 => Some(ErrorCode::Integrity),
            9 => Some(ErrorCode::Unsupported),
            10 => Some(ErrorCode::Remote),
            _ => None,
        }
    }

    pub fn meaning(self) -> &'static str {
        match self {
            ErrorCode::Usage => "invalid command line",
            ErrorCode::Configuration => "configuration or path",
            ErrorCode::Io => "file or I/O failure",
            ErrorCode::Busy => "another instance already holds this disk or the global lock",
            ErrorCode::Timeout => "operation timed out",
            ErrorCode::Backend => "emulator backend failure",
            ErrorCode::Integrity => "image or backup integrity",
            ErrorCode::Unsupported => "not supported on this platform",
            ErrorCode::Remote => "guest control protocol",
        }
    }
}

impl Error {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn io(context: impl AsRef<str>, error: io::Error) -> Self {
        Self::new(ErrorCode::Io, format!("{}: {}", context.as_ref(), error))
    }

    pub fn context(self, context: impl AsRef<str>) -> Self {
        Self::new(self.code, format!("{}: {}", context.as_ref(), self.message))
    }

    pub fn exit_code(&self) -> i32 {
        match self.code {
            ErrorCode::Usage => 2,
            ErrorCode::Configuration => 3,
            ErrorCode::Io => 4,
            ErrorCode::Busy => 5,
            ErrorCode::Timeout => 6,
            ErrorCode::Backend => 7,
            ErrorCode::Integrity => 8,
            ErrorCode::Unsupported => 9,
            ErrorCode::Remote => 10,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::new(ErrorCode::Io, error.to_string())
    }
}

pub type Result<T> = std::result::Result<T, Error>;
