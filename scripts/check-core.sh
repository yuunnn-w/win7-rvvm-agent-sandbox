#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
set -eu
ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$ROOT"
git diff --check
cargo fmt --check
cargo clippy --no-default-features --all-targets -- -D warnings
cargo test --no-default-features -- --test-threads=1
# Windows resolves python3 to a Store stub that only reports exit 49, so probe
# for an interpreter that actually runs.
PYTHON=
for candidate in python3 python; do
    if command -v "$candidate" >/dev/null 2>&1 && "$candidate" -c 'pass' >/dev/null 2>&1; then
        PYTHON=$candidate
        break
    fi
done
if [ -z "$PYTHON" ]; then
    echo "no usable Python 3 interpreter found (tried python3, python)" >&2
    exit 1
fi
"$PYTHON" -m py_compile guest/agent-control
"$PYTHON" tests/test_guest.py -v
find scripts image -name '*.sh' -type f -exec sh -n {} +
sh -n guest/agent-growdisk guest/agent-growdisk-openrc guest/agent-control-openrc guest/agent-firstboot guest/agent-fstrim
