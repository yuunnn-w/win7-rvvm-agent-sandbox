#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
# 在联网的构建机上准备一个 riscv64 Debian chroot，里面装 MinGW-w64 交叉工具链。
# Alpine 3.24（以及 edge）的 riscv64 仓库不提供 mingw-w64，所以 Windows 目标通过这套
# chroot 提供；构建一次，之后随模板进入断网机器。
#
#   image/build-mingw-chroot.sh /path/to/rootfs/opt/debian-mingw [mirror]
#
# 需要 debootstrap、可用的 riscv64 执行方式（真实 riscv64 机器，或 binfmt + qemu-user）。
set -eu
ROOTFS=${1:?usage: build-mingw-chroot.sh CHROOT_DIR [MIRROR]}
MIRROR=${2:-http://deb.debian.org/debian/}
SUITE=trixie
# 默认只装 64 位目标；需要 32 位时 MINGW_I686=1（两套 runtime 各约 200 MB，别默认带上）。
# 构建系统（make/cmake/ninja/pkg-config）不在这里装：来宾自己已经有 musl 原生的版本，
# chroot 只负责提供 Alpine 仓库里没有的交叉编译器与其运行时库。
CROSS_PACKAGES="
gcc-mingw-w64-x86-64
g++-mingw-w64-x86-64
mingw-w64-tools
"
if [ "${MINGW_I686:-0}" = 1 ]; then
    CROSS_PACKAGES="$CROSS_PACKAGES gcc-mingw-w64-i686 g++-mingw-w64-i686"
fi
# YY-Thunks（MIT）：它的 .obj 是 MSVC 生成的，带 MSVC 的 RTTI/vftable 符号
# （??_7type_info@@6B@ 等），实测无法被 mingw 的 GNU ld 链接；只有走 clang-cl/lld-link
# 加 MSVC 风格运行时的路线才有意义，所以默认不内置。需要时 YY_THUNKS=objs 取整套
# （96 MB），或只取单个 arch/版本（x64 的 Win7 那一个 obj 是 6.5 MB）。
YY_TAG=v1.2.3
YY_MODE=${YY_THUNKS:-none}

case "$YY_MODE" in
    none|objs|objs+lib) ;;
    *) echo "YY_THUNKS must be none, objs or objs+lib" >&2; exit 2 ;;
esac

if [ ! -d "$(dirname -- "$ROOTFS")" ]; then
    echo "no parent directory for $ROOTFS — check the path" >&2
    exit 1
fi
if [ -e "$ROOTFS" ] && [ ! -d "$ROOTFS" ]; then
    echo "$ROOTFS exists and is not a directory" >&2
    exit 1
fi
# An existing directory is only accepted when it is empty or already a Debian target,
# so a typo in the path cannot bury a chroot inside someone else's files.
if [ -n "$(ls -A "$ROOTFS" 2>/dev/null)" ] && [ ! -f "$ROOTFS/etc/debian_release" ] && [ ! -f "$ROOTFS/etc/deb.debian.org" ]; then
    echo "$ROOTFS is not empty and does not look like a debootstrap target" >&2
    exit 1
fi
mkdir -p "$ROOTFS"

echo "debootstrap $SUITE riscv64 -> $ROOTFS"
debootstrap --arch=riscv64 --variant=minbase --components=main "$SUITE" "$ROOTFS" "$MIRROR"

cp /etc/resolv.conf "$ROOTFS/etc/resolv.conf"
chroot "$ROOTFS" /bin/sh -e -c "
apt-get update -qq
DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends $(echo $CROSS_PACKAGES)
"

if [ "$YY_MODE" != none ]; then
    mkdir -p "$ROOTFS/opt/yy-thunks"
    tmp="$ROOTFS/opt/yy-thunks/.download"
    mkdir -p "$tmp"
    echo "fetch YY-Thunks $YY_TAG ($YY_MODE)"
    if [ "$YY_MODE" = objs ] || [ "$YY_MODE" = "objs+lib" ]; then
        curl -fsSL "https://github.com/Chuyu-Team/YY-Thunks/releases/download/$YY_TAG/YY-Thunks-Objs.zip" -o "$tmp/objs.zip"
    fi
    if [ "$YY_MODE" = "objs+lib" ]; then
        curl -fsSL "https://github.com/Chuyu-Team/YY-Thunks/releases/download/$YY_TAG/YY-Thunks-Lib.zip" -o "$tmp/lib.zip"
    fi
    chroot "$ROOTFS" /bin/sh -e -c "
apt-get install -y -qq --no-install-recommends unzip >/dev/null
cd /opt/yy-thunks && for z in .download/*.zip; do unzip -q -o \"\$z\" -d \"\${z%.zip}\"; done
rm -rf /opt/yy-thunks/.download
"
fi

# 审计线索：把 chroot 里的实际版本记录下来，随模板一起归档。
chroot "$ROOTFS" /bin/sh -e -c "dpkg-query -W -f='\${binary:package} \${version}\n' > /etc/agent-chroot-packages.txt"
tools='x86_64-w64-mingw32-gcc x86_64-w64-mingw32-g++ x86_64-w64-mingw32-ld x86_64-w64-mingw32-windres'
if [ "${MINGW_I686:-0}" = 1 ]; then
    tools="$tools i686-w64-mingw32-g++"
fi
echo "toolchain in $ROOTFS:"
# 这里只验证 chroot 内部；来宾侧通过 /usr/local/bin/chroot-tool 的包装命令访问它。
quoted=$(printf '%s ' $tools)
chroot "$ROOTFS" /bin/sh -c "for t in $quoted; do command -v \"\$t\" || exit 1; done"
printf 'prepared %s (%s, %s)\n' "$ROOTFS" "$SUITE" "$YY_MODE"
