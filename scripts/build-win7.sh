#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
set -eu
ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
FIRMWARE=${1:?usage: sh scripts/build-win7.sh /absolute/path/to/fw_payload.bin}
FIRMWARE_SHA=${AGENT_VM_FIRMWARE_SHA256:-8699fda87c2f7dd56f8e1261219b4889c5ee699906a76f5c82414685c6471d02}
printf '%s  %s\n' "$FIRMWARE_SHA" "$FIRMWARE" | sha256sum -c -
LLVM_MINGW=${LLVM_MINGW:?Set LLVM_MINGW to llvm-mingw 20261117 MSVCRT}
[ -f "$ROOT/build/rvvm-windows/librvvm_static.a" ] || sh "$ROOT/scripts/build-rvvm.sh" windows
COMPAT="$ROOT/build/llvm-win7-compat"
mkdir -p "$COMPAT" "$ROOT/dist"
cp "$LLVM_MINGW/lib/clang/23/lib/windows/libclang_rt.builtins-x86_64.a" "$COMPAT/libgcc.a"
cp "$LLVM_MINGW/x86_64-w64-mingw32/lib/libunwind.a" "$COMPAT/libgcc_eh.a"
export PATH="$LLVM_MINGW/bin:$PATH"
export CARGO_TARGET_X86_64_WIN7_WINDOWS_GNU_LINKER="$LLVM_MINGW/bin/x86_64-w64-mingw32-gcc"
export CC="$LLVM_MINGW/bin/x86_64-w64-mingw32-gcc"
export AR="$LLVM_MINGW/bin/llvm-ar"
export RVVM_DIR=${RVVM_DIR:-"$ROOT/build/rvvm-src"}
export RVVM_LIB_DIR="$ROOT/build/rvvm-windows"
export AGENT_VM_FIRMWARE="$FIRMWARE"
export RUSTFLAGS="-L native=$COMPAT -C target-cpu=x86-64 ${RUSTFLAGS:-}"
cd "$ROOT"
cargo build --release --all-features --target x86_64-win7-windows-gnu -Z build-std=std,panic_abort
TARGET_DIR=${CARGO_TARGET_DIR:-"$ROOT/target"}
cp "$TARGET_DIR/x86_64-win7-windows-gnu/release/agent-vm.exe" dist/agent-vm.exe
"$LLVM_MINGW/bin/llvm-objdump" -p dist/agent-vm.exe > dist/agent-vm.imports.txt
sha256sum dist/agent-vm.exe > dist/agent-vm.sha256
if grep -E 'WaitOnAddress|WakeByAddressSingle|WakeByAddressAll|ProcessPrng|GetSystemTimePreciseAsFileTime|GetTempPath2W|SetProcessDpiAwarenessContext|CreatePseudoConsole|SetThreadDescription|GetSystemPowerInformation|CreateWaitableTimerExW?' dist/agent-vm.imports.txt; then
    echo 'Win8+ API import detected' >&2; exit 1
fi
printf 'Built %s\n' "$ROOT/dist/agent-vm.exe"
