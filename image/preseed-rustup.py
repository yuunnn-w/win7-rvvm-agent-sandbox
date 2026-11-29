#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-only
"""Preseed Rust toolchains into an Alpine riscv64 rootfs, from the build host.

The deployment machine is offline, so the toolchains, rust-src and every cross
target std have to be inside the image. Doing it here rather than inside the guest
matters: unpacking hundreds of megabytes under QEMU measured about 25 MiB/min, while
the build host does it natively. The only step still run inside the rootfs is rustup
recording the toolchains, which needs no network.

    image/preseed-rustup.py ROOTFS

Environment:
  AGENT_RUST_STABLE       default: stable
  AGENT_RUST_NIGHTLY      default: nightly-2026-11-28  (the pin scripts/build-win7.sh uses)
  AGENT_RUST_TARGETS      default: the Windows and x86_64 Linux targets
  AGENT_RUST_DIST         default: https://static.rust-lang.org  (e.g. https://rsproxy.cn)
  AGENT_RUST_NO_CHROOT=1  place the files only, skip the rustup step (dry run)
"""
import hashlib
import os
import shutil
import subprocess
import sys
import tarfile
import tempfile
import urllib.request

try:
    import tomllib
except ModuleNotFoundError:
    sys.exit("python 3.11+ is required (tomllib)")

HOST = "riscv64gc-unknown-linux-musl"
RUSTUP_HOME = "/opt/rustup"
CARGO_HOME = "/opt/cargo"
# Only the stable channel gets cross target stds. The pinned nightly exists for
# -Z build-std (the tier-3 x86_64-win7-windows-gnu target), which builds std from
# source and therefore needs rust-src, not a prebuilt std.
DEFAULT_TARGETS = "x86_64-pc-windows-gnu x86_64-unknown-linux-musl x86_64-unknown-linux-gnu"


def conf(name, default=""):
    return os.environ.get(name, default) or default


def dist_base():
    return conf("AGENT_RUST_DIST", "https://static.rust-lang.org").rstrip("/")


def toolchains():
    names = []
    if conf("AGENT_RUST_STABLE", "stable"):
        names.append(conf("AGENT_RUST_STABLE", "stable"))
    if conf("AGENT_RUST_NIGHTLY", "nightly-2026-11-28"):
        names.append(conf("AGENT_RUST_NIGHTLY", "nightly-2026-11-28"))
    return names


def targets():
    return conf("AGENT_RUST_TARGETS", DEFAULT_TARGETS).split()


def download(url, where, name=None):
    path = os.path.join(where, name or url.rsplit("/", 1)[-1])
    with urllib.request.urlopen(url, timeout=180) as response, open(path, "wb") as out:
        shutil.copyfileobj(response, out, 1 << 20)
    return path


def check_hash(path, want, label):
    if not want:
        return
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for chunk in iter(lambda: handle.read(1 << 20), b""):
            digest.update(chunk)
    if digest.hexdigest() != want:
        sys.exit(f"sha256 mismatch for {label}: {digest.hexdigest()} != {want}")


def channel_for(name, work):
    """Channel file of a release ('stable') or a dated nightly ('nightly-YYYY-MM-DD')."""
    if name.startswith("nightly-"):
        url = f"{dist_base()}/dist/{name.split('-', 1)[1]}/channel-rust-nightly.toml"
    else:
        url = f"{dist_base()}/dist/channel-rust-{name}.toml"
    return download(url, work, f"channel-{name}.toml")


def artifact(channel, component, triple):
    target = channel["pkg"].get(component, {}).get("target", {}).get(triple)
    if not target or not target.get("available", True) or not target.get("xz_url"):
        return None
    return target["xz_url"], target.get("xz_hash", "")


def install_bundle(archive, prefix):
    """A rust dist tarball is a rust-installer bundle: run its own install.sh.

    Unpacking it by hand leaves rustc/, cargo/ and rust-std-*/ as sibling
    directories, which is not the layout rustc and rustup expect (bin/,
    lib/rustlib/<triple>/lib, lib/rustlib/manifest-*). The bundle's installer is
    what rustup itself runs, so it is what produces a valid toolchain directory.
    """
    stage = tempfile.mkdtemp(prefix="bundle-")
    try:
        with tarfile.open(archive) as tar:
            tar.extractall(stage, filter="data")
        tops = [d for d in os.listdir(stage) if os.path.isdir(os.path.join(stage, d))]
        if len(tops) != 1:
            sys.exit(f"unexpected layout in {archive}: {sorted(os.listdir(stage))}")
        bundle = os.path.join(stage, tops[0])
        installer = os.path.join(bundle, "install.sh")
        if not os.path.exists(installer):
            sys.exit(f"{archive} has no install.sh")
        subprocess.run(
            # rust-installer takes --prefix=PATH (equals form) and has no --disable-sudo;
            # --disable-ldconfig keeps it from touching the build host's cache.
            ["sh", installer, f"--prefix={prefix}", "--disable-ldconfig"],
            check=True, stdout=subprocess.DEVNULL,
        )
    finally:
        shutil.rmtree(stage, ignore_errors=True)


def install(channel, component, triple, into, work, label):
    found = artifact(channel, component, triple)
    if not found:
        print(f"  note: {component} for {triple} is not available in this channel")
        return False
    url, want = found
    archive = download(url, work)
    check_hash(archive, want, label)
    install_bundle(archive, into)
    os.remove(archive)
    total = sum(
        os.path.getsize(os.path.join(root, f)) for root, _, fs in os.walk(into) for f in fs
    )
    print(f"  {label:52} {total / 1048576:9.1f} MiB unpacked")
    return True


def rustup_metadata(into, channel_path, installed):
    """Write the bookkeeping rustup reads for a managed toolchain.

    rust-installer names its manifest files differently from what rustup expects to
    find, so `rustup target list --installed` would report "missing manifest" even
    though the toolchain builds correctly. Recording the channel and the installed
    components the way rustup does keeps its own commands honest.
    """
    rustlib = os.path.join(into, "lib", "rustlib")
    os.makedirs(rustlib, exist_ok=True)
    shutil.copyfile(channel_path, os.path.join(rustlib, "multirust-channel-manifest.toml"))
    with open(os.path.join(rustlib, "multirust-config.toml"), "w", encoding="utf-8") as out:
        out.write('config_version = "1"\n')
        for pkg, triple in installed:
            out.write(f"\n[[components]]\npkg = \"{pkg}\"\ntarget = \"{triple}\"\nis_extension = false\n")


def place(rootfs, name, work):
    channel_path = channel_for(name, work)
    with open(channel_path, "rb") as handle:
        channel = tomllib.load(handle)
    version = channel["pkg"]["rustc"]["version"]
    into = os.path.join(rootfs, RUSTUP_HOME.lstrip("/"), "toolchains", f"{name}-{HOST}")
    os.makedirs(into, exist_ok=True)
    print(f"{name}: {version}")
    installed = []
    for component in ("rustc", "cargo"):
        if not install(channel, component, HOST, into, work, f"{component} (host)"):
            sys.exit(f"{component} for {HOST} is required")
        installed.append((component, HOST))
    # Target std belongs to the channel people build with day to day. The pinned
    # nightly exists for -Z build-std (the tier-3 x86_64-win7-windows-gnu target),
    # which compiles std from source and needs rust-src instead of a prebuilt std.
    triples = [HOST]
    if "nightly" not in name:
        triples += targets()
    for triple in triples:
        if install(channel, "rust-std", triple, into, work, f"rust-std {triple}"):
            installed.append(("rust-std", triple))
    if "nightly" in name:
        if install(channel, "rust-src", "*", into, work, "rust-src (-Z build-std)"):
            installed.append(("rust-src", "*"))
    rustup_metadata(into, channel_path, installed)
    # Fail here rather than in the guest: a toolchain directory without its binaries
    # or its host std is not a toolchain, no matter what rustup says later.
    for required in (
        os.path.join(into, "bin", "rustc"),
        os.path.join(into, "bin", "cargo"),
        os.path.join(into, "lib", "rustlib", HOST, "lib"),
    ):
        if not os.path.exists(required):
            sys.exit(f"placed toolchain {name} is missing {required}")
    return version


def record(rootfs):
    """Let rustup itself adopt the toolchains: no download, a few seconds of emulation."""
    if conf("AGENT_RUST_NO_CHROOT"):
        print("AGENT_RUST_NO_CHROOT=1: skipping the rustup step")
        return
    names = [f"{name}-{HOST}" for name in toolchains()]
    # rustup-init only installs the proxy commands; the toolchains are already on disk.
    script = [
        "set -eu",
        f"export RUSTUP_HOME={RUSTUP_HOME} CARGO_HOME={CARGO_HOME} PATH={CARGO_HOME}/bin:$PATH",
        "test -x /usr/bin/rustup-init || { echo 'rustup-init missing: install the rustup package'; exit 1; }",
        "/usr/bin/rustup-init -y --no-modify-path --profile minimal --default-toolchain none",
    ]
    subprocess.run(["chroot", rootfs, "/bin/sh", "-c", "\n".join(script)], check=True)
    # The default is recorded here rather than with `rustup default`, which would treat
    # a directory it cannot match to its own metadata as "not installed" and re-download
    # it. settings.toml is a plain file; the format below is what rustup 1.29 writes.
    settings = os.path.join(rootfs, RUSTUP_HOME.lstrip("/"), "settings.toml")
    if not names:
        return
    with open(settings, "w", encoding="utf-8") as out:
        out.write('version = "12"\n')
        out.write(f'default_toolchain = "{names[0]}"\n')
        out.write('profile = "minimal"\n')
        out.write("\n[overrides]\n")
    verify = [
        "set -eu",
        f"export RUSTUP_HOME={RUSTUP_HOME} CARGO_HOME={CARGO_HOME} PATH={CARGO_HOME}/bin:$PATH",
        "rustup set auto-self-update disable || true",
        # These two prove the placed toolchain is real. The listing commands are
        # informational: rustup reads its own metadata for them, and a difference
        # there must not stop an otherwise working image.
        "rustc --version",
        "cargo --version",
        "rustup toolchain list --verbose || true",
        "rustup target list --installed || echo 'note: rustup cannot list targets for the placed toolchains'",
    ]
    subprocess.run(["chroot", rootfs, "/bin/sh", "-c", "\n".join(verify)], check=True)


def cargo_config(rootfs):
    config = os.path.join(rootfs, CARGO_HOME.lstrip("/"), "config.toml")
    os.makedirs(os.path.dirname(config), exist_ok=True)
    if os.path.exists(config):
        return
    with open(config, "w", encoding="utf-8") as out:
        out.write(
            """# 断网来宾里的交叉链接器：Windows 走 chroot 里的 MinGW-w64，x86_64 Linux 走
# clang + /opt/sysroot-x86_64-linux-*。用法见 docs/CROSS-BUILD.md。
[target.x86_64-pc-windows-gnu]
linker = "/usr/local/bin/x86_64-w64-mingw32-gcc"

[target.x86_64-unknown-linux-musl]
linker = "/usr/local/bin/x86_64-linux-musl-cc"

[target.x86_64-unknown-linux-gnu]
linker = "/usr/local/bin/x86_64-linux-gnu-cc"
"""
        )


def guest_wrappers(rootfs):
    """Wrapper commands in /usr/local/bin, so non-login shells (ssh host cargo ...) work."""
    bindir = os.path.join(rootfs, "usr/local/bin")
    os.makedirs(bindir, exist_ok=True)
    for shim in ("rustup", "cargo", "rustc", "rustfmt", "cargo-fmt", "cargo-clippy"):
        # rustup-init runs inside the rootfs and links its shims to /usr/bin/rustup-init
        # — a path that only resolves inside the guest. From the build host the link is
        # dangling, so lexists is the right test: the shim is there, its target is just
        # not visible from here.
        if not os.path.lexists(os.path.join(rootfs, CARGO_HOME.lstrip("/"), "bin", shim)):
            continue
        path = os.path.join(bindir, shim)
        with open(path, "w", encoding="utf-8") as out:
            out.write(
                "#!/bin/sh\n"
                "# SPDX-License-Identifier: GPL-3.0-only\n"
                f"export RUSTUP_HOME=${{RUSTUP_HOME:-{RUSTUP_HOME}}}\n"
                f"export CARGO_HOME=${{CARGO_HOME:-{CARGO_HOME}}}\n"
                f'exec {CARGO_HOME}/bin/{shim} "$@"\n'
            )
        os.chmod(path, 0o755)


def audit(rootfs, versions):
    lines = ["preseeded on the build host by image/preseed-rustup.py"]
    for name, version in versions.items():
        triple = f"{name}-{HOST}"
        path = os.path.join(rootfs, RUSTUP_HOME.lstrip("/"), "toolchains", triple)
        total = sum(
            os.path.getsize(os.path.join(root, f)) for root, _, fs in os.walk(path) for f in fs
        )
        rustlib = os.path.join(path, "lib", "rustlib")
        stds = sorted(
            d for d in os.listdir(rustlib) if os.path.isdir(os.path.join(rustlib, d, "lib"))
        ) if os.path.isdir(rustlib) else []
        lines.append(f"toolchain {triple} version={version} bytes={total}")
        lines += [f"  target std {s}" for s in stds]
        if os.path.isdir(os.path.join(rustlib, "src", "rust")):
            lines.append("  component rust-src (allows -Z build-std)")
    with open(os.path.join(rootfs, "etc/agent-rust-toolchains.txt"), "w", encoding="utf-8") as out:
        out.write("\n".join(lines) + "\n")
    print("\n".join(lines))


def main():
    if len(sys.argv) != 2:
        sys.exit("usage: preseed-rustup.py ROOTFS")
    rootfs = sys.argv[1]
    if not os.path.exists(os.path.join(rootfs, "etc/apk/arch")):
        sys.exit(f"{rootfs} is not an Alpine rootfs")
    if os.path.isdir(os.path.join(rootfs, RUSTUP_HOME.lstrip("/"))):
        sys.exit(f"{RUSTUP_HOME} already exists in the rootfs — refusing to mix toolchains")
    versions = {}
    with tempfile.TemporaryDirectory(prefix="agent-vm-rust-") as work:
        for name in toolchains():
            versions[name] = place(rootfs, name, work)
        record(rootfs)
    cargo_config(rootfs)
    guest_wrappers(rootfs)
    audit(rootfs, versions)


if __name__ == "__main__":
    main()
