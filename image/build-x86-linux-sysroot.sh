#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
# 在联网的构建机上，为 rootfs 安装 x86_64 Linux 的交叉 sysroot、包装命令与 CMake
# 工具链文件。来宾自身是 riscv64，要产出"x86_64 Linux 上能跑的程序"需要的是目标系统
# 的头与运行时，而不是另一台机器上的编译器。
#
#   AGENT_DEBIAN_MIRROR=https://mirrors.tuna.tsinghua.edu.cn/debian/ \
#     image/build-x86-linux-sysroot.sh ROOTFS
#
# 为什么是 clang + Debian 的 cross 包：Alpine 3.24 与 Debian trixie 的 riscv64 归档都
# 不提供 x86-64 的交叉 gcc（Debian 只有 *-amd64-cross 的运行时），而来宾自带的
# clang22/lld22 有 X86 后端。实测（0.3.0）：用 glibc cross 包 + -fuse-ld=lld -static
# 链出来的 C 与 C++ 程序直接在 x86_64 Linux 上跑通。
#
# 两条 sysroot 各自的用途，都是实测过的：
#   gnu  — C/C++ 的默认路线（静态，产物在任何 x86_64 Linux 上直接运行）。
#   musl — 只作为 Rust 的链接驱动用（rust-std 自带 crt 对象，所以不需要 libgcc 的
#          crtbeginT.o；纯 C 走这条会缺 crtbeginT.o/crtend.o/libgcc_eh.a，Alpine 的
#          libgcc-static 只提供共享变体，补齐要拉整个 57 MB 的 gcc，因此不承诺）。
set -eu
ROOTFS=${1:?usage: build-x86-linux-sysroot.sh ROOTFS}
DEBIAN=${AGENT_DEBIAN_MIRROR:-http://deb.debian.org/debian/}
ALPINE_X=${AGENT_ALPINE_X86_MIRROR:-https://mirrors.tuna.tsinghua.edu.cn/alpine/v3.24}
SUITE=trixie
GNU_SYSROOT=$ROOTFS/opt/sysroot-x86_64-linux-gnu
MUSL_SYSROOT=$ROOTFS/opt/sysroot-x86_64-linux-musl
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT

die() { echo "build-x86-linux-sysroot: $*" >&2; exit 1; }

guest_path() { # strip the rootfs prefix -> the path as seen inside the guest
    printf '%s\n' "${1#"$ROOTFS"}"
}

# ---------------------------------------------------------------- glibc (primary)
[ -d "$GNU_SYSROOT/usr/include" ] && die "$GNU_SYSROOT already populated"
mkdir -p "$GNU_SYSROOT"
curl -fsSL "$DEBIAN/dists/$SUITE/main/binary-amd64/Packages.xz" -o "$WORK/Packages.xz" || die "cannot fetch $DEBIAN"
xz -dc "$WORK/Packages.xz" > "$WORK/Packages"
for name in libc6-dev-amd64-cross linux-libc-dev-amd64-cross \
            libgcc-14-dev-amd64-cross libstdc++-14-dev-amd64-cross libc6-amd64-cross; do
    # "Package: " 是 9 个字符，"Filename: " 是 10 个 —— 起始下标不一样。
    path=$(awk -v pkg="$name" '/^Package: /{p=substr($0,10)} /^Filename: /{if(p==pkg){print substr($0,11); exit}}' "$WORK/Packages")
    [ -n "$path" ] || die "no $name in $DEBIAN"
    printf 'deb %s\n' "$name"
    curl -fsSL "$DEBIAN/$path" -o "$WORK/pkg.deb"
    ( cd "$WORK" && ar -x pkg.deb ) || die "cannot unpack $name"
    data=$(ls "$WORK"/data.tar.* 2>/dev/null | head -1)
    [ -n "$data" ] || die "no data.tar in $name"
    case "$data" in
        *zst) tar -x --zstd -C "$GNU_SYSROOT" -f "$data" ;;
        *xz) tar -xJ -C "$GNU_SYSROOT" -f "$data" ;;
        *) tar -xz -C "$GNU_SYSROOT" -f "$data" ;;
    esac
    rm -f "$WORK"/data.tar.* "$WORK"/control.tar.* "$WORK"/pkg.deb "$WORK"/debian-binary
done
gccdir=$(ls -d "$GNU_SYSROOT"/usr/lib/gcc-cross/x86_64-linux-gnu/* "$GNU_SYSROOT"/usr/lib/gcc/x86_64-linux-gnu/* 2>/dev/null | head -1)
incdir=$(ls -d "$GNU_SYSROOT"/usr/include/c++/* 2>/dev/null | head -1)
cppflags=
[ -n "$gccdir" ] && cppflags="$cppflags -B$(guest_path "$gccdir")"
cppflags="$cppflags -L/opt/sysroot-x86_64-linux-gnu/usr/x86_64-linux-gnu/lib"
if [ -n "$incdir" ]; then
    cppflags="$cppflags -isystem $(guest_path "$incdir")"
    for candidate in x86_64-linux-gnu x86_64-pc-linux-gnu; do
        [ -d "$incdir/$candidate" ] && cppflags="$cppflags -isystem $(guest_path "$incdir")/$candidate" && break
    done
fi

# ------------------------------------------------------------------ musl (Rust only)
[ -d "$MUSL_SYSROOT/usr/include" ] && die "$MUSL_SYSROOT already populated"
mkdir -p "$MUSL_SYSROOT"
curl -fsSL "$ALPINE_X/main/x86_64/APKINDEX.tar.gz" -o "$WORK/APKINDEX.tar.gz" || die "cannot fetch $ALPINE_X"
tar -xzf "$WORK/APKINDEX.tar.gz" -C "$WORK" APKINDEX
for name in musl-dev musl linux-headers libstdc++-dev libgcc-static; do
    ver=$(awk -v pkg="$name" '$0 == "P:" pkg { f = 1; next } f && /^V:/ { print substr($0, 3); exit }' "$WORK/APKINDEX")
    [ -n "$ver" ] || die "no $name in $ALPINE_X"
    printf 'apk %s %s\n' "$name" "$ver"
    curl -fsSL "$ALPINE_X/main/x86_64/$name-$ver.apk" -o "$WORK/$name.apk"
    tar -xz -C "$MUSL_SYSROOT" -f "$WORK/$name.apk" 2>/dev/null || die "cannot unpack $name"
    rm -f "$WORK/$name.apk"
done
musrdir=$(ls -d "$MUSL_SYSROOT"/usr/lib/gcc/x86_64-alpine-linux-musl/* 2>/dev/null | head -1)
mincdir=$(ls -d "$MUSL_SYSROOT"/usr/include/c++/* 2>/dev/null | head -1)
mcppflags=
[ -n "$musrdir" ] && mcppflags="$mcppflags -B$(guest_path "$musrdir")"
if [ -n "$mincdir" ]; then
    mcppflags="$mcppflags -isystem $(guest_path "$mincdir")"
    for candidate in x86_64-alpine-linux-musl x86_64-unknown-linux-musl; do
        [ -d "$mincdir/$candidate" ] && mcppflags="$mcppflags -isystem $(guest_path "$mincdir")/$candidate" && break
    done
fi

# ------------------------------------------------------------- wrapper commands
mkdir -p "$ROOTFS/usr/local/bin"
write_wrapper() {
    file=$ROOTFS/usr/local/bin/$1
    shift
    printf '%s\n' "$@" > "$file"
    chmod 755 "$file"
}
write_wrapper x86_64-linux-gnu-cc \
    '#!/bin/sh' \
    '# SPDX-License-Identifier: GPL-3.0-only' \
    '# 交叉到 x86_64 Linux（glibc，默认静态：产物在任何 x86_64 Linux 上直接运行）。' \
    '# 运行时来自 /opt/sysroot-x86_64-linux-gnu；编译器是来宾自带的 clang/lld。' \
    'set -eu' \
    "exec clang --target=x86_64-unknown-linux-gnu --sysroot=/opt/sysroot-x86_64-linux-gnu -fuse-ld=lld -static$cppflags \"\$@\""
write_wrapper x86_64-linux-gnu-c++ \
    '#!/bin/sh' \
    '# SPDX-License-Identifier: GPL-3.0-only' \
    'set -eu' \
    "exec clang++ --target=x86_64-unknown-linux-gnu --sysroot=/opt/sysroot-x86_64-linux-gnu -fuse-ld=lld -static$cppflags -lstdc++ \"\$@\""
write_wrapper x86_64-linux-musl-cc \
    '#!/bin/sh' \
    '# SPDX-License-Identifier: GPL-3.0-only' \
    '# 供 Rust 链接 x86_64-unknown-linux-musl 用（见 /opt/cargo/config.toml）。' \
    'set -eu' \
    "exec clang --target=x86_64-alpine-linux-musl --sysroot=/opt/sysroot-x86_64-linux-musl -fuse-ld=lld -static$mcppflags \"\$@\""
write_wrapper x86_64-linux-musl-c++ \
    '#!/bin/sh' \
    '# SPDX-License-Identifier: GPL-3.0-only' \
    'set -eu' \
    "exec clang++ --target=x86_64-alpine-linux-musl --sysroot=/opt/sysroot-x86_64-linux-musl -fuse-ld=lld -static$mcppflags -lstdc++ \"\$@\""
ln -sf x86_64-linux-gnu-cc "$ROOTFS/usr/local/bin/x86_64-linux-gnu-gcc"
ln -sf x86_64-linux-gnu-c++ "$ROOTFS/usr/local/bin/x86_64-linux-gnu-g++"
ln -sf x86_64-linux-musl-cc "$ROOTFS/usr/local/bin/x86_64-linux-musl-gcc"
ln -sf x86_64-linux-musl-c++ "$ROOTFS/usr/local/bin/x86_64-linux-musl-g++"

for flavour in gnu musl; do
    cat > "$ROOTFS/opt/x86_64-linux-toolchain-$flavour.cmake" <<CMK
set(CMAKE_SYSTEM_NAME Linux)
set(CMAKE_SYSTEM_PROCESSOR x86_64)
set(CMAKE_C_COMPILER "/usr/local/bin/x86_64-linux-$flavour-cc")
set(CMAKE_CXX_COMPILER "/usr/local/bin/x86_64-linux-$flavour-c++")
set(CMAKE_FIND_ROOT_PATH "/opt/sysroot-x86_64-linux-$flavour")
set(CMAKE_FIND_ROOT_PATH_MODE_PROGRAM NEVER)
set(CMAKE_FIND_ROOT_PATH_MODE_LIBRARY ONLY)
set(CMAKE_FIND_ROOT_PATH_MODE_INCLUDE ONLY)
CMK
done
printf 'prepared x86_64 Linux sysroots in %s\n' "$ROOTFS"
