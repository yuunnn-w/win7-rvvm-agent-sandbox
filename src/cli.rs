// SPDX-License-Identifier: GPL-3.0-only
use crate::config::{ConsoleMode, NetworkMode, Profile, RunConfig, SshEndpoint};
use crate::disk;
use crate::engine;
use crate::error::{Error, ErrorCode, Result};
#[cfg(feature = "ssh")]
use crate::task::TaskOutput;
use crate::task::{ConnectionConfig, TaskSpec};
#[cfg(feature = "ssh")]
use crate::transfer::TransferLimits;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::Read;
#[cfg(feature = "ssh")]
use std::io::Write;
use std::path::PathBuf;

const HELP: &str = r#"agent-vm 0.1.0 — offline riscv64 Linux development sandbox

USAGE:
  agent-vm run [--template FILE] [--disk FILE] [--profile agent-dev|minimal]
               [--network isolated|off|nat] [--ssh IPv4:PORT]
               [--console file|stdio] [--console-log FILE] [--ephemeral]
  agent-vm create --template FILE --disk FILE
  agent-vm inspect --disk FILE [--hash]
  agent-vm backup --disk FILE [--backups DIR]
  agent-vm restore --disk FILE --backup FILE
  agent-vm reset --template FILE --disk FILE --yes
  agent-vm verify --backup FILE --sha256 HEX

SSH commands (require the ssh feature and a private key):
  agent-vm health --key FILE [connection options]
  agent-vm poweroff --user root --key FILE [connection options]
  agent-vm exec --key FILE [task options] -- COMMAND [ARG ...]
  agent-vm task-start --key FILE [task options] -- COMMAND [ARG ...]
  agent-vm task-wait --key FILE --task-id ID
  agent-vm task-status --key FILE --task-id ID
  agent-vm task-cancel --key FILE --task-id ID
  agent-vm import --key FILE --source DIR
  agent-vm export --key FILE --destination NEW_DIR

Connection options:
  --ssh IPv4:PORT              Default: 127.0.0.1:2222
  --user NAME                  Default: agent
  --host-key-file FILE         Default: agent-work.ssh-host-key
  --trust-on-first-use         Persist a new host key after console verification
  --connect-timeout SECONDS    Default: 30

Task options:
  --task-id ID                 Reconnectable deterministic identifier
  --cwd /workspace[/...]       Guest working directory
  --env KEY=VALUE              Whitelisted environment; repeatable
  --timeout SECONDS            Default: 3600
  --output-limit-kib N         Default: 1024, maximum: 65536
  --memory-mib N               Guest RLIMIT_AS
  --pids N                     Guest RLIMIT_NPROC for the agent user
  --stdin-file FILE            Use '-' for bounded standard input

High-risk operations:
  reset requires --yes. Non-loopback run listeners require --allow-remote-ssh.
  nat enables guest egress. isolated is fail-closed and is the default.
"#;

pub fn main_entry() -> i32 {
    let mut args: Vec<OsString> = std::env::args_os().skip(1).collect();
    if args.is_empty() {
        print!("{}", HELP);
        return 2;
    }
    let command = args
        .remove(0)
        .into_string()
        .unwrap_or_else(|_| String::new());
    let mut cursor = Cursor::new(args);
    match dispatch(&command, &mut cursor) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("agent-vm[{:?}]: {}", error.code, error.message);
            error.exit_code()
        }
    }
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
        "create" => create_command(cursor),
        "inspect" => inspect_command(cursor),
        "backup" => backup_command(cursor),
        "restore" => restore_command(cursor),
        "reset" => reset_command(cursor),
        "verify" => verify_command(cursor),
        "health" => health_command(cursor),
        "poweroff" => poweroff_command(cursor),
        "exec" => task_command(cursor, TaskAction::Run),
        "task-start" => task_command(cursor, TaskAction::Start),
        "task-wait" => id_task_command(cursor, IdTaskAction::Wait),
        "task-status" => id_task_command(cursor, IdTaskAction::Status),
        "task-cancel" => id_task_command(cursor, IdTaskAction::Cancel),
        "import" => transfer_command(cursor, TransferAction::Import),
        "export" => transfer_command(cursor, TransferAction::Export),
        _ => Err(Error::new(
            ErrorCode::Usage,
            format!("unknown command '{}'; use --help", command),
        )),
    }
}

fn features() -> String {
    let mut values = Vec::new();
    if cfg!(feature = "rvvm") {
        values.push("rvvm");
    }
    if cfg!(feature = "ssh") {
        values.push("ssh");
    }
    if values.is_empty() {
        "core-only".into()
    } else {
        values.join(",")
    }
}

fn run_command(cursor: &mut Cursor) -> Result<i32> {
    let mut config = RunConfig {
        template: PathBuf::from("agent-template.img"),
        disk: PathBuf::from("agent-work.img"),
        profile: Profile::AgentDev,
        network: NetworkMode::Isolated,
        ssh: Some("127.0.0.1:2222".parse().unwrap()),
        console: ConsoleMode::File,
        console_log: PathBuf::from("logs/serial.log"),
        console_log_limit: 16 * 1024 * 1024,
        ephemeral: false,
        allow_remote_ssh: false,
    };
    let mut explicit_ssh = false;
    while let Some(flag) = cursor.flag()? {
        match flag.as_str() {
            "--template" => config.template = cursor.path(&flag)?,
            "--disk" => config.disk = cursor.path(&flag)?,
            "--profile" => config.profile = cursor.text(&flag)?.parse()?,
            "--network" => config.network = cursor.text(&flag)?.parse()?,
            "--ssh" => {
                explicit_ssh = true;
                let value = cursor.text(&flag)?;
                config.ssh = if value == "off" {
                    None
                } else {
                    Some(value.parse()?)
                };
            }
            "--console" => config.console = cursor.text(&flag)?.parse()?,
            "--console-log" => config.console_log = cursor.path(&flag)?,
            "--console-log-limit-mib" => {
                config.console_log_limit = number::<u64>(cursor.text(&flag)?, &flag)?
                    .checked_mul(1024 * 1024)
                    .ok_or_else(|| {
                        Error::new(ErrorCode::Configuration, "console log limit overflow")
                    })?
            }
            "--ephemeral" => config.ephemeral = true,
            "--allow-remote-ssh" => config.allow_remote_ssh = true,
            _ => return Err(unknown(flag)),
        }
    }
    if config.network == NetworkMode::Off && !explicit_ssh {
        config.ssh = None;
    }
    let report = engine::run(&config)?;
    eprintln!(
        "agent-vm: stopped; disk={} created={} ephemeral={}",
        report.disk.display(),
        report.created,
        report.ephemeral
    );
    Ok(if report.interrupted { 130 } else { 0 })
}

fn create_command(cursor: &mut Cursor) -> Result<i32> {
    let mut template = None;
    let mut disk_path = None;
    while let Some(flag) = cursor.flag()? {
        match flag.as_str() {
            "--template" => template = Some(cursor.path(&flag)?),
            "--disk" => disk_path = Some(cursor.path(&flag)?),
            _ => return Err(unknown(flag)),
        }
    }
    let template = required(template, "--template")?;
    let disk_path = required(disk_path, "--disk")?;
    disk::clone_image(&template, &disk_path)?;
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
    let info = disk::inspect_disk(&required(disk_path, "--disk")?, with_hash)?;
    println!(
        "path={}\nlogical_bytes={}\nallocated_bytes={}\nsha256={}",
        info.path.display(),
        info.logical_bytes,
        info.allocated_bytes,
        info.sha256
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
            "--template" => template = Some(cursor.path(&flag)?),
            "--disk" => disk_path = Some(cursor.path(&flag)?),
            "--yes" => confirmed = true,
            _ => return Err(unknown(flag)),
        }
    }
    let preserved = disk::reset(
        &required(template, "--template")?,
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

struct ConnectionBuilder {
    endpoint: SshEndpoint,
    user: String,
    key: Option<PathBuf>,
    host_key_file: PathBuf,
    trust: bool,
    timeout: u64,
}

impl ConnectionBuilder {
    fn new() -> Self {
        Self {
            endpoint: "127.0.0.1:2222".parse().unwrap(),
            user: "agent".into(),
            key: None,
            host_key_file: PathBuf::from("agent-work.ssh-host-key"),
            trust: false,
            timeout: 30,
        }
    }

    fn option(&mut self, flag: &str, cursor: &mut Cursor) -> Result<bool> {
        match flag {
            "--ssh" => self.endpoint = cursor.text(flag)?.parse()?,
            "--user" => self.user = cursor.text(flag)?,
            "--key" => self.key = Some(cursor.path(flag)?),
            "--host-key-file" => self.host_key_file = cursor.path(flag)?,
            "--trust-on-first-use" => self.trust = true,
            "--connect-timeout" => self.timeout = number::<u64>(cursor.text(flag)?, flag)?,
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn build(self) -> Result<ConnectionConfig> {
        let config = ConnectionConfig {
            endpoint: self.endpoint,
            user: self.user,
            private_key: required(self.key, "--key")?,
            host_key_file: self.host_key_file,
            trust_on_first_use: self.trust,
            timeout_seconds: self.timeout,
        };
        config.validate()?;
        Ok(config)
    }
}

#[derive(Clone, Copy)]
enum TaskAction {
    Run,
    Start,
}

fn task_command(cursor: &mut Cursor, action: TaskAction) -> Result<i32> {
    let mut connection = ConnectionBuilder::new();
    let mut id = None;
    let mut cwd = "/workspace".to_owned();
    let mut environment = BTreeMap::new();
    let mut timeout = 3600u64;
    let mut output_limit = 1024usize * 1024;
    let mut memory = None;
    let mut pids = None;
    let mut stdin = Vec::new();
    let command;
    loop {
        let flag = cursor.flag()?.ok_or_else(|| {
            Error::new(
                ErrorCode::Usage,
                "task command requires -- followed by COMMAND",
            )
        })?;
        if flag == "--" {
            command = cursor.remaining_utf8()?;
            break;
        }
        if connection.option(&flag, cursor)? {
            continue;
        }
        match flag.as_str() {
            "--task-id" => id = Some(cursor.text(&flag)?),
            "--cwd" => cwd = cursor.text(&flag)?,
            "--env" => {
                let value = cursor.text(&flag)?;
                let (key, value) = value.split_once('=').ok_or_else(|| {
                    Error::new(ErrorCode::Configuration, "--env requires KEY=VALUE")
                })?;
                environment.insert(key.to_owned(), value.to_owned());
            }
            "--timeout" => timeout = number::<u64>(cursor.text(&flag)?, &flag)?,
            "--output-limit-kib" => {
                output_limit = number::<u64>(cursor.text(&flag)?, &flag)?
                    .checked_mul(1024)
                    .and_then(|v| usize::try_from(v).ok())
                    .ok_or_else(|| Error::new(ErrorCode::Configuration, "output limit overflow"))?
            }
            "--memory-mib" => memory = Some(number::<u64>(cursor.text(&flag)?, &flag)?),
            "--pids" => {
                pids = Some(
                    number::<u64>(cursor.text(&flag)?, &flag)?
                        .try_into()
                        .map_err(|_| Error::new(ErrorCode::Configuration, "PID limit overflow"))?,
                )
            }
            "--stdin-file" => stdin = read_bounded(&cursor.path(&flag)?, 64 * 1024 * 1024)?,
            _ => return Err(unknown(flag)),
        }
    }
    let connection = connection.build()?;
    let mut spec = TaskSpec::new(command)?;
    if let Some(id) = id {
        spec.id = id;
    }
    spec.cwd = cwd;
    spec.environment = environment;
    spec.timeout_seconds = timeout;
    spec.output_limit = output_limit;
    spec.memory_limit_mib = memory;
    spec.pid_limit = pids;
    spec.stdin = stdin;
    spec.validate()?;
    #[cfg(feature = "ssh")]
    {
        match action {
            TaskAction::Run => {
                let output = crate::task::ssh::run_task(&connection, &spec)?;
                emit_task_output(&output)?;
                Ok(output.status.clamp(0, 255))
            }
            TaskAction::Start => {
                println!("{}", crate::task::ssh::start_task(&connection, &spec)?);
                Ok(0)
            }
        }
    }
    #[cfg(not(feature = "ssh"))]
    {
        let _ = (connection, spec, action);
        Err(feature_required("ssh"))
    }
}

#[derive(Clone, Copy)]
enum IdTaskAction {
    Wait,
    Status,
    Cancel,
}

fn id_task_command(cursor: &mut Cursor, action: IdTaskAction) -> Result<i32> {
    let mut connection = ConnectionBuilder::new();
    let mut id = None;
    let mut output_limit = 64 * 1024 * 1024;
    while let Some(flag) = cursor.flag()? {
        if connection.option(&flag, cursor)? {
            continue;
        }
        match flag.as_str() {
            "--task-id" => id = Some(cursor.text(&flag)?),
            "--output-limit-kib" => {
                output_limit = number::<u64>(cursor.text(&flag)?, &flag)?
                    .checked_mul(1024)
                    .and_then(|v| usize::try_from(v).ok())
                    .ok_or_else(|| Error::new(ErrorCode::Configuration, "output limit overflow"))?
            }
            _ => return Err(unknown(flag)),
        }
    }
    let connection = connection.build()?;
    let id = required(id, "--task-id")?;
    #[cfg(feature = "ssh")]
    {
        match action {
            IdTaskAction::Wait => {
                let output = crate::task::ssh::wait_task(&connection, &id, output_limit)?;
                emit_task_output(&output)?;
                Ok(output.status.clamp(0, 255))
            }
            IdTaskAction::Status => {
                println!("{}", crate::task::ssh::task_status(&connection, &id)?);
                Ok(0)
            }
            IdTaskAction::Cancel => {
                println!("{}", crate::task::ssh::task_cancel(&connection, &id)?);
                Ok(0)
            }
        }
    }
    #[cfg(not(feature = "ssh"))]
    {
        let _ = (connection, id, action, output_limit);
        Err(feature_required("ssh"))
    }
}

fn poweroff_command(cursor: &mut Cursor) -> Result<i32> {
    let mut connection = ConnectionBuilder::new();
    while let Some(flag) = cursor.flag()? {
        if !connection.option(&flag, cursor)? {
            return Err(unknown(flag));
        }
    }
    let connection = connection.build()?;
    if connection.user != "root" {
        return Err(Error::new(
            ErrorCode::Configuration,
            "poweroff requires the explicit owner channel: --user root",
        ));
    }
    #[cfg(feature = "ssh")]
    {
        let spec = TaskSpec::new(vec!["sh".into(), "-c".into(), "sync; poweroff".into()])?;
        crate::task::ssh::start_task(&connection, &spec)?;
        println!("guest poweroff requested");
        Ok(0)
    }
    #[cfg(not(feature = "ssh"))]
    {
        let _ = connection;
        Err(feature_required("ssh"))
    }
}

fn health_command(cursor: &mut Cursor) -> Result<i32> {
    let mut connection = ConnectionBuilder::new();
    while let Some(flag) = cursor.flag()? {
        if !connection.option(&flag, cursor)? {
            return Err(unknown(flag));
        }
    }
    let connection = connection.build()?;
    #[cfg(feature = "ssh")]
    {
        println!("{}", crate::task::ssh::health(&connection)?);
        Ok(0)
    }
    #[cfg(not(feature = "ssh"))]
    {
        let _ = connection;
        Err(feature_required("ssh"))
    }
}

#[derive(Clone, Copy)]
enum TransferAction {
    Import,
    Export,
}

fn transfer_command(cursor: &mut Cursor, action: TransferAction) -> Result<i32> {
    let mut connection = ConnectionBuilder::new();
    let mut path = None;
    while let Some(flag) = cursor.flag()? {
        if connection.option(&flag, cursor)? {
            continue;
        }
        match (flag.as_str(), action) {
            ("--source", TransferAction::Import) | ("--destination", TransferAction::Export) => {
                path = Some(cursor.path(&flag)?)
            }
            _ => return Err(unknown(flag)),
        }
    }
    let connection = connection.build()?;
    let path = required(
        path,
        match action {
            TransferAction::Import => "--source",
            TransferAction::Export => "--destination",
        },
    )?;
    #[cfg(feature = "ssh")]
    {
        let summary = match action {
            TransferAction::Import => {
                crate::task::ssh::import_workspace(&connection, &path, TransferLimits::default())?
            }
            TransferAction::Export => {
                crate::task::ssh::export_workspace(&connection, &path, TransferLimits::default())?
            }
        };
        println!(
            "entries={}\nfiles={}\nbytes={}",
            summary.entries, summary.files, summary.bytes
        );
        Ok(0)
    }
    #[cfg(not(feature = "ssh"))]
    {
        let _ = (connection, path, action);
        Err(feature_required("ssh"))
    }
}

#[cfg(feature = "ssh")]
fn emit_task_output(output: &TaskOutput) -> Result<()> {
    std::io::stdout()
        .write_all(&output.stdout)
        .and_then(|_| std::io::stdout().flush())
        .map_err(|e| Error::io("write task stdout", e))?;
    std::io::stderr()
        .write_all(&output.stderr)
        .and_then(|_| std::io::stderr().flush())
        .map_err(|e| Error::io("write task stderr", e))?;
    if output.stdout_truncated {
        eprintln!("agent-vm: stdout was truncated at its configured limit");
    }
    if output.stderr_truncated {
        eprintln!("agent-vm: stderr was truncated at its configured limit");
    }
    if output.timed_out {
        eprintln!("agent-vm: task exceeded its timeout and its process group was terminated");
    }
    Ok(())
}

fn read_bounded(path: &PathBuf, limit: u64) -> Result<Vec<u8>> {
    let mut output = Vec::new();
    if path.as_os_str() == "-" {
        std::io::stdin()
            .take(limit + 1)
            .read_to_end(&mut output)
            .map_err(|e| Error::io("read task stdin", e))?;
    } else {
        let file = std::fs::File::open(path).map_err(|e| Error::io("open task stdin file", e))?;
        file.take(limit + 1)
            .read_to_end(&mut output)
            .map_err(|e| Error::io("read task stdin file", e))?;
    }
    if output.len() as u64 > limit {
        return Err(Error::new(
            ErrorCode::Configuration,
            "task stdin exceeds 64 MiB",
        ));
    }
    Ok(output)
}

struct Cursor {
    values: Vec<OsString>,
    position: usize,
}
impl Cursor {
    fn new(values: Vec<OsString>) -> Self {
        Self {
            values,
            position: 0,
        }
    }
    fn next(&mut self) -> Option<OsString> {
        let value = self.values.get(self.position).cloned();
        if value.is_some() {
            self.position += 1;
        }
        value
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
    fn remaining_utf8(&mut self) -> Result<Vec<String>> {
        let mut values = Vec::new();
        while let Some(value) = self.next() {
            values.push(value.into_string().map_err(|_| {
                Error::new(
                    ErrorCode::Usage,
                    "remote command arguments must be valid Unicode",
                )
            })?);
        }
        Ok(values)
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
#[cfg(not(feature = "ssh"))]
fn feature_required(feature: &str) -> Error {
    Error::new(
        ErrorCode::Unsupported,
        format!(
            "this binary lacks the '{}' feature; use a full static build",
            feature
        ),
    )
}
