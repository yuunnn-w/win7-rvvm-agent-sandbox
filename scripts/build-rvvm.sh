#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
set -eu
ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
PLATFORM=${1:-linux}
COMMIT=abb3ace2cd5a8ed7be00394212551abd630745e1
ARCHIVE_SHA=edcfecc27461ee1caf5058802939cdabc8d50e4d45438532631b67098509bbd4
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
   [ "$(cat "$SRC/.agent-rvvm-revision")" != "transparent-v2" ]; then
    rm -rf "$SRC"
    mkdir -p "$SRC"
    tar -xzf "$ARCHIVE" --strip-components=1 -C "$SRC"
    printf '%s\n' "$COMMIT" > "$SRC/.agent-rvvm-commit"
    printf '%s\n' "transparent-v2" > "$SRC/.agent-rvvm-revision"
fi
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
