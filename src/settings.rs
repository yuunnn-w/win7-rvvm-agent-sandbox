// SPDX-License-Identifier: GPL-3.0-only
use crate::error::{Error, ErrorCode, Result};
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Hardware {
    pub cpus: u32,
    pub memory_mib: u64,
    pub disk_size_gib: u64,
    /// Per-vCPU rvJIT code cache, in MiB. This is host memory: RVVM allocates it committed.
    /// `0` keeps RVVM's own default (16 MiB). Compiling large programs in the guest is what
    /// exhausts it — once the cache is full, blocks fall back to the interpreter.
    pub jit_cache_mib: u64,
    /// When true the work disk is opened without write-through, so the host page cache absorbs
    /// guest writes. Faster; the trade is that a hard kill of the host process can lose more.
    pub disk_writeback: bool,
}

impl Default for Hardware {
    fn default() -> Self {
        Self {
            cpus: 2,
            memory_mib: 2048,
            // The template decides this: its filesystem must still pass the 120% boot check after
            // the guest adds its swapfile. The 2009-package development image uses ~12.4 GiB, so
            // 16 GiB is no longer a size that can be booted at all — see docs/adr/0006.
            disk_size_gib: 24,
            // Twice RVVM's default: the measured cost of a full code cache is silent, it just
            // becomes an interpreter. 64 MiB is the value worth raising to for big Rust/C++ builds.
            jit_cache_mib: 32,
            disk_writeback: false,
        }
    }
}

impl Hardware {
    pub fn validate(self) -> Result<Self> {
        if self.cpus == 0 || self.memory_mib == 0 || self.disk_size_gib == 0 {
            return Err(Error::new(
                ErrorCode::Configuration,
                "CPU count, memory and disk size must be positive",
            ));
        }
        // The code cache is host memory times cpus, so a typo here can ask for terabytes.
        if self.jit_cache_mib > 1024 {
            return Err(Error::new(
                ErrorCode::Configuration,
                "jit cache must be 1024 MiB or less per CPU (0 keeps the RVVM default)",
            ));
        }
        self.disk_size_gib
            .checked_mul(1024 * 1024 * 1024)
            .ok_or_else(|| {
                Error::new(ErrorCode::Configuration, "disk size overflows host offsets")
            })?;
        Ok(self)
    }
}

const DEFAULT_CONFIG: &str = r#"# agent-vm.ini — paths are relative to this file, not the shell CWD.
[vm]
cpus = 2
memory_mib = 2048
disk_size_gib = 24
# rvJIT code cache per vCPU, in MiB (host memory, allocated committed). 0 keeps RVVM's 16 MiB.
# Raise it to 64 for large Rust/C++ builds in the guest; a full cache is not an error, it just
# silently falls back to the interpreter.
jit_cache_mib = 32
# true opens the work disk without write-through, so the host page cache absorbs guest writes.
# Faster; more is lost if the host process is killed rather than stopped.
disk_writeback = false

[ssh]
user = root
# Optional standard OpenSSH private key. If omitted, ssh asks for a password.
# key = root-id.pem

[paths]
# Fill in image to create a disk, or disk to boot an existing disk.
# If both are present, an existing disk takes precedence.
# image = agent-template.img
# disk = disk/agent-template.work.img
"#;

#[derive(Clone, Debug)]
pub struct Settings {
    pub path: PathBuf,
    pub base: PathBuf,
    pub hardware: Hardware,
    pub image: Option<PathBuf>,
    pub disk: Option<PathBuf>,
    pub ssh_user: String,
    pub ssh_key: Option<PathBuf>,
    pub image_explicit: bool,
}

impl Settings {
    pub fn load(path: &Path, create: bool) -> Result<Self> {
        // Resolve once, in the plain form: `base`, the joins built from it and the paths written
        // back into this file all have to be comparable with each other.
        let path = &crate::platform::absolute_path(path);
        if !path.exists() {
            if create {
                if let Some(parent) = path
                    .parent()
                    .filter(|parent| !parent.as_os_str().is_empty())
                {
                    std::fs::create_dir_all(parent)
                        .map_err(|error| Error::io("create config directory", error))?;
                }
                let mut file = std::fs::File::create(path)
                    .map_err(|error| Error::io(format!("create {}", path.display()), error))?;
                file.write_all(DEFAULT_CONFIG.as_bytes())
                    .and_then(|_| file.sync_all())
                    .map_err(|error| Error::io("sync initial config", error))?;
            } else {
                return Ok(Self {
                    path: path.to_path_buf(),
                    base: base(path),
                    hardware: Hardware::default(),
                    image: None,
                    disk: None,
                    ssh_user: "root".into(),
                    ssh_key: None,
                    image_explicit: false,
                });
            }
        }
        let text = std::fs::read_to_string(path)
            .map_err(|error| Error::io(format!("read config {}", path.display()), error))?;
        let mut settings = Self {
            path: path.to_path_buf(),
            base: base(path),
            hardware: Hardware::default(),
            image: None,
            disk: None,
            ssh_user: "root".into(),
            ssh_key: None,
            image_explicit: false,
        };
        let mut section = String::new();
        for (index, original) in text.lines().enumerate() {
            let line = strip_comment(original).trim();
            if line.is_empty() {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                section = line[1..line.len() - 1].trim().to_owned();
                if section != "vm" && section != "paths" && section != "ssh" {
                    return Err(config_error(path, index, "unknown config section"));
                }
                continue;
            }
            let (key, value) = line
                .split_once('=')
                .ok_or_else(|| config_error(path, index, "expected key = value"))?;
            let key = key.trim();
            let value =
                parse_value(value.trim()).map_err(|message| config_error(path, index, message))?;
            match (section.as_str(), key) {
                ("vm", "cpus") => {
                    settings.hardware.cpus = parse_number(&value)
                        .and_then(|number| u32::try_from(number).ok())
                        .ok_or_else(|| config_error(path, index, "invalid CPU count"))?
                }
                ("vm", "memory_mib") => {
                    settings.hardware.memory_mib = parse_number(&value)
                        .ok_or_else(|| config_error(path, index, "invalid memory size"))?
                }
                ("vm", "disk_size_gib") => {
                    settings.hardware.disk_size_gib = parse_number(&value)
                        .ok_or_else(|| config_error(path, index, "invalid disk size"))?
                }
                ("vm", "jit_cache_mib") => {
                    settings.hardware.jit_cache_mib = parse_number(&value)
                        .ok_or_else(|| config_error(path, index, "invalid JIT cache size"))?
                }
                ("vm", "disk_writeback") => {
                    settings.hardware.disk_writeback = parse_bool(&value)
                        .ok_or_else(|| config_error(path, index, "expected true or false"))?
                }
                ("paths", "image" | "template") => {
                    settings.image = nonempty_path(&value).map(|path| settings.base.join(path));
                    settings.image_explicit = settings.image.is_some();
                }
                ("paths", "disk") => {
                    settings.disk = nonempty_path(&value).map(|path| settings.base.join(path));
                }
                ("ssh", "user") => {
                    if value.is_empty() || value.contains(['\0', '\n', '\r']) {
                        return Err(config_error(path, index, "invalid SSH username"));
                    }
                    settings.ssh_user = value;
                }
                ("ssh", "key") => {
                    settings.ssh_key = nonempty_path(&value).map(|path| settings.base.join(path));
                }
                _ => return Err(config_error(path, index, "unknown config key")),
            }
        }
        // A config written by an older build carries the `\\?\` form that canonicalize() produced.
        // Reading it back in the plain form keeps `[paths]` values comparable with this file's own
        // directory, so the next write stores a relative path again.
        settings.image = settings
            .image
            .as_ref()
            .map(|value| crate::platform::absolute_path(value));
        settings.disk = settings
            .disk
            .as_ref()
            .map(|value| crate::platform::absolute_path(value));
        settings.ssh_key = settings
            .ssh_key
            .as_ref()
            .map(|value| crate::platform::absolute_path(value));
        settings.hardware.validate()?;
        Ok(settings)
    }

    pub fn default_instance_file(&self) -> PathBuf {
        self.disk
            .as_ref()
            .map(|disk| crate::config::sibling_with_suffix(disk, ".instance.json"))
            .unwrap_or_else(|| self.base.join("agent-work.img.instance.json"))
    }

    pub fn persist_disk(&self, disk: &Path) -> Result<()> {
        let text = std::fs::read_to_string(&self.path)
            .map_err(|error| Error::io("read config before saving disk path", error))?;
        let value = quote_path(&self.portable_path(disk));
        let mut output = Vec::new();
        let mut section = String::new();
        let mut replaced = false;
        let mut paths_seen = false;
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with('[') && trimmed.ends_with(']') {
                if section == "paths" && !replaced {
                    output.push(format!("disk = {}", value));
                    replaced = true;
                }
                section = trimmed[1..trimmed.len() - 1].trim().to_owned();
                if section == "paths" {
                    paths_seen = true;
                }
                output.push(line.to_owned());
                continue;
            }
            if section == "paths"
                && strip_comment(line)
                    .split_once('=')
                    .is_some_and(|(key, _)| key.trim() == "disk")
                && !trimmed.starts_with('#')
                && !trimmed.starts_with(';')
            {
                output.push(format!("disk = {}", value));
                replaced = true;
            } else {
                output.push(line.to_owned());
            }
        }
        if section == "paths" && !replaced {
            output.push(format!("disk = {}", value));
        }
        if !paths_seen {
            output.push(String::new());
            output.push("[paths]".into());
            output.push(format!("disk = {}", value));
        }
        let temporary = self.path.with_extension("ini.tmp");
        let mut file = std::fs::File::create(&temporary)
            .map_err(|error| Error::io("create config replacement", error))?;
        file.write_all((output.join("\n") + "\n").as_bytes())
            .and_then(|_| file.sync_all())
            .map_err(|error| Error::io("sync config replacement", error))?;
        drop(file);
        crate::platform::replace_file(&temporary, &self.path)
    }

    fn portable_path(&self, disk: &Path) -> String {
        match disk.strip_prefix(&self.base) {
            Ok(relative) => relative
                .components()
                .map(|component| component.as_os_str().to_string_lossy().replace('\\', "/"))
                .collect::<Vec<_>>()
                .join("/"),
            // Not under the config directory: on Windows current_exe() can hand back a
            // verbatim base, so this also happens for a disk in the same directory.
            // Keep the given path instead of rebuilding it from components, which used
            // to write a broken "D:/\/Code/..." value into agent-vm.ini.
            Err(_) => disk.display().to_string(),
        }
    }
}

fn base(path: &Path) -> PathBuf {
    path.parent()
        .unwrap_or_else(|| Path::new("."))
        .to_path_buf()
}

fn config_error(path: &Path, line: usize, message: impl AsRef<str>) -> Error {
    Error::new(
        ErrorCode::Configuration,
        format!("{}:{}: {}", path.display(), line + 1, message.as_ref()),
    )
}

fn strip_comment(line: &str) -> &str {
    let mut quoted = false;
    let mut escaped = false;
    for (index, character) in line.char_indices() {
        if escaped {
            escaped = false;
        } else if character == '\\' && quoted {
            escaped = true;
        } else if character == '"' {
            quoted = !quoted;
        } else if !quoted && (character == '#' || character == ';') {
            return &line[..index];
        }
    }
    line
}

fn parse_value(value: &str) -> std::result::Result<String, &'static str> {
    if let Some(rest) = value.strip_prefix('"') {
        let mut output = String::new();
        let mut chars = rest.chars();
        while let Some(character) = chars.next() {
            match character {
                '"' if chars.as_str().trim().is_empty() => return Ok(output),
                '"' => return Err("characters after quoted value"),
                '\\' => match chars.next() {
                    Some('\\') => output.push('\\'),
                    Some('"') => output.push('"'),
                    Some('n') => output.push('\n'),
                    _ => return Err("invalid quoted escape"),
                },
                other => output.push(other),
            }
        }
        Err("unterminated quoted value")
    } else {
        Ok(value.trim().to_owned())
    }
}

fn parse_number(value: &str) -> Option<u64> {
    value.parse().ok()
}

fn parse_bool(value: &str) -> Option<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "true" | "yes" | "1" => Some(true),
        "false" | "no" | "0" => Some(false),
        _ => None,
    }
}

fn nonempty_path(value: &str) -> Option<PathBuf> {
    if value.is_empty() {
        None
    } else {
        Some(PathBuf::from(value))
    }
}

fn quote_path(path: &str) -> String {
    format!("\"{}\"", path.replace('\\', "\\\\").replace('"', "\\\""))
}

pub fn default_path() -> Result<PathBuf> {
    let executable =
        std::env::current_exe().map_err(|error| Error::io("locate agent-vm executable", error))?;
    // current_exe() may name the executable in the `\\?\` namespace, and every path built from
    // that base inherits it. Keep the config directory in the plain form the user wrote.
    let executable = crate::platform::absolute_path(&executable);
    Ok(executable
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("agent-vm.ini"))
}

pub fn derived_disk(base: &Path, image: &Path) -> PathBuf {
    let stem = image
        .file_stem()
        .and_then(|value| value.to_str())
        .filter(|value| !value.is_empty())
        .unwrap_or("agent");
    base.join("disk").join(format!("{}.work.img", stem))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_outside_the_config_dir_is_written_verbatim() {
        // A verbatim Windows base (current_exe() can return one) must not turn a
        // same-directory disk into "D:/\/Code/..." inside agent-vm.ini.
        let directory =
            std::env::temp_dir().join(format!("agent-vm-portable-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("agent-vm.ini");
        std::fs::write(
            &path,
            "[paths]
disk = work/img.img
",
        )
        .unwrap();
        let settings = Settings::load(&path, false).unwrap();
        let outside = Path::new("/somewhere/else/img.img");
        let rendered = settings.portable_path(outside);
        assert_eq!(rendered, outside.display().to_string());
        let inside = settings.base.join("work").join("img.img");
        assert_eq!(settings.portable_path(&inside), "work/img.img");
        std::fs::remove_dir_all(&directory).ok();
    }

    #[test]
    fn config_defaults_paths_and_disk_update() {
        let directory =
            std::env::temp_dir().join(format!("agent-vm-settings-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("agent-vm.ini");
        let settings = Settings::load(&path, true).unwrap();
        assert_eq!(settings.hardware, Hardware::default());
        assert!(settings.image.is_none());
        assert!(settings.disk.is_none());
        std::fs::write(
            &path,
            "[vm]\ncpus=4\nmemory_mib=4096\ndisk_size_gib=32\n[paths]\nimage=\"images/linux.img\"\n",
        )
        .unwrap();
        let settings = Settings::load(&path, false).unwrap();
        assert_eq!(settings.hardware.cpus, 4);
        assert_eq!(settings.image, Some(directory.join("images/linux.img")));
        let disk = derived_disk(&directory, settings.image.as_ref().unwrap());
        settings.persist_disk(&disk).unwrap();
        let saved = Settings::load(&path, false).unwrap();
        assert_eq!(saved.disk, Some(disk));
        assert_eq!(saved.hardware.cpus, 4);
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn the_performance_knobs_are_configurable_and_bounded() {
        let directory = std::env::temp_dir().join(format!("agent-vm-perf-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("agent-vm.ini");
        // The shipped defaults are what a fresh config must carry.
        let fresh = Settings::load(&path, true).unwrap();
        assert_eq!(
            fresh.hardware.jit_cache_mib,
            Hardware::default().jit_cache_mib
        );
        assert!(!fresh.hardware.disk_writeback);

        std::fs::write(
            &path,
            "[vm]\ncpus=4\nmemory_mib=4096\ndisk_size_gib=16\njit_cache_mib=64\ndisk_writeback=yes\n[paths]\ndisk=work.img\n",
        )
        .unwrap();
        let settings = Settings::load(&path, false).unwrap();
        assert_eq!(settings.hardware.jit_cache_mib, 64);
        assert!(settings.hardware.disk_writeback);
        // Rewriting the disk path must not lose the tuning lines (they are not [paths]).
        let disk = settings.disk.clone().unwrap();
        settings.persist_disk(&disk).unwrap();
        assert_eq!(
            Settings::load(&path, false).unwrap().hardware.jit_cache_mib,
            64
        );

        // 0 is a real value (RVVM's own default); an absurd one is refused before any allocation.
        std::fs::write(&path, "[vm]\njit_cache_mib=0\n[paths]\ndisk=work.img\n").unwrap();
        assert_eq!(
            Settings::load(&path, false).unwrap().hardware.jit_cache_mib,
            0
        );
        std::fs::write(&path, "[vm]\njit_cache_mib=8192\n[paths]\ndisk=work.img\n").unwrap();
        assert!(Settings::load(&path, false).is_err());
        std::fs::write(
            &path,
            "[vm]\ndisk_writeback=maybe\n[paths]\ndisk=work.img\n",
        )
        .unwrap();
        assert!(Settings::load(&path, false).is_err());
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn a_config_keeps_the_relative_disk_path_it_was_given() {
        // Writing the disk back used to store the `\\?\D:\…` form that canonicalize() produces.
        // A person editing agent-vm.ini cannot compare that with the directory they are standing
        // in, and a real Windows 7 acceptance reported the rewrite as surprising.
        let directory =
            std::env::temp_dir().join(format!("agent-vm-relative-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("agent-vm.ini");
        std::fs::write(
            &path,
            "[paths]\nimage = agent-template.img\ndisk = disk/agent-vm.img\n",
        )
        .unwrap();
        let settings = Settings::load(&path, false).unwrap();
        let disk = settings.disk.clone().expect("disk path");
        assert!(disk.is_absolute());
        settings.persist_disk(&disk).unwrap();
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(saved.contains("disk/agent-vm.img"), "{saved}");
        assert!(
            !saved.contains("\\\\?\\"),
            "verbatim path written back: {saved}"
        );
        let _ = std::fs::remove_dir_all(directory);
    }

    #[cfg(windows)]
    #[test]
    fn a_verbatim_disk_written_by_an_older_build_is_read_back_plain() {
        let directory =
            std::env::temp_dir().join(format!("agent-vm-verbatim-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let target = directory.join("disk").join("agent-vm.img");
        let path = directory.join("agent-vm.ini");
        // Exactly the spelling an 0.5.0 build wrote: canonicalize()'s value handed to quote_path(),
        // which doubles every backslash inside the quotes.
        let verbatim = format!("\\\\?\\{}", target.display());
        std::fs::write(
            &path,
            format!("[paths]\ndisk = {}\n", quote_path(&verbatim)),
        )
        .unwrap();
        let settings = Settings::load(&path, false).unwrap();
        let disk = settings.disk.clone().expect("disk path");
        assert_eq!(disk, target);
        assert!(!disk.as_os_str().to_string_lossy().starts_with("\\\\?\\"));
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn empty_config_has_no_launch_source() {
        let directory = std::env::temp_dir().join(format!("agent-vm-empty-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("agent-vm.ini");
        std::fs::write(&path, "# intentionally empty\n").unwrap();
        let settings = Settings::load(&path, false).unwrap();
        assert!(settings.image.is_none() && settings.disk.is_none());
        let _ = std::fs::remove_dir_all(directory);
    }
}
