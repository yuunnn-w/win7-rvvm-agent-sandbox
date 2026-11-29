#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
set -eu
ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
VERSION=6.18.65
SHA=c92606f956f09dc50b5a0e2af9e86763fce27ada1647de97f8d1ac8cfc95801d
DEPS=${AGENT_DEPS_DIR:-"$ROOT/build/deps"}
# The pinned SHA-256 makes the download host a preference, not a correctness input:
# AGENT_LINUX_MIRROR can point at a domestic kernel.org mirror.
LINUX_MIRROR=${AGENT_LINUX_MIRROR:-https://cdn.kernel.org/pub/linux/kernel/v6.x}
ARCHIVE="$DEPS/linux-$VERSION.tar.xz"
SRC=${LINUX_SRC:-"$ROOT/build/linux-$VERSION-src"}
OUT=${LINUX_BUILD_DIR:-"$ROOT/build/linux-$VERSION"}
mkdir -p "$DEPS"
if [ ! -f "$ARCHIVE" ]; then
    curl --http1.1 --retry 3 --connect-timeout 20 -fL \
      "$LINUX_MIRROR/linux-$VERSION.tar.xz" -o "$ARCHIVE.tmp"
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
