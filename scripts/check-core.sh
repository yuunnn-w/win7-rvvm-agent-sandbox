#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
set -eu
ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$ROOT"
git diff --check
cargo fmt --check
cargo clippy --no-default-features --all-targets -- -D warnings
cargo test --no-default-features -- --test-threads=1
python3 -m py_compile guest/agent-control
python3 tests/test_guest.py -v
find scripts image -name '*.sh' -type f -exec sh -n {} +
sh -n guest/agent-growdisk guest/agent-growdisk-openrc guest/agent-control-openrc guest/agent-firstboot guest/agent-fstrim
