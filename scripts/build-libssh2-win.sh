#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
set -eu
ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
LLVM_MINGW=${LLVM_MINGW:?Set LLVM_MINGW to llvm-mingw 20261117 MSVCRT}
LIBSSH2_COMMIT=dd1546700d0ed8ff7138bc1ccc288286fb3ab2b4
LIBSSH2_SHA=67d20d434055faef76439c6829ab253c892fcdd68d9a9c86cf5824bd8366e6eb
MBED_VERSION=3.6.8
MBED_SHA=bc54b818e87f49c0b3281dd85d24adaede0e63b4e822e3fbd49c005a38b9595b
DEPS=${AGENT_DEPS_DIR:-"$ROOT/build/deps"}
LIBSSH2_ARCHIVE="$DEPS/libssh2-$LIBSSH2_COMMIT.tar.gz"
MBED_ARCHIVE="$DEPS/mbedtls-$MBED_VERSION.tar.bz2"
mkdir -p "$DEPS"
if [ ! -f "$MBED_ARCHIVE" ]; then
    curl --http1.1 --retry 3 --connect-timeout 20 -fL \
      "https://github.com/Mbed-TLS/mbedtls/releases/download/mbedtls-$MBED_VERSION/mbedtls-$MBED_VERSION.tar.bz2" -o "$MBED_ARCHIVE.tmp"
    mv "$MBED_ARCHIVE.tmp" "$MBED_ARCHIVE"
fi
if [ ! -f "$LIBSSH2_ARCHIVE" ]; then
    curl --http1.1 --retry 3 --connect-timeout 20 -fL \
      "https://codeload.github.com/libssh2/libssh2/tar.gz/$LIBSSH2_COMMIT" -o "$LIBSSH2_ARCHIVE.tmp"
    mv "$LIBSSH2_ARCHIVE.tmp" "$LIBSSH2_ARCHIVE"
fi
printf '%s  %s\n' "$MBED_SHA" "$MBED_ARCHIVE" | sha256sum -c -
printf '%s  %s\n' "$LIBSSH2_SHA" "$LIBSSH2_ARCHIVE" | sha256sum -c -
MBED_SRC="$ROOT/build/mbedtls-src"
MBED_OUT="$ROOT/build/mbedtls-win"
rm -rf "$MBED_SRC" "$ROOT/build/mbedtls-win-build"
mkdir -p "$MBED_SRC"
tar -xjf "$MBED_ARCHIVE" --strip-components=1 -C "$MBED_SRC"
cmake -S "$MBED_SRC" -B "$ROOT/build/mbedtls-win-build" -G Ninja \
  -DCMAKE_SYSTEM_NAME=Windows -DCMAKE_C_COMPILER="$LLVM_MINGW/bin/x86_64-w64-mingw32-gcc" \
  -DCMAKE_AR="$LLVM_MINGW/bin/llvm-ar" -DCMAKE_RANLIB="$LLVM_MINGW/bin/llvm-ranlib" \
  -DENABLE_PROGRAMS=OFF -DENABLE_TESTING=OFF -DGEN_FILES=OFF \
  -DUSE_STATIC_MBEDTLS_LIBRARY=ON -DUSE_SHARED_MBEDTLS_LIBRARY=OFF \
  -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX="$MBED_OUT"
cmake --build "$ROOT/build/mbedtls-win-build" -j "${JOBS:-2}"
cmake --install "$ROOT/build/mbedtls-win-build"
LIBSSH2_SRC="$ROOT/build/libssh2-src"
OUT="$ROOT/build/libssh2-win"
rm -rf "$LIBSSH2_SRC" "$ROOT/build/libssh2-win-build"
mkdir -p "$LIBSSH2_SRC"
tar -xzf "$LIBSSH2_ARCHIVE" --strip-components=1 -C "$LIBSSH2_SRC"
cmake -S "$LIBSSH2_SRC" -B "$ROOT/build/libssh2-win-build" -G Ninja \
  -DCMAKE_SYSTEM_NAME=Windows -DCMAKE_C_COMPILER="$LLVM_MINGW/bin/x86_64-w64-mingw32-gcc" \
  -DCMAKE_AR="$LLVM_MINGW/bin/llvm-ar" -DCMAKE_RANLIB="$LLVM_MINGW/bin/llvm-ranlib" \
  -DCRYPTO_BACKEND=mbedTLS -DMBEDTLS_INCLUDE_DIR="$MBED_OUT/include" \
  -DMBEDCRYPTO_LIBRARY="$MBED_OUT/lib/libmbedcrypto.a" -DMBEDTLS_USE_STATIC_LIBS=ON \
  -DBUILD_SHARED_LIBS=OFF -DBUILD_EXAMPLES=OFF -DBUILD_TESTING=OFF \
  -DENABLE_ZLIB_COMPRESSION=OFF -DENABLE_DEBUG_LOGGING=OFF \
  -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX="$OUT"
cmake --build "$ROOT/build/libssh2-win-build" -j "${JOBS:-2}"
cmake --install "$ROOT/build/libssh2-win-build"
cp "$MBED_OUT/lib/libmbedcrypto.a" "$MBED_OUT/lib/libeverest.a" "$MBED_OUT/lib/libp256m.a" "$OUT/lib/"
printf 'LIBSSH2_LIB_DIR=%s\nLIBSSH2_DEPS=mbedcrypto everest p256m ws2_32 bcrypt crypt32\n' "$OUT/lib"
