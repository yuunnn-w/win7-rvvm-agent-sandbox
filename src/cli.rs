// SPDX-License-Identifier: GPL-3.0-only
use crate::config::{ConsoleMode, NetworkMode, RunConfig};
use crate::control;
use crate::disk;
use crate::engine;
use crate::error::{Error, ErrorCode, Result};
use crate::instance;
use crate::json::Json;
use crate::platform;
use crate::settings::{self, Settings};
use std::ffi::OsString;
use std::path::PathBuf;

const HELP: &str = r#"agent-vm — a simple transparent riscv64 Linux VM

FIRST USE:
  agent-vm              no arguments: writes agent-vm.ini next to the executable and
                        exits without starting a VM. Run it again after filling in
                        [paths] image (new disk) or disk (existing disk); a double
                        click then starts the VM and attaches a root SSH console.
  agent-vm start        start in the background, wait until the private control
                        channel answers, print pid/disk/instance, return. The VM runs
                        as its own process; this command does not stay attached to it.
  agent-vm stop         graceful shutdown of that VM.
  ssh -i KEY root@127.0.0.1   native root shell and SFTP: no directory or command
                        restrictions, no agent protocol in between.

NO-ARGUMENT USE:
  agent-vm reads agent-vm.ini beside the executable. On first launch it writes
  the file (2 CPUs, 2048 MiB, 24 GiB) and exits without starting a VM.
  Fill [paths] image to create a VM, or disk to boot an existing disk.
  Existing disk wins when both are set. A missing disk is created from image.

COMMANDS:
  agent-vm run [--config FILE] [--image FILE] [--disk FILE]
               [--memory-mib N] [--cpus N] [--disk-size-gib N]
               [--console-log-limit-mib N] [--jit-cache-mib N] [--disk-writeback]
               [--ephemeral] [--instance-file FILE]
  agent-vm start [run options]       Start in the background
  agent-vm stop [--config FILE] [--instance FILE]    Graceful shutdown
  agent-vm ports [--config FILE] [--instance FILE]   Show TCP/UDP publications
  agent-vm health [--config FILE] [--instance FILE]  Check the control channel
  agent-vm create --image FILE --disk FILE [--disk-size-gib N]
  agent-vm inspect --disk FILE [--hash]     needs the disk free: stop the VM first
  agent-vm backup --disk FILE [--backups DIR]
  agent-vm restore --disk FILE --backup FILE
  agent-vm reset --image FILE --disk FILE --yes   old disk kept as *.pre-reset-*
  agent-vm verify --backup FILE --sha256 HEX
  agent-vm version | --version | -V
  agent-vm help | --help | -h
  agent-vm crash-probe     raises a deliberate access violation so a caller can check
                           that a hard crash is reported (exit 7) and not silent

EXIT CODES:
  0 ok, 2 invalid command line, 3 configuration or path, 4 file or I/O,
  5 another instance holds this disk or the global lock, 6 timeout,
  7 emulator backend failure (also an unhandled Windows exception),
  8 image or backup integrity, 9 unsupported here, 10 guest control protocol.
  A status outside this table is not a CLI decision; docs/OPERATIONS.md explains it.

PRECEDENCE:
  Explicit command-line hardware > agent-vm.ini > built-in 2 CPU / 2 GiB / 24 GiB.
  Hardware is not hidden inside disk files. Config paths are relative to the
  config file; command-line paths are relative to the current directory.
  Config disk_size_gib only sizes new disks. Explicit --disk-size-gib expands
  a raw disk, never shrinks it. Any configured size below raw/filesystem size or
  guest used bytes * 120% is rejected before boot. inspect reports these values.
  Native Linux sgdisk/growpart/resize2fs consume approved growth at boot.

DAILY USE:
  ssh root@127.0.0.1
  sftp root@127.0.0.1
  Xshell/Xftp use native OpenSSH/SFTP. No agent keys, task agent, archive
  protocol or directory restrictions. Root has normal Linux root access.

NETWORKING:
  Default user-mode NAT needs no host TAP, bridge or router lease. Guest TCP
  listeners and unconnected UDP binds are mirrored at the same host IPv4/port.
  Host address conflicts stop only the owning guest service; the VM stays up.
"#;

pub fn main_entry() -> i32 {
    platform::install_crash_reporter();
    platform::repair_standard_handles();
    let mut args: Vec<OsString> = std::env::args_os().skip(1).collect();
    if args.is_empty() {
        return match run_from_default_config() {
            Ok(code) => code,
            Err(error) => report_error(error),
        };
    }
    let command = args
        .remove(0)
        .into_string()
        .unwrap_or_else(|_| String::new());
    let mut cursor = Cursor::new(args);
    match dispatch(&command, &mut cursor) {
        Ok(code) => code,
        Err(error) => report_error(error),
    }
}

fn report_error(error: Error) -> i32 {
    eprintln!("agent-vm[{:?}]: {}", error.code, error.message);
    error.exit_code()
}

fn run_from_default_config() -> Result<i32> {
    crate::console::ensure_console();
    let path = settings::default_path()?;
    if !path.exists() {
        Settings::load(&path, true)?;
        eprintln!(
            "agent-vm: created {}; fill [paths] image or disk before starting",
            path.display()
        );
        return Ok(0);
    }
    let settings = Settings::load(&path, false)?;
    let instance_path = settings.default_instance_file();
    if instance::live(&instance_path).is_some() {
        return crate::console::run(&settings);
    }
    instance::clear_stale(&instance_path)?;
    let mut cursor = Cursor::new(Vec::new());
    cursor.config_file = Some(path);
    let mut config = run_options(&mut cursor)?;
    config.console_settings = Some(settings);
    config.attach_console = true;
    let report = engine::run(&config)?;
    finish_vm_process(&report)
}

fn dispatch(command: &str, cursor: &mut Cursor) -> Result<i32> {
    match command {
        "help" | "--help" | "-h" => {
            print!("{}", HELP);
            Ok(0)
        }
        "version" | "--version" | "-V" => {
            println!(
                "agent-vm {}\nrvvm={}\nfeatures={}",
                crate::VERSION,
                crate::RVVM_COMMIT,
                features()
            );
            Ok(0)
        }
        "run" => run_command(cursor),
        "start" => start_command(cursor),
        "stop" | "poweroff" => stop_command(cursor),
        "ports" => ports_command(cursor),
        "health" => health_command(cursor),
        "create" => create_command(cursor),
        "inspect" => inspect_command(cursor),
        "backup" => backup_command(cursor),
        "restore" => restore_command(cursor),
        "reset" => reset_command(cursor),
        "verify" => verify_command(cursor),
        "crash-probe" => crash_probe(),
        _ => Err(Error::new(
            ErrorCode::Usage,
            format!("unknown command '{}'; use --help", command),
        )),
    }
}

/// Raises a deliberate access violation inside this process.
///
/// The point is the report, not the crash. The Windows 7 acceptance found CLI calls made from a
/// Python parent ending in `0xC0000005` with no output at all; with the exception filter installed
/// the same crash names the exception, the bad address and the offset of the faulting instruction
/// in this image, and exits 7. On Unix there is no filter to install, so this ends with SIGSEGV.
/// It exists so a defect seen only on one machine can be checked on that machine with one command.
fn crash_probe() -> Result<i32> {
    let address = std::hint::black_box(0x10usize) as *const u8;
    // SAFETY: the address is wrong on purpose. Nothing is stored, and the process is expected to
    // end through the crash report rather than return here.
    let value = std::hint::black_box(unsafe { std::ptr::read_volatile(address) });
    let _ = value;
    Ok(0)
}

fn features() -> String {
    if cfg!(feature = "rvvm") {
        "rvvm,native-ssh-sftp,transparent-tcp-udp".into()
    } else {
        "core-only".into()
    }
}

fn run_options(cursor: &mut Cursor) -> Result<RunConfig> {
    cursor.take_config()?;
    let config_path = cursor
        .config_file
        .clone()
        .unwrap_or(settings::default_path()?);
    // Everything below resolves relative paths against this file's directory, so it has to be a
    // plain absolute path, not the `\\?\` form canonicalize() would hand back.
    let config_path = platform::absolute_path(&config_path);
    let settings = Settings::load(&config_path, true)?;
    let mut config = RunConfig {
        hardware: settings.hardware,
        settings_file: Some(config_path.clone()),
        ..RunConfig::default()
    };
    if let Some(disk) = settings.disk.clone() {
        config.set_disk(disk);
    }
    if let Some(image) = settings.image.clone() {
        config.image = image;
    }
    let mut image_cli = None;
    let mut disk_cli = None;
    let mut instance_cli = None;
    while let Some(flag) = cursor.flag()? {
        match flag.as_str() {
            "--config" => {
                return Err(Error::new(
                    ErrorCode::Configuration,
                    "--config must precede other run options",
                ));
            }
            "--image" | "--template" => image_cli = Some(cursor.path(&flag)?),
            "--disk" => disk_cli = Some(cursor.path(&flag)?),
            "--memory-mib" => config.hardware.memory_mib = number(cursor.text(&flag)?, &flag)?,
            "--cpus" => config.hardware.cpus = number(cursor.text(&flag)?, &flag)?,
            "--disk-size-gib" => {
                let size = number(cursor.text(&flag)?, &flag)?;
                config.expand_disk = Some(size);
                config.hardware.disk_size_gib = size;
            }
            "--network" => config.network = cursor.text(&flag)?.parse()?,
            "--console" => config.console = cursor.text(&flag)?.parse()?,
            "--console-log" => {
                config.console_log = cursor.path(&flag)?;
                config.console_log_explicit = true;
            }
            "--console-log-limit-mib" => {
                config.console_log_limit = number::<u64>(cursor.text(&flag)?, &flag)?
                    .checked_mul(1024 * 1024)
                    .ok_or_else(|| {
                        Error::new(ErrorCode::Configuration, "console log limit overflow")
                    })?
            }
            "--jit-cache-mib" => {
                config.hardware.jit_cache_mib = number(cursor.text(&flag)?, &flag)?
            }
            "--disk-writeback" => config.hardware.disk_writeback = true,
            "--ephemeral" => config.ephemeral = true,
            // Held aside: --disk is applied after the loop and would otherwise overwrite
            // the instance path that was asked for explicitly.
            "--instance-file" => instance_cli = Some(cursor.path(&flag)?),
            _ => return Err(unknown(flag)),
        }
    }
    if let Some(image) = image_cli {
        config.image = image;
        config.image_explicit = true;
    }
    if let Some(disk) = disk_cli {
        config.set_disk(disk);
        config.disk_explicit = true;
    }
    if let Some(instance) = instance_cli {
        config.instance_file = instance;
        config.ports_file = instance::ports_path(&config.instance_file);
        config.instance_explicit = true;
    }
    resolve_run_config(config, settings)
}

fn resolve_run_config(mut config: RunConfig, settings: Settings) -> Result<RunConfig> {
    let has_image_setting = settings.image_explicit || config.image_explicit;
    let has_disk_setting = settings.disk.is_some() || config.disk_explicit;
    if !has_image_setting && !has_disk_setting {
        return Err(Error::new(
            ErrorCode::Configuration,
            "no VM launch source: fill image or disk in agent-vm.ini, or pass --image/--disk",
        ));
    }
    if !has_disk_setting && has_image_setting {
        let derived = settings::derived_disk(&settings.base, &config.image);
        let explicit_instance = config.instance_explicit;
        let instance_file = config.instance_file.clone();
        config.set_disk(derived);
        if explicit_instance {
            config.ports_file = instance::ports_path(&instance_file);
            config.instance_file = instance_file;
        }
    }
    if !config.disk.exists() {
        if !config.image.is_file() {
            return Err(Error::new(
                ErrorCode::Configuration,
                format!(
                    "disk {} does not exist and Linux image {} is absent; configure a valid image first",
                    config.disk.display(),
                    config.image.display()
                ),
            ));
        }
    } else {
        config.disk = platform::absolute_path(&config.disk);
    }
    if config.image == config.disk {
        return Err(Error::new(
            ErrorCode::Configuration,
            "Linux image and work disk must be different paths",
        ));
    }
    config.validate()?;
    Ok(config)
}

fn run_command(cursor: &mut Cursor) -> Result<i32> {
    let config = run_options(cursor)?;
    let report = engine::run(&config)?;
    eprintln!(
        "agent-vm: stopped; disk={} created={} ephemeral={}",
        report.disk.display(),
        report.created,
        report.ephemeral
    );
    finish_vm_process(&report)
}

/// Ends the process after a VM this process owned has stopped.
///
/// By the time `engine::run` returns the machine is freed and the instance record, the
/// disk lock and the global lock are released, so there is no work left to do. On Windows
/// the process was measured staying alive inside the exit path afterwards — one thread at a
/// full core per stopped VM, and neither `taskkill /F` nor `Stop-Process -Force` could end
/// it — which the next `start` then sees as a busy lock. Exiting through the OS directly is
/// the only reliable way not to leave that behind.
fn finish_vm_process(report: &engine::RunReport) -> ! {
    use std::io::Write;
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    platform::terminate_self(if report.interrupted { 130 } else { 0 })
}

fn start_command(cursor: &mut Cursor) -> Result<i32> {
    let mut config = run_options(cursor)?;
    if config.network == NetworkMode::Off {
        return Err(Error::new(
            ErrorCode::Configuration,
            "background start needs --network on for the private control channel",
        ));
    }
    // A second start of a disk that is already booted used to reach the point where it tried to
    // create the running VM's start log, and the caller saw "create startup log … 拒绝访问
    // (os error 5)" — the name is still reserved while that process holds the handle. Refuse it
    // here and say what is running instead.
    if let Some(record) = instance::read_record(&config.instance_file).ok() {
        if !platform::process_exited(record.pid) {
            return Err(Error::new(
                ErrorCode::Busy,
                format!(
                    "a VM is already running for {} (pid {}); `agent-vm stop` shuts it down, and running the executable with no arguments attaches a root console to it",
                    config.disk.display(),
                    record.pid
                ),
            ));
        }
    }
    if !config.ephemeral && !config.disk.exists() {
        disk::clone_image_sized(
            &config.image,
            &config.disk,
            Some(config.hardware.disk_size_gib),
        )?;
        if let Some(settings_file) = &config.settings_file {
            Settings::load(settings_file, false)?.persist_disk(&config.disk)?;
        }
    }
    config.console = ConsoleMode::File;
    let arguments = run_arguments(&config);
    let pid = instance::start_background(
        arguments,
        &config.instance_file,
        &config.disk,
        config.ephemeral,
    )?;
    println!(
        "started=true\npid={}\ndisk={}\ninstance={}",
        pid,
        config.disk.display(),
        config.instance_file.display()
    );
    Ok(0)
}

fn run_arguments(config: &RunConfig) -> Vec<OsString> {
    let mut arguments = Vec::new();
    let mut option = |name: &str, value: OsString| {
        arguments.push(OsString::from(name));
        arguments.push(value);
    };
    if let Some(path) = &config.settings_file {
        option("--config", path.as_os_str().to_owned());
    }
    option("--image", config.image.as_os_str().to_owned());
    option("--disk", config.disk.as_os_str().to_owned());
    option(
        "--memory-mib",
        config.hardware.memory_mib.to_string().into(),
    );
    option("--cpus", config.hardware.cpus.to_string().into());
    option("--network", config.network.to_string().into());
    option("--console", config.console.to_string().into());
    option("--console-log", config.console_log.as_os_str().to_owned());
    option(
        "--console-log-limit-mib",
        (config.console_log_limit / (1024 * 1024))
            .to_string()
            .into(),
    );
    option(
        "--jit-cache-mib",
        config.hardware.jit_cache_mib.to_string().into(),
    );
    if let Some(size) = config.expand_disk {
        option("--disk-size-gib", size.to_string().into());
    }
    option(
        "--instance-file",
        config.instance_file.as_os_str().to_owned(),
    );
    if config.ephemeral {
        arguments.push("--ephemeral".into());
    }
    if config.hardware.disk_writeback {
        // Flags are pushed after the last `option(...)` call: `option` holds the mutable borrow
        // of `arguments`, so touching the vector in the middle of the list is a borrow error.
        arguments.push("--disk-writeback".into());
    }
    arguments
}

fn instance_option(cursor: &mut Cursor) -> Result<PathBuf> {
    cursor.take_config()?;
    let config_path = cursor
        .config_file
        .clone()
        .unwrap_or(settings::default_path()?);
    let config_path = platform::absolute_path(&config_path);
    let settings = Settings::load(&config_path, false)?;
    let mut path = settings
        .disk
        .map(|disk| crate::config::sibling_with_suffix(&disk, ".instance.json"))
        .unwrap_or_else(|| RunConfig::default().instance_file);
    while let Some(flag) = cursor.flag()? {
        match flag.as_str() {
            "--instance" | "--instance-file" => path = cursor.path(&flag)?,
            _ => return Err(unknown(flag)),
        }
    }
    Ok(path)
}

fn stop_command(cursor: &mut Cursor) -> Result<i32> {
    let path = instance_option(cursor)?;
    let target = instance::read(&path)?;
    control::poweroff(target.control_port)?;
    // Measured on a 12-core host: stopping the preloaded guest takes ~3 minutes of wall
    // time before the kernel reports Power down, and a real Win7 box is slower still.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(600);
    while path.exists() {
        if std::time::Instant::now() >= deadline {
            return Err(Error::new(
                ErrorCode::Timeout,
                "guest shutdown was requested but the VM is still stopping; check `health`, or kill the process to force it",
            ));
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    // The instance record and the disk lock go before the process finishes closing every handle,
    // so a caller that starts the same disk right away can still find its serial log busy. The
    // condition that covers all of them is the process being gone.
    println!("stopped=true\npid={}", target.pid);
    if !wait_for_process_exit(target.pid, std::time::Duration::from_secs(30)) {
        eprintln!(
            "agent-vm: the stopped VM process has not been reclaimed by the OS yet; its files may \
             still be busy for a moment"
        );
    }
    Ok(0)
}

/// Whether the stopped VM's process id is gone within `budget`.
///
/// The instance record is deleted and the disk lock released *before* the process finishes
/// closing every handle, so waiting on the lock is not enough: the serial log of that disk was
/// still busy when the next `start` tried to truncate it. A terminated process has released all
/// of them, so that is the condition to wait for.
fn wait_for_process_exit(pid: u32, budget: std::time::Duration) -> bool {
    let until = std::time::Instant::now() + budget;
    loop {
        if platform::process_exited(pid) {
            return true;
        }
        if std::time::Instant::now() >= until {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
}

fn ports_command(cursor: &mut Cursor) -> Result<i32> {
    let path = instance_option(cursor)?;
    instance::read(&path)?;
    let status = crate::publisher::read_status(&instance::ports_path(&path))?;
    let services = status
        .get("services")
        .and_then(Json::as_array)
        .unwrap_or_default();
    for service in services {
        println!(
            "{}\t{}\t{}\t{}\t{}",
            service
                .get("protocol")
                .and_then(Json::as_str)
                .unwrap_or("?"),
            service.get("guest").and_then(Json::as_str).unwrap_or("?"),
            service.get("host").and_then(Json::as_str).unwrap_or("?"),
            service.get("state").and_then(Json::as_str).unwrap_or("?"),
            service.get("error").and_then(Json::as_str).unwrap_or("")
        );
    }
    Ok(0)
}

fn health_command(cursor: &mut Cursor) -> Result<i32> {
    let path = instance_option(cursor)?;
    let target = instance::read(&path)?;
    println!("{}", control::health(target.control_port)?);
    Ok(0)
}

fn create_command(cursor: &mut Cursor) -> Result<i32> {
    let mut image = None;
    let mut disk_path = None;
    let mut size = None;
    while let Some(flag) = cursor.flag()? {
        match flag.as_str() {
            "--image" | "--template" => image = Some(cursor.path(&flag)?),
            "--disk" => disk_path = Some(cursor.path(&flag)?),
            "--disk-size-gib" => size = Some(number(cursor.text(&flag)?, &flag)?),
            _ => return Err(unknown(flag)),
        }
    }
    let image = required(image, "--image")?;
    let disk_path = required(disk_path, "--disk")?;
    disk::clone_image_sized(&image, &disk_path, size)?;
    println!("created={}", disk_path.display());
    Ok(0)
}

fn inspect_command(cursor: &mut Cursor) -> Result<i32> {
    let mut disk_path = None;
    let mut with_hash = false;
    while let Some(flag) = cursor.flag()? {
        match flag.as_str() {
            "--disk" => disk_path = Some(cursor.path(&flag)?),
            "--hash" => with_hash = true,
            _ => return Err(unknown(flag)),
        }
    }
    let disk_path = required(disk_path, "--disk")?;
    let info = disk::inspect_disk(&disk_path, with_hash)?;
    let capacity = crate::capacity::inspect_capacity(&disk_path)?;
    println!(
        "path={}\nlogical_bytes={}\nallocated_bytes={}\nsha256={}\nguest_fs_total_bytes={}\nguest_fs_used_bytes={}\nguest_minimum_120_percent_bytes={}",
        info.path.display(),
        info.logical_bytes,
        info.allocated_bytes,
        info.sha256,
        capacity.filesystem_total_bytes,
        capacity.filesystem_used_bytes,
        capacity.minimum_with_headroom_bytes
    );
    Ok(0)
}

fn backup_command(cursor: &mut Cursor) -> Result<i32> {
    let mut disk_path = None;
    let mut backups = PathBuf::from("backups");
    while let Some(flag) = cursor.flag()? {
        match flag.as_str() {
            "--disk" => disk_path = Some(cursor.path(&flag)?),
            "--backups" => backups = cursor.path(&flag)?,
            _ => return Err(unknown(flag)),
        }
    }
    let result = disk::backup(&required(disk_path, "--disk")?, &backups)?;
    println!(
        "image={}\nmanifest={}\nlogical_bytes={}\nsha256={}",
        result.image.display(),
        result.manifest.display(),
        result.logical_bytes,
        result.sha256
    );
    Ok(0)
}

fn restore_command(cursor: &mut Cursor) -> Result<i32> {
    let mut disk_path = None;
    let mut backup = None;
    while let Some(flag) = cursor.flag()? {
        match flag.as_str() {
            "--disk" => disk_path = Some(cursor.path(&flag)?),
            "--backup" => backup = Some(cursor.path(&flag)?),
            _ => return Err(unknown(flag)),
        }
    }
    let preserved = disk::restore(
        &required(disk_path, "--disk")?,
        &required(backup, "--backup")?,
    )?;
    println!("previous_disk={}", preserved.display());
    Ok(0)
}

fn reset_command(cursor: &mut Cursor) -> Result<i32> {
    let mut template = None;
    let mut disk_path = None;
    let mut confirmed = false;
    while let Some(flag) = cursor.flag()? {
        match flag.as_str() {
            "--image" | "--template" => template = Some(cursor.path(&flag)?),
            "--disk" => disk_path = Some(cursor.path(&flag)?),
            "--yes" => confirmed = true,
            _ => return Err(unknown(flag)),
        }
    }
    let preserved = disk::reset(
        &required(template, "--image")?,
        &required(disk_path, "--disk")?,
        confirmed,
    )?;
    println!("previous_disk={}", preserved.display());
    Ok(0)
}

fn verify_command(cursor: &mut Cursor) -> Result<i32> {
    let mut backup = None;
    let mut expected = None;
    while let Some(flag) = cursor.flag()? {
        match flag.as_str() {
            "--backup" => backup = Some(cursor.path(&flag)?),
            "--sha256" => expected = Some(cursor.text(&flag)?),
            _ => return Err(unknown(flag)),
        }
    }
    let bytes = disk::verify_backup(
        &required(backup, "--backup")?,
        &required(expected, "--sha256")?,
    )?;
    println!("verified=true\nlogical_bytes={}", bytes);
    Ok(0)
}

struct Cursor {
    values: Vec<OsString>,
    position: usize,
    config_file: Option<PathBuf>,
}

impl Cursor {
    fn new(values: Vec<OsString>) -> Self {
        Self {
            values,
            position: 0,
            config_file: None,
        }
    }

    fn next(&mut self) -> Option<OsString> {
        let value = self.values.get(self.position).cloned();
        if value.is_some() {
            self.position += 1;
        }
        value
    }

    fn take_config(&mut self) -> Result<()> {
        if self.position == 0 && self.values.first().is_some_and(|value| value == "--config") {
            self.position += 1;
            self.config_file = Some(self.path("--config")?);
        }
        Ok(())
    }

    fn flag(&mut self) -> Result<Option<String>> {
        self.next()
            .map(|value| {
                value
                    .into_string()
                    .map_err(|_| Error::new(ErrorCode::Usage, "option names must be valid Unicode"))
            })
            .transpose()
    }

    fn path(&mut self, flag: &str) -> Result<PathBuf> {
        self.next()
            .map(PathBuf::from)
            .ok_or_else(|| Error::new(ErrorCode::Usage, format!("{} requires a path", flag)))
    }

    fn text(&mut self, flag: &str) -> Result<String> {
        self.next()
            .ok_or_else(|| Error::new(ErrorCode::Usage, format!("{} requires a value", flag)))?
            .into_string()
            .map_err(|_| {
                Error::new(
                    ErrorCode::Usage,
                    format!("{} value must be valid Unicode", flag),
                )
            })
    }
}

fn number<T: std::str::FromStr>(value: String, flag: &str) -> Result<T> {
    value.parse().map_err(|_| {
        Error::new(
            ErrorCode::Configuration,
            format!("invalid numeric value for {}", flag),
        )
    })
}

fn required<T>(value: Option<T>, flag: &str) -> Result<T> {
    value.ok_or_else(|| Error::new(ErrorCode::Usage, format!("{} is required", flag)))
}

fn unknown(flag: String) -> Error {
    Error::new(
        ErrorCode::Usage,
        format!("unknown option '{}'; use --help", flag),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_live_process_is_not_reported_as_exited() {
        // Our own pid is the simplest guaranteed-live process; an id that large cannot be in use,
        // so it must read as gone rather than hanging for the whole budget.
        assert!(
            !wait_for_process_exit(std::process::id(), std::time::Duration::from_millis(300)),
            "the current process is running"
        );
        assert!(
            wait_for_process_exit(u32::MAX, std::time::Duration::from_millis(100)),
            "an id that was never used is gone"
        );
    }

    fn config_text(image: &str, disk: &str) -> String {
        format!(
            "[vm]\ncpus=2\nmemory_mib=2048\ndisk_size_gib=8\n[paths]\nimage={}\ndisk={}\n",
            image, disk
        )
    }

    fn base_config(settings: &Settings) -> RunConfig {
        let mut config = RunConfig {
            hardware: settings.hardware,
            settings_file: Some(settings.path.clone()),
            ..RunConfig::default()
        };
        if let Some(image) = settings.image.clone() {
            config.image = image;
        }
        if let Some(disk) = settings.disk.clone() {
            config.set_disk(disk);
        }
        config
    }

    #[test]
    fn launch_decision_prefers_disk_and_derives_missing_path() {
        let directory =
            std::env::temp_dir().join(format!("agent-vm-launch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let config_path = directory.join("agent-vm.ini");
        std::fs::write(&config_path, config_text("linux.img", "")).unwrap();
        let image = directory.join("linux.img");
        std::fs::write(&image, b"template").unwrap();
        let settings = Settings::load(&config_path, false).unwrap();
        let config = resolve_run_config(base_config(&settings), settings).unwrap();
        assert_eq!(config.disk, directory.join("disk/linux.work.img"));
        std::fs::create_dir_all(config.disk.parent().unwrap()).unwrap();
        std::fs::write(&config.disk, b"disk").unwrap();
        std::fs::write(
            &config_path,
            config_text("missing.img", "disk/linux.work.img"),
        )
        .unwrap();
        let settings = Settings::load(&config_path, false).unwrap();
        let config = resolve_run_config(base_config(&settings), settings).unwrap();
        assert!(config.disk.ends_with("disk/linux.work.img"));
        assert!(!config.image.exists());
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn empty_or_missing_disk_without_image_is_refused() {
        let directory =
            std::env::temp_dir().join(format!("agent-vm-refuse-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("agent-vm.ini");
        std::fs::write(&path, "# empty\n").unwrap();
        let settings = Settings::load(&path, false).unwrap();
        assert!(resolve_run_config(base_config(&settings), settings).is_err());
        std::fs::write(&path, config_text("missing.img", "new.img")).unwrap();
        let settings = Settings::load(&path, false).unwrap();
        assert!(resolve_run_config(base_config(&settings), settings).is_err());
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn command_line_hardware_overrides_config() {
        let directory =
            std::env::temp_dir().join(format!("agent-vm-override-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("agent-vm.ini");
        std::fs::write(
            &path,
            "[vm]\ncpus=8\nmemory_mib=8192\ndisk_size_gib=32\n[paths]\ndisk=vm.img\n",
        )
        .unwrap();
        std::fs::write(directory.join("vm.img"), b"disk").unwrap();
        let loaded = Settings::load(&path, false).unwrap();
        assert!(
            loaded.disk.is_some(),
            "config parser lost disk path: {loaded:?}"
        );
        let mut cursor = Cursor::new(vec![
            "--config".into(),
            path.into_os_string(),
            "--cpus".into(),
            "4".into(),
            "--memory-mib".into(),
            "4096".into(),
        ]);
        let config = run_options(&mut cursor).unwrap();
        assert_eq!(config.hardware.cpus, 4);
        assert_eq!(config.hardware.memory_mib, 4096);
        assert_eq!(config.hardware.disk_size_gib, 32);
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn performance_flags_follow_the_same_precedence_as_hardware() {
        // explicit command line > agent-vm.ini > built-in default (design rule 9).
        let directory =
            std::env::temp_dir().join(format!("agent-vm-perf-cli-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("agent-vm.ini");
        std::fs::write(
            &path,
            "[vm]\njit_cache_mib=8\ndisk_writeback=false\n[paths]\ndisk=vm.img\n",
        )
        .unwrap();
        std::fs::write(directory.join("vm.img"), b"disk").unwrap();
        let mut cursor = Cursor::new(vec![
            "--config".into(),
            path.into_os_string(),
            "--jit-cache-mib".into(),
            "64".into(),
            "--disk-writeback".into(),
        ]);
        let config = run_options(&mut cursor).unwrap();
        assert_eq!(config.hardware.jit_cache_mib, 64);
        assert!(config.hardware.disk_writeback);
        // And the child of `start` must be told the same thing, or the setting only applies to `run`.
        let arguments = run_arguments(&config);
        let text = arguments
            .iter()
            .map(|argument| argument.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(text.contains("--jit-cache-mib 64"), "child args: {text}");
        assert!(text.contains("--disk-writeback"), "child args: {text}");
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn serial_log_belongs_to_the_disk_not_the_directory() {
        // Two work disks in one directory must not open the same console log: Windows refuses
        // the second TRUNC while a just-stopped VM still holds the file, and that showed up as
        // `file serial initialization failed` in the CLI matrix.
        let directory =
            std::env::temp_dir().join(format!("agent-vm-serial-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let first = directory.join("a.img");
        let second = directory.join("b.img");
        for disk in [&first, &second] {
            std::fs::write(disk, b"disk").unwrap();
        }
        let mut cursor = Cursor::new(vec![
            OsString::from("--image"),
            directory.join("template.img").into_os_string(),
            OsString::from("--disk"),
            second.clone().into_os_string(),
        ]);
        use crate::config::sibling_with_suffix;
        let config = run_options(&mut cursor).expect("derive serial log");
        assert_eq!(
            config.console_log,
            sibling_with_suffix(&second, ".serial.log")
        );
        assert_ne!(
            config.console_log,
            sibling_with_suffix(&first, ".serial.log")
        );

        // An explicit --console-log still wins, in either argument order.
        let named = directory.join("nested").join("custom.log");
        for order in [
            vec!["--disk", "--console-log"],
            vec!["--console-log", "--disk"],
        ] {
            let mut arguments = vec![
                OsString::from("--image"),
                directory.join("template.img").into_os_string(),
            ];
            if order[0] == "--disk" {
                arguments.push(OsString::from("--disk"));
                arguments.push(first.clone().into_os_string());
                arguments.push(OsString::from("--console-log"));
                arguments.push(named.clone().into_os_string());
            } else {
                arguments.push(OsString::from("--console-log"));
                arguments.push(named.clone().into_os_string());
                arguments.push(OsString::from("--disk"));
                arguments.push(first.clone().into_os_string());
            }
            let mut cursor = Cursor::new(arguments);
            let config = run_options(&mut cursor).expect("explicit console log");
            assert_eq!(config.console_log, named, "order {order:?}");
        }
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn explicit_instance_file_survives_the_disk_derivation() {
        // The matrix caught this: `start --disk X --instance-file Y` wrote the record at
        // X.instance.json, because --disk is applied after the parse loop and overwrote it.
        let directory =
            std::env::temp_dir().join(format!("agent-vm-instance-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("agent-vm.ini");
        std::fs::write(
            &path,
            "[vm]\ncpus=2\nmemory_mib=2048\n[paths]\ndisk=vm.img\n",
        )
        .unwrap();
        std::fs::write(directory.join("vm.img"), b"disk").unwrap();
        let disk = directory.join("vm.img").into_os_string();
        let instance = directory.join("custom.json");
        for arguments in [
            vec![
                OsString::from("--config"),
                path.clone().into_os_string(),
                OsString::from("--instance-file"),
                instance.clone().into_os_string(),
                OsString::from("--disk"),
                disk.clone(),
            ],
            vec![
                OsString::from("--config"),
                path.clone().into_os_string(),
                OsString::from("--disk"),
                disk.clone(),
                OsString::from("--instance-file"),
                instance.clone().into_os_string(),
            ],
        ] {
            let mut cursor = Cursor::new(arguments);
            let config = run_options(&mut cursor).expect("parse instance file and disk");
            assert_eq!(config.instance_file, instance);
            assert_eq!(config.ports_file, instance::ports_path(&instance));
        }
        let _ = std::fs::remove_dir_all(directory);
    }
}
