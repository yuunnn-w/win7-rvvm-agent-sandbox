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
# Everything below is built in (=y) rather than modular on purpose: the image carries no
# /lib/modules, so a module would be dead weight that only shows up as a confusing failure
# (`ip tuntap add` → "open: No such file or directory", `modprobe tun` → no /lib/modules).
"$SRC/scripts/config" --file "$OUT/.config" \
  --set-val BLK_DEV_NVME y --set-val NVME_CORE y --set-val DEVTMPFS_MOUNT y \
  --set-val CGROUP_PIDS y --set-val CGROUP_FREEZER y --set-val CGROUP_DEVICE y \
  --set-val BLK_DEV_LOOP y --set-val FUSE_FS y --set-val OVERLAY_FS y \
  --set-val SECCOMP y --set-val SECCOMP_FILTER y --set-val USER_NS y \
  --set-val TUN y --set-val BRIDGE y --set-val VETH y --set-val WIREGUARD y \
  --set-val NF_TABLES y --set-val NF_TABLES_INET y --set-val NF_TABLES_IPV4 y \
  --set-val NF_TABLES_IPV6 y --set-val NF_TABLES_ARP y \
  --set-val NFT_COMPAT y --set-val NFT_LOG y --set-val NFT_NAT y --set-val NFT_MASQ y \
  --set-val NFT_REJECT y --set-val NFT_CT y --set-val NFT_COUNTER y \
  --set-val NF_CONNTRACK y --set-val NF_CT_PROTO_TCP y --set-val NF_CT_PROTO_UDP y \
  --set-val NF_NAT y --set-val NF_NAT_MASQUERADE y \
  --set-val IP_NF_IPTABLES y --set-val IP_NF_NAT y --set-val IP_NF_MANGLE y \
  --set-val IP6_NF_IPTABLES y \
  --set-val NETFILTER_XT_NAT y --set-val NETFILTER_XT_TARGET_MASQUERADE y \
  --set-val NETFILTER_XT_TARGET_LOG y --set-val NETFILTER_XT_MATCH_CONNTRACK y \
  --set-val NETFILTER_XT_MATCH_MULTIPORT y --set-val NETFILTER_XT_MATCH_ADDRTYPE y \
  --set-val NETFILTER_XT_MATCH_COMMENT y --set-val NETFILTER_XT_MATCH_STATISTIC y \
  --disable RISCV_ISA_V --disable RISCV_ISA_V_DEFAULT_ENABLE
make -C "$SRC" ARCH=riscv CROSS_COMPILE=riscv64-linux-gnu- O="$OUT" olddefconfig
KBUILD_BUILD_USER=builder KBUILD_BUILD_HOST=offline SOURCE_DATE_EPOCH=${SOURCE_DATE_EPOCH:-0} \
  make -C "$SRC" -j"${JOBS:-2}" ARCH=riscv CROSS_COMPILE=riscv64-linux-gnu- O="$OUT" Image
cp "$OUT/.config" "$OUT/linux-$VERSION.config"
printf 'Kernel: %s\nFull config: %s\n' "$OUT/arch/riscv/boot/Image" "$OUT/linux-$VERSION.config"
