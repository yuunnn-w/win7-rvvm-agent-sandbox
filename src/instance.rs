// SPDX-License-Identifier: GPL-3.0-only
use crate::config::sibling_with_suffix;
use crate::error::{Error, ErrorCode, Result};
use crate::json::Json;
use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug)]
pub struct Instance {
    pub pid: u32,
    pub control_port: u16,
}

pub struct InstanceGuard {
    path: PathBuf,
    ports_path: PathBuf,
}

impl InstanceGuard {
    pub fn create(path: &Path, ports_path: &Path, control_port: u16) -> Result<Self> {
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            std::fs::create_dir_all(parent)
                .map_err(|error| Error::io("create instance directory", error))?;
        }
        // The caller already owns the work-disk lock, so an old metadata file is stale.
        let started = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let document = Json::object([
            ("pid", Json::Number(std::process::id() as u64)),
            ("control_port", Json::Number(control_port as u64)),
            ("started_unix", Json::Number(started)),
            ("version", Json::string(crate::VERSION)),
        ]);
        let mut file = std::fs::File::create(path)
            .map_err(|error| Error::io(format!("write instance {}", path.display()), error))?;
        file.write_all((document.render() + "\n").as_bytes())
            .and_then(|_| file.sync_all())
            .map_err(|error| Error::io("sync instance record", error))?;
        Ok(Self {
            path: path.to_path_buf(),
            ports_path: ports_path.to_path_buf(),
        })
    }
}

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
        let _ = std::fs::remove_file(&self.ports_path);
    }
}

pub fn read(path: &Path) -> Result<Instance> {
    let instance = read_record(path)?;
    if crate::control::health(instance.control_port).is_err() {
        return Err(Error::new(
            ErrorCode::Backend,
            format!(
                "instance {} is stale or still booting; no live private control channel",
                path.display()
            ),
        ));
    }
    Ok(instance)
}

pub fn live(path: &Path) -> Option<Instance> {
    let instance = read_record(path).ok()?;
    crate::control::health(instance.control_port).ok()?;
    Some(instance)
}

pub fn clear_stale(path: &Path) -> Result<()> {
    if path.exists() && live(path).is_none() {
        std::fs::remove_file(path)
            .map_err(|error| Error::io("remove stale instance record", error))?;
        let _ = std::fs::remove_file(ports_path(path));
    }
    Ok(())
}

pub fn read_record(path: &Path) -> Result<Instance> {
    let text = std::fs::read_to_string(path).map_err(|error| {
        Error::io(
            format!(
                "read instance {}; start the VM with run or start first",
                path.display()
            ),
            error,
        )
    })?;
    let value = Json::parse(&text)?;
    let pid = value
        .get("pid")
        .and_then(Json::as_u64)
        .and_then(|value| u32::try_from(value).ok())
        .ok_or_else(|| Error::new(ErrorCode::Integrity, "invalid instance PID"))?;
    let control_port = value
        .get("control_port")
        .and_then(Json::as_u64)
        .and_then(|value| u16::try_from(value).ok())
        .filter(|value| *value != 0)
        .ok_or_else(|| Error::new(ErrorCode::Integrity, "invalid instance control port"))?;
    Ok(Instance { pid, control_port })
}

pub fn ports_path(path: &Path) -> PathBuf {
    sibling_with_suffix(path, ".ports.json")
}

pub fn start_background(run_arguments: Vec<OsString>, instance_file: &Path) -> Result<u32> {
    let executable =
        std::env::current_exe().map_err(|error| Error::io("locate agent-vm executable", error))?;
    let mut command = Command::new(executable);
    command
        .arg("run")
        .args(run_arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command
        .spawn()
        .map_err(|error| Error::io("start background VM", error))?;
    let pid = child.id();
    let deadline = Instant::now() + Duration::from_secs(120);
    loop {
        if let Ok(instance) = read(instance_file) {
            if instance.pid == pid && crate::control::health(instance.control_port).is_ok() {
                return Ok(pid);
            }
        }
        if let Some(status) = child
            .try_wait()
            .map_err(|error| Error::io("inspect background VM", error))?
        {
            return Err(Error::new(
                ErrorCode::Backend,
                format!("background VM exited during startup with {}", status),
            ));
        }
        if Instant::now() >= deadline {
            // Never leave a VM the caller cannot manage: this start was not verified,
            // so terminate the process that was started and drop its records.
            let _ = child.kill();
            let _ = child.wait();
            let _ = std::fs::remove_file(instance_file);
            let _ = std::fs::remove_file(ports_path(instance_file));
            return Err(Error::new(
                ErrorCode::Timeout,
                "background VM did not report a live control channel in time; it was stopped",
            ));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}
