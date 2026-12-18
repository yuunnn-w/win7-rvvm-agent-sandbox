#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
# Run as root inside the disposable RVVM build guest (with NAT enabled), or inside an
# emulated chroot of a riscv64 Alpine rootfs on any build host.
set -eu
[ "$(id -u)" = 0 ] || { echo 'must run as root in the build guest' >&2; exit 1; }
# The target must be a riscv64 rootfs; the host may be a real riscv64 guest or an
# emulated chroot, so ask the rootfs itself instead of the running kernel.
[ "$(cat /etc/apk/arch 2>/dev/null)" = riscv64 ] || { echo 'rootfs is not a riscv64 Alpine rootfs' >&2; exit 1; }
REPOSITORY=${AGENT_APK_REPOSITORY:?Set AGENT_APK_REPOSITORY to the controlled Alpine 3.25 main snapshot}
COMMUNITY=${AGENT_APK_COMMUNITY_REPOSITORY:-${REPOSITORY%/main}/community}
PACKAGES=/tmp/agent-dev-packages.txt
[ -f "$PACKAGES" ] || { echo "copy image/agent-dev-packages.txt to $PACKAGES" >&2; exit 1; }
printf '%s\n%s\n' "$REPOSITORY" "$COMMUNITY" > /etc/apk/repositories
# Use a controlled immutable snapshot; record all resolved versions in the image.
# shellcheck disable=SC2046
apk add --no-cache $(sed '/^[[:space:]]*#/d; /^[[:space:]]*$/d' "$PACKAGES")
apk info -v > /etc/agent-packages.txt
# fakeredis 2.36.0（Alpine 3.25 与 edge 都是这个版本）在 Python 3.14 + redis-py 8.2 上一构造客户端就崩：
# _get_args_to_warn 对闭包里的 builtin method_descriptor 取 __closure__（AttributeError）。上游 2.41
# 已经删掉这段，但 Alpine 还没升。一行兼容补丁；等发行版升到 >=2.41 后文件里找不到这行，补丁自动跳过。
for fh in /usr/lib/python3.*/site-packages/fakeredis/_helpers.py; do
    [ -f "$fh" ] || continue
    if grep -q 'closure = method\.__closure__' "$fh"; then
        sed -i 's/closure = method\.__closure__/closure = getattr(method, "__closure__", None)/' "$fh"
        echo "patched fakeredis _get_args_to_warn for Python 3.14 ($fh)"
    fi
done
# The deployment machine has no network, so keep every installed .apk plus a local
# index inside the image when asked: `apk fix` and reinstalling deleted files then
# work offline. This is repair coverage, not the ability to install new packages.
# AGENT_APK_OFFLINE_CACHE=1 costs roughly the compressed download size of the list.
if [ "${AGENT_APK_OFFLINE_CACHE:-0}" = 1 ]; then
    mkdir -p /opt/agent-apk-cache
    # shellcheck disable=SC2046
    apk fetch -q -o /opt/agent-apk-cache $(apk info)
    apk index -q -o /opt/agent-apk-cache/APKINDEX.tar.gz /opt/agent-apk-cache/*.apk
    # 索引要签名，否则 apk 把它当不可信来源：实测未签名时运行期 `apk fix --no-network <包>` 会打印
    # "(APK unavailable, skipped)"，删掉的文件不会回来（0.4.0 就是这样，只能带 --allow-untrusted）。
    # 密钥对随仓库固定（image/keys/agent-vm-repo.rsa{,.pub}），签名是确定的：abuild-sign 用
    # RSA PKCS#1 v1.5，配合 SOURCE_DATE_EPOCH 与 abuild-tar --cut，实测同一索引签两次字节相同，
    # 所以这条不破坏模板的可复现性。构建脚本需要把这两个文件放进 $ROOTFS/tmp。
    INDEX_KEY=${AGENT_APK_INDEX_KEY:-/tmp/agent-vm-repo.rsa}
    INDEX_PUB=${AGENT_APK_INDEX_PUBKEY:-agent-vm-repo.rsa.pub}
    if [ -f "$INDEX_KEY" ] && [ -f "$(dirname "$INDEX_KEY")/$INDEX_PUB" ]; then
        cp -f "$(dirname "$INDEX_KEY")/$INDEX_PUB" "/etc/apk/keys/$INDEX_PUB"
        abuild-sign -k "$INDEX_KEY" -p "$INDEX_PUB" -q /opt/agent-apk-cache/APKINDEX.tar.gz
    fi
    # /etc/apk/keys 里只留属于某个包的密钥（alpine-keys 的那两把）加上我们自己的签名公钥。
    # 之前手动试验生成的密钥会一直留在 rootfs 里，跟着模板发布出去——它的私钥并不在仓库里。
    for k in /etc/apk/keys/*; do
        [ -f "$k" ] || continue
        case "${k##*/}" in "$INDEX_PUB") continue ;; esac
        apk info -W "$k" >/dev/null 2>&1 || rm -f "$k"
    done
    if [ -f "$INDEX_KEY" ]; then
        tar tzf /opt/agent-apk-cache/APKINDEX.tar.gz | grep -q '^\.SIGN\.' \
            || { echo "index signing produced no signature entry" >&2; exit 1; }
    else
        echo "WARNING: no index signing key at $INDEX_KEY; the offline repo stays untrusted and needs --allow-untrusted" >&2
    fi
    printf '%s\n' /opt/agent-apk-cache/APKINDEX.tar.gz > /etc/apk/repositories
else
    : > /etc/apk/repositories
fi
# Node 的两层内容都不在 Alpine 包里（理由见两份清单自己的注释），所以用镜像自带的 npm 装：
# 1) CLI 工具装到全局前缀 /usr/local，bin 落在 /usr/local/bin；
# 2) 前端项目库不落进文件系统，只连同依赖灌进 npm 的离线缓存，让来宾里
#    `npm install --offline <name>@<version>` 能装出自己的 node_modules（500 MB 的缓存换的是
#    "断网也能开前端项目"，而全局 node_modules 是不会被 import 解析到的）。
# 版本在清单里写死，装完把实际版本记到 /etc/agent-npm-packages.txt 与 /etc/agent-npm-offline.txt，
# 与 /etc/agent-packages.txt 一样可追溯。缓存从默认 registry 灌，跟运行期的默认配置一致；
# 要用镜像（AGENT_NPM_REGISTRY）就两边一起换，否则 --offline 会 ENOTCACHED。
# 灌缓存与装 CLI 都带 --ignore-scripts：模拟里跑 postinstall（node-gyp、esbuild 自检）不是必需的，
# 缓存内容不受它影响；来宾里真正安装时才跑各自的脚本，这由验收链实测。
list_specs() { sed 's/#.*//' "$1" | tr -d ' \t' | grep . | tr '\n' ' '; }
if [ "${AGENT_NPM_SKIP:-0}" != 1 ] && [ -f /tmp/agent-npm-packages.txt ]; then
    REGISTRY=${AGENT_NPM_REGISTRY:-https://registry.npmjs.org}
    # 清单是唯一真相：上一轮装过的全局包先全部撤掉（只撤 /usr/local/lib/node_modules 里的东西和
    # 指向它的软链接，那里只由 npm 的全局前缀使用，/usr/local/bin 里我们自己的脚本不受影响）。
    if [ -d /usr/local/lib/node_modules ]; then
        for link in /usr/local/bin/*; do
            [ -L "$link" ] || continue
            readlink "$link" | grep -q '^\.\./lib/node_modules/' && rm -f "$link"
        done
        rm -rf /usr/local/lib/node_modules
    fi
    rm -rf /root/.npm
    if [ -f /tmp/agent-npm-offline.txt ]; then
        # 一次性项目：装完由下面的 rm -rf /tmp/* 清掉，留下的是内容寻址缓存。
        mkdir -p /tmp/agent-npm-warm
        printf '{"name":"agent-npm-warm","private":true}\n' > /tmp/agent-npm-warm/package.json
        # shellcheck disable=SC2046
        ( cd /tmp/agent-npm-warm && npm install --registry="$REGISTRY" --no-audit --no-fund \
            --ignore-scripts $(list_specs /tmp/agent-npm-offline.txt) )
        cp /tmp/agent-npm-offline.txt /etc/agent-npm-offline.txt
    fi
    # shellcheck disable=SC2046
    npm install -g --registry="$REGISTRY" --no-audit --no-fund --ignore-scripts \
        $(list_specs /tmp/agent-npm-packages.txt)
    npm ls -g --depth=0 --json \
      | node -e 'let d="";process.stdin.on("data",c=>d+=c).on("end",()=>{for(const[k,v]of Object.entries(JSON.parse(d).dependencies||{}))console.log(k+"@"+v.version)})' \
      > /etc/agent-npm-packages.txt
    printf 'npm offline cache: %s\n' "$(du -sh /root/.npm 2>/dev/null | cut -f1)"
fi
# Alpine 给多版本工具的名字是带版本的：/usr/bin/lua 归 Lua 5.1，Lua 5.5 的入口是 lua5.5/luarocks-5.5/busted-5.5，
# go-task 的入口叫 go-task 而不是上游文档里的 task。这台机器上装的模块是 lua5.5-* 那一套，
# 所以按约定名放几个入口（只是符号链接，不改 PATH、不多任何进程）。
for pair in "lua lua5.5" "luac luac5.5" "luarocks luarocks-5.5" "busted busted-5.5" "task go-task"; do
    set -- $pair
    if [ -x "/usr/bin/$2" ]; then ln -sf "/usr/bin/$2" "/usr/local/bin/$1"; fi
done
install -m 755 /tmp/agent-firstboot /etc/init.d/agent-firstboot
install -m 755 /tmp/agent-control /usr/local/bin/agent-control
install -m 755 /tmp/agent-control-openrc /etc/init.d/agent-control
install -m 755 /tmp/agent-growdisk /usr/local/bin/agent-growdisk
install -m 755 /tmp/agent-growdisk-openrc /etc/init.d/agent-growdisk
install -m 644 /tmp/sshd-agent.conf /etc/ssh/sshd_config.d/agent.conf
install -m 644 /tmp/agent-environment.sh /etc/profile.d/agent-environment.sh
install -m 755 /tmp/agent-fstrim /usr/local/bin/agent-fstrim
install -m 755 /tmp/agent-chroot-prepare /usr/local/bin/agent-chroot-prepare
install -m 755 /tmp/agent-cross /usr/local/bin/agent-cross
install -m 755 /tmp/chroot-tool /usr/local/bin/chroot-tool
install -m 755 /tmp/win7-check /usr/local/bin/win7-check
for service in procfs sysfs devfs; do
    [ ! -f "/etc/init.d/$service" ] || rc-update add "$service" sysinit
done
rc-update add agent-firstboot boot
rc-update add networking boot
rc-update add agent-growdisk boot
rc-update add agent-control default
rc-update add sshd default
if ! id agent >/dev/null 2>&1; then
    addgroup -g 1000 agent
    adduser -D -u 1000 -G agent -h /home/agent -s /bin/sh agent
fi
# The unprivileged account exists to run rootless containers, not to gate directories.
grep -q '^agent:' /etc/subuid 2>/dev/null || printf 'agent:100000:65536\n' >> /etc/subuid
grep -q '^agent:' /etc/subgid 2>/dev/null || printf 'agent:100000:65536\n' >> /etc/subgid
mkdir -p /var/cache/ccache /home/agent
chown -R agent:agent /var/cache/ccache /home/agent
# Swap: a real host has one, and a 2 GiB guest runs out of memory on a Rust/Go build long before
# the work disk does. The file is created and enabled on first boot (guest/agent-firstboot), so the
# template does not carry 2 GiB of zeros and a resized disk gets its swap after the resize.
# `swapon`/`mkswap` come from util-linux (already installed); the fstab line is for later boots, and
# the swap-utils boot script is enabled only when the distribution ships one. Nothing here is a daemon.
# AGENT_SWAP_MIB=0 disables swap entirely.
if [ "${AGENT_SWAP_MIB:-2048}" -gt 0 ] && ! grep -q '^/swapfile ' /etc/fstab 2>/dev/null; then
    printf '%s\n' "${AGENT_SWAP_MIB:-2048}" > /etc/agent-swap-mib
    printf '/swapfile none swap sw,discard 0 0\n' >> /etc/fstab
    [ -x /etc/init.d/swap-utils ] && rc-update add swap-utils boot
fi
rm -f /etc/ssh/ssh_host_*
rm -rf /tmp/* /var/log/* /root/.ash_history
sync
printf 'Provisioning complete; power off before final template packaging.\n'
