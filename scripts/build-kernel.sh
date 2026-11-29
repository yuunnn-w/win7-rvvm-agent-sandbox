#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
set -eu
ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
VERSION=6.18.62
SHA=490a7aedf1b355c565d3a6c05333ccccb5da82064eca46b590448a7099d7d651
DEPS=${AGENT_DEPS_DIR:-"$ROOT/build/deps"}
ARCHIVE="$DEPS/linux-$VERSION.tar.xz"
SRC=${LINUX_SRC:-"$ROOT/build/linux-$VERSION-src"}
OUT=${LINUX_BUILD_DIR:-"$ROOT/build/linux-$VERSION"}
mkdir -p "$DEPS"
if [ ! -f "$ARCHIVE" ]; then
    curl --http1.1 --retry 3 --connect-timeout 20 -fL \
      "https://cdn.kernel.org/pub/linux/kernel/v6.x/linux-$VERSION.tar.xz" -o "$ARCHIVE.tmp"
    mv "$ARCHIVE.tmp" "$ARCHIVE"
fi
printf '%s  %s\n' "$SHA" "$ARCHIVE" | sha256sum -c -
if [ ! -d "$SRC" ]; then
    mkdir -p "$SRC"
    tar -xJf "$ARCHIVE" --strip-components=1 -C "$SRC"
fi
make -C "$SRC" ARCH=riscv CROSS_COMPILE=riscv64-linux-gnu- O="$OUT" defconfig
"$SRC/scripts/config" --file "$OUT/.config" \
  --set-val BLK_DEV_NVME y --set-val NVME_CORE y --set-val DEVTMPFS_MOUNT y \
  --set-val CGROUP_PIDS y --set-val CGROUP_FREEZER y --set-val CGROUP_DEVICE y \
  --set-val BLK_DEV_LOOP y --set-val FUSE_FS y --set-val OVERLAY_FS y \
  --set-val SECCOMP y --set-val SECCOMP_FILTER y --set-val USER_NS y \
  --disable RISCV_ISA_V --disable RISCV_ISA_V_DEFAULT_ENABLE
make -C "$SRC" ARCH=riscv CROSS_COMPILE=riscv64-linux-gnu- O="$OUT" olddefconfig
KBUILD_BUILD_USER=builder KBUILD_BUILD_HOST=offline SOURCE_DATE_EPOCH=${SOURCE_DATE_EPOCH:-0} \
  make -C "$SRC" -j"${JOBS:-2}" ARCH=riscv CROSS_COMPILE=riscv64-linux-gnu- O="$OUT" Image
cp "$OUT/.config" "$OUT/linux-$VERSION.config"
printf 'Kernel: %s\nFull config: %s\n' "$OUT/arch/riscv/boot/Image" "$OUT/linux-$VERSION.config"
