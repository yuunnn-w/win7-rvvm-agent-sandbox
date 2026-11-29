#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
set -eu
ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$ROOT"
git diff --check
cargo fmt --check
cargo clippy --no-default-features -- -D warnings
cargo test --no-default-features
python3 -m py_compile guest/agent-task
# Verify that the RVVM patch applies cleanly to the pinned source archive.
if [ -d build/rvvm-src ]; then
    grep -q 'TAP_EGRESS_ISOLATED' build/rvvm-src/src/devices/tap_api.h
    grep -q 'ts->inbound' build/rvvm-src/src/devices/tap_user.c
fi
