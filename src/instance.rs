// SPDX-License-Identifier: GPL-3.0-only
use crate::config::{ephemeral_path, sibling_with_suffix};
use crate::error::{Error, ErrorCode, Result};
use crate::json::Json;
use crate::platform;
use std::ffi::OsString;
use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug)]
pub struct Instance {
    pub pid: u32,
    pub control_port: u16,
    /// The work disk this record belongs to, when it is known.
    ///
    /// Older records (and ones written by a version that did not store it) have `None`, and the
    /// caller falls back to deriving the name from the record path.
    pub disk: Option<PathBuf>,
}

pub struct InstanceGuard {
    path: PathBuf,
    ports_path: PathBuf,
}

impl InstanceGuard {
    pub fn create(
        path: &Path,
        ports_path: &Path,
        control_port: u16,
        disk: Option<&Path>,
    ) -> Result<Self> {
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
            // Recorded so `stop` can wait for this exact disk's lock to be released even when the
            // record was placed somewhere custom by --instance-file.
            (
                "disk",
                Json::string(
                    disk.map(|path| path.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                ),
            ),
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
    // Absent or empty on records written before the disk was stored.
    let disk = value
        .get("disk")
        .and_then(Json::as_str)
        .filter(|text| !text.is_empty())
        .map(PathBuf::from);
    Ok(Instance {
        pid,
        control_port,
        disk,
    })
}

/// The work disk a record file belongs to (`<disk>.instance.json` -> `<disk>`).
///
/// Records are always written by this tool from `sibling_with_suffix`, so stripping that suffix
/// is the inverse of how they were made.
pub fn disk_path(record: &Path) -> Option<PathBuf> {
    let name = record.file_name()?.to_string_lossy().into_owned();
    let base = name.strip_suffix(".instance.json")?;
    let mut path = record.parent()?.to_path_buf();
    path.push(base);
    Some(path)
}

pub fn ports_path(path: &Path) -> PathBuf {
    sibling_with_suffix(path, ".ports.json")
}

pub fn start_background(
    run_arguments: Vec<OsString>,
    instance_file: &Path,
    disk: &Path,
    ephemeral: bool,
) -> Result<u32> {
    let executable =
        std::env::current_exe().map_err(|error| Error::io("locate agent-vm executable", error))?;
    // The child's diagnostics are the only way a refused start can be explained: an
    // exit code alone reads like a backend failure even when the answer is "another
    // VM already holds this disk".
    let (start_log, log) = create_start_log(instance_file)?;
    platform::mark_handle_inheritable(&log);
    let executable = platform::absolute_path(&executable);
    let mut command = Command::new(&executable);
    command
        .arg("run")
        .args(run_arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::from(log));
    let spawned = {
        // Held for the whole spawn: without it the child inherits the caller's pipes as well and
        // the caller keeps waiting for a write end that only the VM will ever close.
        let _stdio_guard = platform::suppress_standard_handle_inheritance();
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x08000000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        command.spawn()
    };
    let mut child = spawned.map_err(|error| Error::io("start background VM", error))?;
    let pid = child.id();
    // The child prepares the work disk before the guest can answer: `--ephemeral` clones the whole
    // disk, and the first run of a new disk clones the template. Measured on a real host, cloning
    // 16 GiB took just over two minutes, which on its own used up a 120-second boot budget and
    // made a perfectly healthy VM look like a timeout. A start that has to prepare a disk therefore
    // gets a longer clock; an ordinary start of an existing disk keeps the short one so a broken VM
    // is still reported quickly.
    let budget = if ephemeral || !disk.exists() {
        600
    } else {
        120
    };
    let deadline = Instant::now() + Duration::from_secs(budget);
    loop {
        if let Ok(instance) = read(instance_file) {
            if instance.pid == pid && crate::control::health(instance.control_port).is_ok() {
                let _ = std::fs::remove_file(&start_log);
                return Ok(pid);
            }
        }
        if let Some(status) = child
            .try_wait()
            .map_err(|error| Error::io("inspect background VM", error))?
        {
            let code = status.code().unwrap_or(-1);
            let detail = last_line(&start_log);
            return Err(Error::new(
                ErrorCode::Backend,
                format!(
                    "background VM exited during startup: exit code {} ({}); last message: {}; details: {}",
                    code,
                    explain_exit(code),
                    detail.unwrap_or_else(|| "none".to_owned()),
                    start_log.display()
                ),
            ));
        }
        if Instant::now() >= deadline {
            // Never leave a VM the caller cannot manage: this start was not verified,
            // so terminate the process that was started and drop its records.
            let _ = child.kill();
            let _ = child.wait();
            if ephemeral {
                // The child would have deleted its own copy on a normal exit; a killed process runs
                // no cleanup, and an orphaned 16 GiB clone next to the work disk is worse than a
                // slow start.
                remove_ephemeral(disk, pid);
            }
            let _ = std::fs::remove_file(instance_file);
            let _ = std::fs::remove_file(ports_path(instance_file));
            let _ = std::fs::remove_file(&start_log);
            return Err(Error::new(
                ErrorCode::Timeout,
                format!(
                    "background VM did not report a live control channel in {budget} seconds; it was stopped"
                ),
            ));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Open the log a background start writes its diagnostics into, with a name that cannot collide
/// with a start that is still closing.
///
/// Removing a log that the VM child still holds only marks it for deletion: the name stays
/// reserved until that last handle closes, and creating the same name again answers
/// ERROR_ACCESS_DENIED. That is how a second `start` on a real Windows 7 machine reported
/// "create startup log … 拒绝访问 (os error 5)" instead of the reason it was refused. The plain
/// name is used whenever it is free; a reserved one falls back to a name keyed by this pid.
fn create_start_log(instance_file: &Path) -> Result<(PathBuf, File)> {
    let primary = sibling_with_suffix(instance_file, ".start.log");
    match File::create(&primary) {
        Ok(log) => Ok((primary, log)),
        Err(first_error) => {
            let fallback = sibling_with_suffix(&primary, &format!("-{}", std::process::id()));
            match File::create(&fallback) {
                Ok(log) => Ok((fallback, log)),
                Err(_) => Err(Error::io(
                    format!("create startup log {}", primary.display()),
                    first_error,
                )),
            }
        }
    }
}

/// Delete the disk copy and lock an `--ephemeral` child left behind when it was killed.
fn remove_ephemeral(disk: &Path, pid: u32) {
    let path = ephemeral_path(disk, pid);
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(crate::platform::lock_path(&path));
}

/// What an exit code from the child means, matching `docs/OPERATIONS.md`.
fn explain_exit(code: i32) -> &'static str {
    ErrorCode::from_exit_code(code)
        .map(ErrorCode::meaning)
        .unwrap_or("unexpected exit status")
}

fn last_line(path: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path).ok()?;
    text.lines()
        .rev()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::{disk_path, explain_exit, ports_path, remove_ephemeral};
    use crate::config::ephemeral_path;
    use std::path::{Path, PathBuf};

    #[test]
    fn a_default_record_names_its_disk_a_custom_one_does_not() {
        assert_eq!(
            disk_path(Path::new("work/vm.img.instance.json")),
            Some(PathBuf::from("work/vm.img"))
        );
        // An explicit --instance-file says nothing about the disk; stop must still succeed.
        assert_eq!(disk_path(Path::new("work/custom.json")), None);
        assert_eq!(disk_path(Path::new("custom")), None);
        assert_eq!(
            ports_path(Path::new("work/custom.json")),
            PathBuf::from("work/custom.json.ports.json")
        );
    }

    #[test]
    fn exit_codes_are_named_the_way_the_manual_documents_them() {
        assert!(explain_exit(5).contains("another instance"));
        assert!(explain_exit(3).contains("configuration"));
        assert_eq!(explain_exit(1), "unexpected exit status");
        for code in [2, 3, 4, 5, 6, 7, 8, 9, 10] {
            assert_ne!(explain_exit(code), "unexpected exit status");
        }
    }

    #[test]
    fn a_start_log_name_that_is_still_reserved_falls_back_to_a_per_process_one() {
        // The reserved name stands in for the Windows case: `remove_file` on a log a running VM
        // still holds only marks it for deletion, and creating that name again answers
        // ERROR_ACCESS_DENIED. A directory in the way is the same failure to open.
        let directory =
            std::env::temp_dir().join(format!("agent-vm-startlog-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let instance = directory.join("vm.img.instance.json");
        std::fs::create_dir_all(directory.join("vm.img.instance.json.start.log")).unwrap();
        let (path, _log) = crate::instance::create_start_log(&instance).expect("fallback log");
        assert_ne!(path, directory.join("vm.img.instance.json.start.log"));
        assert!(path
            .file_name()
            .expect("file name")
            .to_string_lossy()
            .contains(&format!("-{}", std::process::id())));
        assert!(path.exists());
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn a_killed_ephemeral_child_leaves_no_copy_or_lock_behind() {
        let directory = std::env::temp_dir().join(format!("agent-vm-eph-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let disk = directory.join("w.img");
        std::fs::write(&disk, b"work disk").unwrap();
        // What the child of `start --ephemeral` creates, spelled the same way the child spells it.
        let copy = ephemeral_path(&disk, 4242);
        std::fs::write(&copy, b"temporary copy").unwrap();
        let lock = crate::platform::lock_path(&copy);
        std::fs::write(&lock, b"").unwrap();

        remove_ephemeral(&disk, 4242);

        assert!(
            !copy.exists(),
            "the 16 GiB clone must not outlive the child"
        );
        assert!(!lock.exists());
        assert!(disk.exists(), "the requested work disk is never touched");
        let _ = std::fs::remove_dir_all(&directory);
    }
}
