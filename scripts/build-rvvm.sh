#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
set -eu
ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
PLATFORM=${1:-linux}
COMMIT=0056633b9a759ec833bf4f957258f202ed5daf1f
ARCHIVE_SHA=5e6fe3ecea9402d8c53ff3d56e78053269075f9f0ca85409bbb040d007187bee
DEPS=${AGENT_DEPS_DIR:-"$ROOT/build/deps"}
ARCHIVE="$DEPS/rvvm-$COMMIT.tar.gz"
SRC=${RVVM_DIR:-"$ROOT/build/rvvm-src"}
OUT="$ROOT/build/rvvm-$PLATFORM"
mkdir -p "$DEPS"
if [ ! -f "$ARCHIVE" ]; then
    curl --http1.1 --retry 3 --connect-timeout 20 --max-time 300 -fL \
      "https://codeload.github.com/LekKit/RVVM/tar.gz/$COMMIT" -o "$ARCHIVE.tmp"
    mv "$ARCHIVE.tmp" "$ARCHIVE"
fi
printf '%s  %s\n' "$ARCHIVE_SHA" "$ARCHIVE" | sha256sum -c -
if [ ! -f "$SRC/.agent-rvvm-commit" ] || [ ! -f "$SRC/.agent-rvvm-revision" ] || \
   [ "$(cat "$SRC/.agent-rvvm-commit")" != "$COMMIT" ] || \
   [ "$(cat "$SRC/.agent-rvvm-revision")" != "transparent-v3" ]; then
    rm -rf "$SRC"
    mkdir -p "$SRC"
    tar -xzf "$ARCHIVE" --strip-components=1 -C "$SRC"
    printf '%s\n' "$COMMIT" > "$SRC/.agent-rvvm-commit"
    printf '%s\n' "transparent-v3" > "$SRC/.agent-rvvm-revision"
fi
# Upstream bug in src/util/utils.h (utf8_decode_code_point): the 3-byte branch masks the
# second byte with 0x1F instead of 0x3F, and the 4-byte branch masks the third byte with
# 0x1F instead of 0x3F. Characters whose continuation byte has bit 0x20 set (e.g. 交
# U+4EA4 = E4 BA A4) decode to a different code point, so utf8_to_utf16() turns the path
# into one that does not exist and rvopen() fails with ERROR_PATH_NOT_FOUND (3) — the
# host cannot open its own serial log or disk under such a directory. Patch applied on
# every run (idempotent) so the pinned tarball stays verifiable; drop it when upstream fixes.
python3 - "$SRC/src/util/utils.h" <<'PY'
import sys

path = sys.argv[1]
text = open(path, encoding="utf-8").read()
# utf8_decode_code_point masks two continuation bytes with 0x1F instead of 0x3F:
# the second byte of a 3-byte sequence and the third byte of a 4-byte sequence.
fixed = text.replace("(str_u8[1] & 0x1FUL)", "(str_u8[1] & 0x3FUL)")
fixed = fixed.replace("(str_u8[2] & 0x1FUL)", "(str_u8[2] & 0x3FUL)")
if fixed != text:
    open(path, "w", encoding="utf-8").write(fixed)
if "str_u8[1] & 0x1FUL" in fixed or "str_u8[2] & 0x1FUL" in fixed:
    sys.exit("rvvm utf8 decoder patch did not apply cleanly")
PY
case "$PLATFORM" in
    linux)
        CC=${CC:-cc}; AR=${AR:-ar}; RANLIB=${RANLIB:-ranlib} ;;
    windows)
        LLVM_MINGW=${LLVM_MINGW:?Set LLVM_MINGW to the pinned llvm-mingw root}
        CC=$LLVM_MINGW/bin/x86_64-w64-mingw32-gcc
        AR=$LLVM_MINGW/bin/llvm-ar
        RANLIB=$LLVM_MINGW/bin/llvm-ranlib ;;
    *) echo "usage: sh scripts/build-rvvm.sh [linux|windows]" >&2; exit 2 ;;
esac
rm -rf "$OUT"
# RVVM's recursive object list omits sources used only by the shared target
# when only a static library is requested. Build the shared object list too.
make -C "$SRC" -j"${JOBS:-2}" CC="$CC" AR="$AR" RANLIB="$RANLIB" \
  USE_LTO=0 USE_GUI=0 USE_NET=1 USE_GDBSTUB=0 USE_JNI=0 USE_VFIO=0 \
  USE_LIB=1 USE_LIB_STATIC=1 USE_LIB_SHARING=0 BUILDDIR="$OUT" lib
[ -f "$OUT/librvvm_static.a" ]
"$AR" t "$OUT/librvvm_static.a" | grep -q 'elf_load'
printf 'RVVM_DIR=%s\nRVVM_LIB_DIR=%s\n' "$SRC" "$OUT"
