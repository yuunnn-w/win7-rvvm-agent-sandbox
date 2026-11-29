#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
# 在联网的构建机上，为 rootfs 安装 x86_64 Linux 的交叉 sysroot、包装命令与 CMake
# 工具链文件。来宾自身是 riscv64，要产出"x86_64 Linux 上能跑的程序"需要的是
# 目标系统的头文件与运行时，不是另一台机器的编译器。
#
#   image/build-x86-linux-sysroot.sh ROOTFS [musl|gnu ...]     默认 musl gnu
#
# 为什么用 clang：Alpine 3.24 与 Debian trixie 的 riscv64 归档都不提供 x86-64 的
# 交叉 gcc（Debian 只有 *-amd64-cross 的运行时库），而来宾自带的 clang22/lld22 有
# X86 后端，配一份 sysroot 就够。musl 路线默认静态链接，产物在任何 x86_64 Linux
# 上直接运行；gnu 路线用于必须依赖 glibc 的场合。
set -eu
ROOTFS=${1:?usage: build-x86-linux-sysroot.sh ROOTFS [musl|gnu ...]}
shift 2>/dev/null || true
FLAVOURS=${*:-"musl gnu"}
ALPINE_X=${AGENT_ALPINE_X86_MIRROR:-https://mirrors.tuna.tsinghua.edu.cn/alpine/v3.24}
DEBIAN=${AGENT_DEBIAN_MIRROR:-http://deb.debian.org/debian/}
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT

die() { echo "build-x86-linux-sysroot: $*" >&2; exit 1; }

# version_from_index INDEX PACKAGE
version_from_index() {
    awk -v pkg="$2" '$0 == "P:" pkg { f = 1; next } f && /^V:/ { print substr($0, 3); exit }' "$1"
}

# cxx_flags BUILD_PATH GUEST_PATH — 找出解出来的 libstdc++ 头目录，写进包装命令。
# 包装命令在来宾里运行，所以烘焙进去的是来宾路径，不是构建时的临时路径。
cxx_includes() {
    dir=$(ls "$1/usr/include/c++" 2>/dev/null | head -1)
    [ -n "$dir" ] || return 0
    arch=$(ls "$1/usr/include/c++/$dir" 2>/dev/null | grep -E 'linux' | head -1)
    printf -- '-isystem %s/usr/include/c++/%s' "$2" "$dir"
    [ -n "$arch" ] && printf -- ' -isystem %s/usr/include/c++/%s/%s' "$2" "$dir" "$arch"
}

case " $FLAVOURS " in
    *musl*|*gnu*) ;;
    *) die "flavours must be musl and/or gnu" ;;
esac

if [ -d "$ROOTFS/opt/sysroot-x86_64-linux-musl" ]; then
    die "$ROOTFS/opt/sysroot-x86_64-linux-musl already exists"
fi

# ---- musl：Alpine 的 x86_64 包就是 clang 期望的 sysroot 布局 ----
case " $FLAVOURS " in
    *musl*)
        SYSROOT=$ROOTFS/opt/sysroot-x86_64-linux-musl
        mkdir -p "$SYSROOT"
        curl -fsSL "$ALPINE_X/main/x86_64/APKINDEX.tar.gz" -o "$WORK/APKINDEX.tar.gz"
        tar -xzf "$WORK/APKINDEX.tar.gz" -C "$WORK" APKINDEX
        for name in musl-dev musl linux-headers libstdc++-dev; do
            ver=$(version_from_index "$WORK/APKINDEX" "$name")
            [ -n "$ver" ] || die "no $name in $ALPINE_X"
            printf 'apk %s %s\n' "$name" "$ver"
            curl -fsSL "$ALPINE_X/main/x86_64/$name-$ver.apk" -o "$WORK/$name.apk"
            tar -xz -C "$SYSROOT" -f "$WORK/$name.apk"
            rm -f "$WORK/$name.apk"
        done
        printf 'musl\n' > "$SYSROOT/.agent-sysroot-flavour"
        incs=$(cxx_includes "$SYSROOT" /opt/sysroot-x86_64-linux-musl)
        cat > "$ROOTFS/usr/local/bin/x86_64-linux-musl-cc" <<WRAP
#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
set -eu
exec clang --target=x86_64-alpine-linux-musl --sysroot=/opt/sysroot-x86_64-linux-musl \\
    -fuse-ld=lld -static $incs "\$@"
WRAP
        cat > "$ROOTFS/usr/local/bin/x86_64-linux-musl-c++" <<WRAP
#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
set -eu
exec clang++ --target=x86_64-alpine-linux-musl --sysroot=/opt/sysroot-x86_64-linux-musl \\
    -fuse-ld=lld -static $incs -lstdc++ "\$@"
WRAP
        ;;
esac

# ---- gnu：Debian 的 amd64-cross 包，保留 /usr/x86_64-linux-gnu 多arch布局 ----
case " $FLAVOURS " in
    *gnu*)
        SYSROOT=$ROOTFS/opt/sysroot-x86_64-linux-gnu
        mkdir -p "$SYSROOT"
        curl -fsSL "$DEBIAN/dists/trixie/main/binary-amd64/Packages.xz" -o "$WORK/Packages.xz"
        xz -dc "$WORK/Packages.xz" > "$WORK/Packages" || die "cannot read $DEBIAN package index"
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
                *zst) tar -x --zstd -C "$SYSROOT" -f "$data" ;;
                *xz) tar -xJ -C "$SYSROOT" -f "$data" ;;
                *) tar -xz -C "$SYSROOT" -f "$data" ;;
            esac
            rm -f "$WORK"/data.tar.* "$WORK"/control.tar.* "$WORK"/pkg.deb "$WORK"/debian-binary
        done
        printf 'gnu\n' > "$SYSROOT/.agent-sysroot-flavour"
        incs=$(cxx_includes "$SYSROOT" /opt/sysroot-x86_64-linux-gnu)
        # 多arch 目录下的运行时对象要显式告诉链接器；clang 会用它自己的 GCC 探测，
        # 但这里不假设版本号，直接给出路径。
        crt=$(ls -d "$SYSROOT"/usr/x86_64-linux-gnu/lib 2>/dev/null | head -1)
        gccdir=$(ls -d "$SYSROOT"/usr/lib/gcc/x86_64-linux-gnu/* 2>/dev/null | head -1)
        cat > "$ROOTFS/usr/local/bin/x86_64-linux-gnu-cc" <<WRAP
#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
set -eu
SYSROOT=/opt/sysroot-x86_64-linux-gnu
exec clang --target=x86_64-unknown-linux-gnu --sysroot="\$SYSROOT" \\
    ${gccdir:+-B$gccdir} ${crt:+-L$SYSROOT/usr/x86_64-linux-gnu/lib} $incs "\$@"
WRAP
        cat > "$ROOTFS/usr/local/bin/x86_64-linux-gnu-c++" <<WRAP
#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
set -eu
SYSROOT=/opt/sysroot-x86_64-linux-gnu
exec clang++ --target=x86_64-unknown-linux-gnu --sysroot="\$SYSROOT" \\
    ${gccdir:+-B$gccdir} ${crt:+-L$SYSROOT/usr/x86_64-linux-gnu/lib} $incs -lstdc++ "\$@"
WRAP
        ;;
esac

chmod 755 "$ROOTFS"/usr/local/bin/x86_64-linux-*-c* 2>/dev/null || true
for flavour in $FLAVOURS; do
    case "$flavour" in
        musl) prefix=x86_64-linux-musl ;;
        gnu) prefix=x86_64-linux-gnu ;;
    esac
    for alias in gcc g++ cc c++; do
        case "$alias" in
            'g++'|'c++') target="$prefix-c++" ;;
            *) target="$prefix-cc" ;;
        esac
        ln -sf "$target" "$ROOTFS/usr/local/bin/$prefix-$alias"
    done
    # CMake 只需要知道编译器；包装命令已经把 target/sysroot 固定好了。
    cat > "$ROOTFS/opt/x86_64-linux-toolchain-$flavour.cmake" <<CMK
set(CMAKE_SYSTEM_NAME Linux)
set(CMAKE_SYSTEM_PROCESSOR x86_64)
set(CMAKE_C_COMPILER "/usr/local/bin/$prefix-cc")
set(CMAKE_CXX_COMPILER "/usr/local/bin/$prefix-c++")
set(CMAKE_FIND_ROOT_PATH "/opt/sysroot-x86_64-linux-$flavour")
set(CMAKE_FIND_ROOT_PATH_MODE_PROGRAM NEVER)
set(CMAKE_FIND_ROOT_PATH_MODE_LIBRARY ONLY)
set(CMAKE_FIND_ROOT_PATH_MODE_INCLUDE ONLY)
CMK
done
printf 'prepared x86_64 Linux sysroots in %s (%s)\n' "$ROOTFS" "$FLAVOURS"
