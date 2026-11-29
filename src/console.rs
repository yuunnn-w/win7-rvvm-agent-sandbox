// SPDX-License-Identifier: GPL-3.0-only
use crate::control;
use crate::error::{Error, ErrorCode, Result};
use crate::instance::{self, Instance};
use crate::settings::Settings;
use std::path::Path;
use std::process::{Command, ExitStatus};
use std::time::{Duration, Instant};

#[cfg(windows)]
pub fn ensure_console() {
    unsafe extern "system" {
        fn AllocConsole() -> i32;
        fn GetConsoleWindow() -> *mut core::ffi::c_void;
    }
    // SAFETY: these Win7 console APIs have no pointer inputs or borrowed memory.
    if unsafe { GetConsoleWindow() }.is_null() {
        let _ = unsafe { AllocConsole() };
    }
}

#[cfg(not(windows))]
pub fn ensure_console() {}

pub fn run(settings: &Settings) -> Result<i32> {
    let mut waiting = false;
    loop {
        let current = instance::read(&settings.default_instance_file())?;
        if !ssh_ready() {
            if !waiting {
                println!(
                    "agent-vm: guest {} is booting or restarting; waiting for native SSH on 127.0.0.1:22",
                    current.pid
                );
                waiting = true;
            }
            std::thread::sleep(Duration::from_secs(1));
            continue;
        }
        waiting = false;
        println!(
            "agent-vm: attaching native SSH console to guest {}; closing it leaves the VM running",
            current.pid
        );
        let status = ssh_console(settings, &current)?;
        if !status.success() {
            // The VM can still be booting or a previous SSH connection can be closing.
            // Keep the window open and retry without stopping the independent VM service.
            if current.pid == std::process::id()
                || instance::read(&settings.default_instance_file()).is_ok()
            {
                std::thread::sleep(Duration::from_secs(1));
                continue;
            }
            return Ok(status.code().unwrap_or(1).clamp(0, 255));
        }
        // A normal shell exit is a deliberate detach and closes only this console.
        // For a native guest reboot, keep the window and wait for SSH to return.
        if current.pid == std::process::id() {
            let mut still_booting = false;
            for _ in 0..20 {
                if instance::read_record(&settings.default_instance_file()).is_err() {
                    return Ok(0);
                }
                if instance::read(&settings.default_instance_file()).is_ok() {
                    still_booting = true;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            if !still_booting {
                return Ok(0);
            }
        }
        let deadline = Instant::now() + Duration::from_secs(180);
        loop {
            let latest = instance::read(&settings.default_instance_file());
            match latest {
                Err(_) => {
                    // stop removes the instance record after normal poweroff.
                    return Ok(0);
                }
                Ok(instance) if instance.pid != current.pid => {
                    return Err(Error::new(
                        ErrorCode::Busy,
                        "console attached instance changed; refusing to switch VMs implicitly",
                    ));
                }
                Ok(instance) => {
                    if control::health(instance.control_port).is_ok() {
                        break;
                    }
                }
            }
            if Instant::now() >= deadline {
                return Err(Error::new(
                    ErrorCode::Timeout,
                    "guest console disconnected and SSH did not return; VM remains independently managed",
                ));
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    }
}

fn ssh_ready() -> bool {
    std::net::TcpStream::connect_timeout(
        &std::net::SocketAddr::from(([127, 0, 0, 1], 22)),
        Duration::from_millis(500),
    )
    .is_ok()
}

fn ssh_console(settings: &Settings, _current: &Instance) -> Result<ExitStatus> {
    let mut command = Command::new("ssh");
    command
        .arg("-o")
        .arg("ConnectTimeout=10")
        .arg("-o")
        .arg("ServerAliveInterval=15")
        .arg("-o")
        .arg("ServerAliveCountMax=3")
        .arg("-p")
        .arg("22")
        .arg(format!("{}@127.0.0.1", settings.ssh_user));
    if let Some(key) = &settings.ssh_key {
        if !key.is_file() {
            return Err(Error::new(
                ErrorCode::Configuration,
                format!(
                    "configured SSH private key {} does not exist",
                    key.display()
                ),
            ));
        }
        command.arg("-i").arg(key);
    }
    command.status().map_err(|error| {
        Error::new(
            ErrorCode::Unsupported,
            format!(
                "cannot start native ssh client: {}. Install an OpenSSH client or configure Xshell with root@127.0.0.1:22",
                error
            ),
        )
    })
}

pub fn mirror_serial(path: &Path, stop: &std::sync::atomic::AtomicBool) {
    use std::io::{Read, Write};
    let mut offset = 0u64;
    while !stop.load(std::sync::atomic::Ordering::Acquire) {
        if let Ok(mut file) = std::fs::OpenOptions::new().read(true).open(path) {
            let length = file.metadata().map(|value| value.len()).unwrap_or(0);
            if length < offset {
                offset = 0;
            }
            if length > offset {
                use std::io::Seek;
                let _ = file.seek(std::io::SeekFrom::Start(offset));
                let mut buffer = [0u8; 16384];
                match file.read(&mut buffer) {
                    Ok(count) if count > 0 => {
                        offset += count as u64;
                        let _ = std::io::stdout().write_all(&buffer[..count]);
                        let _ = std::io::stdout().flush();
                    }
                    _ => {}
                }
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}
