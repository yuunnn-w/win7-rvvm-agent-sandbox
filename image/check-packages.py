#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-only
"""Resolve the image manifests against the sources the build actually uses.

- agent-dev-packages.txt against a live Alpine riscv64 repository index. A stale name
  (Alpine versions clang, LLVM and PHP in package names) otherwise fails at template build
  time, which happens inside a disposable riscv64 guest.
- agent-npm-packages.txt and agent-npm-offline.txt against the npm registry the build installs
  from. Those entries pin an exact version, so this also catches a version that no longer exists.

Run it before building: python3 image/check-packages.py  (exit 1 prints every unresolved entry)
"""
import argparse
import os
import sys
import tarfile
import tempfile
import time
import urllib.error
import urllib.request

MAJOR = "v3.24"
BASE = f"https://dl-cdn.alpinelinux.org/alpine/{MAJOR}"
REPOS = ("main", "community")
# Same default as image/provision-agent-dev.sh (npm's own registry); override with
# AGENT_NPM_REGISTRY when the build is pointed at a mirror.
NPM_REGISTRY = os.environ.get("AGENT_NPM_REGISTRY", "https://registry.npmjs.org")
HERE = os.path.dirname(__file__)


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


def fetch_fail_reason(url):
    """HEAD the URL; return None when it exists, otherwise why it could not be confirmed.

    A transport hiccup (a proxy closing the TLS connection) is retried, because it must not be
    reported as a missing package — only a 404 from the registry means the version is gone.
    """
    request = urllib.request.Request(url, method="HEAD", headers={"User-Agent": "agent-vm-image-check"})
    last = None
    for attempt in (1, 2, 3):
        try:
            with urllib.request.urlopen(request, timeout=30):
                return None
        except urllib.error.HTTPError as error:
            return f"HTTP {error.code}"
        except (urllib.error.URLError, OSError) as error:
            last = error
            time.sleep(2 * attempt)
    return f"{last} (after 3 attempts)"


def check_npm(path):
    if not os.path.exists(path):
        print(f"no npm manifest at {path}; skipped")
        return 0
    wanted = entries(path)
    missing = []
    for spec in wanted:
        # rpartition, because scoped names start with "@": "@mui/material@9.6.0" must split at the
        # last one. A version always begins with a digit, which is what makes a bad line detectable.
        name, _, version = spec.rpartition("@")
        if not name or not version[:1].isdigit():
            print(f"unresolved: {spec} (must be name@version)", file=sys.stderr)
            missing.append(spec)
            continue
        url = f"{NPM_REGISTRY}/{name}/-/{name.split('/')[-1]}-{version}.tgz"
        # The tarball URL is exact per version and cheap to HEAD. Scoped names keep the literal
        # slash here (that is the form the registry publishes in dist.tarball).
        reason = fetch_fail_reason(url)
        if reason:
            print(f"unresolved: {spec} ({reason})", file=sys.stderr)
            missing.append(spec)
    print(f"checked {len(wanted)} npm specs from {os.path.basename(path)} against {NPM_REGISTRY}")
    return len(missing)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--list", default=os.path.join(HERE, "agent-dev-packages.txt"))
    parser.add_argument("--cache", default=os.path.join(tempfile.gettempdir(), "agent-vm-apkindex"))
    parser.add_argument("--npm-list", default=os.path.join(HERE, "agent-npm-packages.txt"))
    parser.add_argument("--npm-offline-list", default=os.path.join(HERE, "agent-npm-offline.txt"))
    parser.add_argument("--skip-npm", action="store_true")
    args = parser.parse_args()

    problems = check_apk(args)
    if not args.skip_npm:
        for manifest in (args.npm_list, args.npm_offline_list):
            problems += check_npm(manifest)
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
