#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-only
"""Resolve the image manifests against the sources the build actually uses.

- agent-dev-packages.txt against a live Alpine riscv64 repository index. A stale name
  (Alpine versions clang, LLVM and PHP in package names) otherwise fails at template build
  time, which happens inside a disposable riscv64 guest.
- agent-npm-packages.txt against the npm registry the build installs from. Those entries pin
  an exact version, so this also catches a version that no longer exists.

Run it before building: python3 image/check-packages.py  (exit 1 prints every unresolved entry)
"""
import argparse
import json
import os
import sys
import tarfile
import tempfile
import urllib.error
import urllib.request

MAJOR = "v3.24"
BASE = f"https://dl-cdn.alpinelinux.org/alpine/{MAJOR}"
REPOS = ("main", "community")
# Same default as image/provision-agent-dev.sh; override with AGENT_NPM_REGISTRY to check another.
NPM_REGISTRY = os.environ.get("AGENT_NPM_REGISTRY", "https://registry.npmmirror.com")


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


def entries(path):
    found = []
    with open(path, encoding="utf-8") as handle:
        for line in handle:
            entry = line.split("#")[0].strip()
            if entry:
                found.append(entry)
    return found


def check_apk(args):
    wanted = entries(args.list)
    available = names([download(component, args.cache) for component in REPOS])
    missing = [name for name in wanted if name not in available]
    print(f"checked {len(wanted)} package names against {MAJOR} riscv64 main+community")
    for name in missing:
        print(f"unresolved: {name}", file=sys.stderr)
    return len(missing)


def check_npm(args):
    if not os.path.exists(args.npm_list):
        print(f"no npm manifest at {args.npm_list}; skipped")
        return 0
    wanted = entries(args.npm_list)
    missing = []
    for spec in wanted:
        name, _, version = spec.partition("@")
        if not version:
            print(f"unresolved: {spec} (must be name@version)", file=sys.stderr)
            missing.append(spec)
            continue
        url = f"{NPM_REGISTRY}/{name.replace('/', '%2F')}/{version}"
        request = urllib.request.Request(url, headers={"User-Agent": "agent-vm-image-check"})
        try:
            with urllib.request.urlopen(request, timeout=30) as response:
                manifest = json.loads(response.read())
            if manifest.get("version") != version or manifest.get("name") != name:
                print(f"unresolved: {spec} (registry answered {manifest.get('name')}@{manifest.get('version')})",
                      file=sys.stderr)
                missing.append(spec)
        except (urllib.error.HTTPError, urllib.error.URLError, ValueError) as error:
            print(f"unresolved: {spec} ({error})", file=sys.stderr)
            missing.append(spec)
    print(f"checked {len(wanted)} npm specs against {NPM_REGISTRY}")
    return len(missing)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--list", default=os.path.join(os.path.dirname(__file__), "agent-dev-packages.txt"))
    parser.add_argument("--cache", default=os.path.join(tempfile.gettempdir(), "agent-vm-apkindex"))
    parser.add_argument(
        "--npm-list",
        default=os.path.join(os.path.dirname(__file__), "agent-npm-packages.txt"),
    )
    parser.add_argument("--skip-npm", action="store_true")
    args = parser.parse_args()

    problems = check_apk(args)
    if not args.skip_npm:
        problems += check_npm(args)
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
