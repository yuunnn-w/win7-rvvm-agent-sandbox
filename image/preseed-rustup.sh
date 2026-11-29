#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
# 在联网的构建机上，把 Rust 工具链预置进 rootfs（chroot 或真实构建来宾内运行）。
# 目标机器完全断网，所以 stable/nightly、rust-src 与交叉目标的 std 必须在这里装好。
#
#   chroot ROOTFS /tmp/preseed-rustup.sh
#
# 环境变量：
#   AGENT_RUST_STABLE   默认 stable（当前解析到的最新稳定版）
#   AGENT_RUST_NIGHTLY  默认 nightly-2026-11-28，与 scripts/build-win7.sh 一致
#   AGENT_RUST_TARGETS  空格分隔；默认 Windows(3) + x86_64 Linux(2)
#   RUSTUP_DIST_SERVER / RUSTUP_UPDATE_ROOT  可指向国内镜像（rsproxy.cn 等）
set -eu
export RUSTUP_HOME=${RUSTUP_HOME:-/opt/rustup}
export CARGO_HOME=${CARGO_HOME:-/opt/cargo}
export PATH="$CARGO_HOME/bin:$PATH"
export RUSTUP_DIST_SERVER=${RUSTUP_DIST_SERVER:-https://static.rust-lang.org}
export RUSTUP_UPDATE_ROOT=${RUSTUP_UPDATE_ROOT:-https://static.rust-lang.org/rustup}
STABLE=${AGENT_RUST_STABLE:-stable}
NIGHTLY=${AGENT_RUST_NIGHTLY:-nightly-2026-11-28}
TARGETS=${AGENT_RUST_TARGETS:-"x86_64-pc-windows-gnu x86_64-pc-windows-gnullvm x86_64-unknown-linux-musl x86_64-unknown-linux-gnu"}
ARCH=$(uname -m)
[ "$ARCH" = riscv64 ] || echo "warning: running on $ARCH, the image is riscv64" >&2
# Alpine 的 rustup 包只装 rustup-init（引导程序），没有 `rustup` 命令本身。
# 先用它把 rustup 与各 shim 装进 CARGO_HOME，后面的操作用同一个入口。
RUSTUP=$(command -v rustup 2>/dev/null || true)
if [ -z "$RUSTUP" ] && [ -x /usr/bin/rustup-init ]; then
    /usr/bin/rustup-init -y --no-modify-path --profile minimal --default-toolchain none
    RUSTUP=$CARGO_HOME/bin/rustup
fi
[ -x "$RUSTUP" ] || { echo "no rustup (or /usr/bin/rustup-init) in the image: install the rustup package" >&2; exit 1; }

"$RUSTUP" set auto-self-update disable || true
"$RUSTUP" toolchain install "$STABLE" --profile minimal
"$RUSTUP" toolchain install "$NIGHTLY" --profile minimal --component rust-src
for target in $TARGETS; do
    # windows 的 *-win7-windows-gnu 是 tier 3 目标，只能用 nightly + -Z build-std，
    # 不需要预下载 std；其余目标用预编译 std。
    rustup target add "$target" --toolchain "$STABLE" ||
        echo "note: $target unavailable for $STABLE" >&2
    rustup target add "$target" --toolchain "$NIGHTLY" ||
        echo "note: $target unavailable for $NIGHTLY" >&2
done
# 来宾里的 C 交叉链来自 chroot（MinGW）与 clang sysroot（x86_64 Linux）。
mkdir -p "$CARGO_HOME"
test -f "$CARGO_HOME/config.toml" || cat > "$CARGO_HOME/config.toml" <<'CFG'
# 断网来宾里的交叉链接器：Windows 走 chroot 的 MinGW-w64，x86_64 Linux 走
# clang + /opt/sysroot-x86_64-linux-*。见 docs/WIN7-COMPAT.md 与 docs/BUILD.md。
[target.x86_64-pc-windows-gnu]
linker = "/usr/local/bin/x86_64-w64-mingw32-gcc"

[target.x86_64-pc-windows-gnullvm]
# COFF/MinGW-ABI 但不依赖 mingw 的运行时：用工具链自带的 rust-lld 自包含链接。
rustflags = ["-C", "linker=rust-lld", "-C", "linker-flavor=ld.lld", "-C", "link-self-contained=+linker"]

[target.x86_64-unknown-linux-musl]
linker = "/usr/local/bin/x86_64-linux-musl-cc"

[target.x86_64-unknown-linux-gnu]
linker = "/usr/local/bin/x86_64-linux-gnu-cc"
CFG
rustup default "$STABLE"

# 默认 shell 里 rustup 管理的工具链优先；/usr/bin 下发行版自带的 rust 作为后备。
for shim in rustup cargo rustc rustfmt cargo-fmt cargo-clippy; do
    [ -x "$CARGO_HOME/bin/$shim" ] || continue
    cat > "/usr/local/bin/$shim" <<WRAP
#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
export RUSTUP_HOME=\${RUSTUP_HOME:-$RUSTUP_HOME}
export CARGO_HOME=\${CARGO_HOME:-$CARGO_HOME}
exec "$CARGO_HOME/bin/$shim" "\$@"
WRAP
    chmod 755 "/usr/local/bin/$shim"
done
{
    printf 'preseeded %s\n' "$(date -u 2>/dev/null || echo unknown)"
    rustup toolchain list --verbose
    for toolchain in "$STABLE" "$NIGHTLY"; do
        printf 'toolchain %s: ' "$toolchain"
        rustup run "$toolchain" rustc --version
        rustup component list --toolchain "$toolchain" --installed 2>/dev/null | sed 's/^/  component /'
        rustup target list --installed --toolchain "$toolchain" | sed 's/^/  target /'
    done
} > /etc/agent-rust-toolchains.txt
cat /etc/agent-rust-toolchains.txt
printf 'Rust toolchains preseeded into %s and %s\n' "$RUSTUP_HOME" "$CARGO_HOME"
