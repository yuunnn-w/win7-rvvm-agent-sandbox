#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
set -eu
ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
FIRMWARE=${1:?usage: sh scripts/build-linux.sh /absolute/path/to/fw_payload.bin}
[ -f "$ROOT/build/rvvm-linux/librvvm_static.a" ] || sh "$ROOT/scripts/build-rvvm.sh" linux
export RVVM_DIR=${RVVM_DIR:-"$ROOT/build/rvvm-src"}
export RVVM_LIB_DIR="$ROOT/build/rvvm-linux"
export AGENT_VM_FIRMWARE="$FIRMWARE"
export LIBSSH2_LIB_DIR=${LIBSSH2_LIB_DIR:-$(pkg-config --variable=libdir libssh2)}
export LIBSSH2_DEPS=${LIBSSH2_DEPS:-'ssl crypto z gpg-error dl pthread'}
mkdir -p "$ROOT/dist"
cd "$ROOT"
cargo build --release --all-features
cp target/release/agent-vm dist/agent-vm-linux
sha256sum dist/agent-vm-linux > dist/agent-vm-linux.sha256
printf 'Built Linux development binary; this is not the Win7 deliverable.\n'
