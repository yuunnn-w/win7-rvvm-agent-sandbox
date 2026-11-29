#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
set -eu
ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$ROOT"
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
git diff --check
# Stale Alpine names only fail when the template is built inside a riscv64 guest.
"$PYTHON" image/check-packages.py
cargo fmt --check
cargo clippy --no-default-features --all-targets -- -D warnings
cargo test --no-default-features -- --test-threads=1
"$PYTHON" -m py_compile guest/agent-control image/check-packages.py image/preseed-rustup.py
"$PYTHON" tests/test_guest.py -v
find scripts image -name '*.sh' -type f -exec sh -n {} +
sh -n guest/agent-growdisk guest/agent-growdisk-openrc guest/agent-control-openrc guest/agent-firstboot guest/agent-fstrim guest/win7-check guest/agent-cross guest/agent-chroot-prepare guest/chroot-tool
