#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-only
"""Resolve image/agent-dev-packages.txt against a live Alpine riscv64 repository index.

A stale name (Alpine versions clang, LLVM and PHP in package names) otherwise fails
at template build time, which happens inside a disposable riscv64 guest.
"""
import argparse
import os
import sys
import tarfile
import tempfile
import urllib.request

MAJOR = "v3.24"
BASE = f"https://dl-cdn.alpinelinux.org/alpine/{MAJOR}"
REPOS = ("main", "community")


def download(component, cache):
    os.makedirs(cache, exist_ok=True)
    path = os.path.join(cache, f"APKINDEX.{component}")
    if not os.path.exists(path):
        with tempfile.NamedTemporaryFile(dir=cache, delete=False) as tmp:
            urllib.request.urlretrieve(f"{BASE}/{component}/riscv64/APKINDEX.tar.gz", tmp.name)
            with tarfile.open(tmp.name) as tar:
                data = tar.extractfile("APKINDEX").read()
        with open(path, "wb") as handle:
            handle.write(data)
        os.unlink(tmp.name)
    return path


def names(paths):
    found = set()
    for path in paths:
        with open(path, encoding="utf-8", errors="replace") as handle:
            for line in handle:
                if line.startswith("P:"):
                    found.add(line[2:].strip())
                elif line.startswith("p:"):
                    for token in line[2:].split():
                        found.add(token.split("=")[0].lstrip("!"))
    return found


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--list", default=os.path.join(os.path.dirname(__file__), "agent-dev-packages.txt"))
    parser.add_argument("--cache", default=os.path.join(tempfile.gettempdir(), "agent-vm-apkindex"))
    args = parser.parse_args()

    wanted = []
    with open(args.list, encoding="utf-8") as handle:
        for line in handle:
            entry = line.split("#")[0].strip()
            if entry:
                wanted.append(entry)
    available = names([download(component, args.cache) for component in REPOS])
    missing = [name for name in wanted if name not in available]
    print(f"checked {len(wanted)} package names against {MAJOR} riscv64 main+community")
    for name in missing:
        print(f"unresolved: {name}", file=sys.stderr)
    return 1 if missing else 0


if __name__ == "__main__":
    sys.exit(main())
