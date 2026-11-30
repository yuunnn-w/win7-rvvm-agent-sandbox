#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
# Run as root inside the disposable RVVM build guest (with NAT enabled), or inside an
# emulated chroot of a riscv64 Alpine rootfs on any build host.
set -eu
[ "$(id -u)" = 0 ] || { echo 'must run as root in the build guest' >&2; exit 1; }
# The target must be a riscv64 rootfs; the host may be a real riscv64 guest or an
# emulated chroot, so ask the rootfs itself instead of the running kernel.
[ "$(cat /etc/apk/arch 2>/dev/null)" = riscv64 ] || { echo 'rootfs is not a riscv64 Alpine rootfs' >&2; exit 1; }
REPOSITORY=${AGENT_APK_REPOSITORY:?Set AGENT_APK_REPOSITORY to the controlled Alpine 3.24 main snapshot}
COMMUNITY=${AGENT_APK_COMMUNITY_REPOSITORY:-${REPOSITORY%/main}/community}
PACKAGES=/tmp/agent-dev-packages.txt
[ -f "$PACKAGES" ] || { echo "copy image/agent-dev-packages.txt to $PACKAGES" >&2; exit 1; }
printf '%s\n%s\n' "$REPOSITORY" "$COMMUNITY" > /etc/apk/repositories
# Use a controlled immutable snapshot; record all resolved versions in the image.
# shellcheck disable=SC2046
apk add --no-cache $(sed '/^[[:space:]]*#/d; /^[[:space:]]*$/d' "$PACKAGES")
apk info -v > /etc/agent-packages.txt
# The deployment machine has no network, so keep every installed .apk plus a local
# index inside the image when asked: `apk fix` and reinstalling deleted files then
# work offline. This is repair coverage, not the ability to install new packages.
# AGENT_APK_OFFLINE_CACHE=1 costs roughly the compressed download size of the list.
if [ "${AGENT_APK_OFFLINE_CACHE:-0}" = 1 ]; then
    mkdir -p /opt/agent-apk-cache
    # shellcheck disable=SC2046
    apk fetch -q -o /opt/agent-apk-cache $(apk info)
    apk index -q -o /opt/agent-apk-cache/APKINDEX.tar.gz /opt/agent-apk-cache/*.apk
    printf '%s\n' /opt/agent-apk-cache/APKINDEX.tar.gz > /etc/apk/repositories
else
    : > /etc/apk/repositories
fi
# Node 的 CLI 生态不在 Alpine 包里（见 image/agent-npm-packages.txt 的理由），所以用镜像自带的 npm
# 装到全局前缀 /usr/local。版本在清单里写死，装完把实际版本记录到 /etc/agent-npm-packages.txt，
# 与 /etc/agent-packages.txt 一样可追溯。--ignore-scripts 让安装只做纯 JS 落盘，不在模拟里跑
# node-gyp；每个 CLI 都由验收链在来宾里实际运行过。npm 的下载缓存随后删掉：它是构建噪声，
# 项目依赖（express/react/…）在断网机器上仍然装不了，留着 76 MB 也换不来离线安装能力。
if [ "${AGENT_NPM_SKIP:-0}" != 1 ] && [ -f /tmp/agent-npm-packages.txt ]; then
    REGISTRY=${AGENT_NPM_REGISTRY:-https://registry.npmmirror.com}
    # shellcheck disable=SC2046
    npm install -g --registry="$REGISTRY" --no-audit --no-fund --ignore-scripts \
        $(sed 's/#.*//' /tmp/agent-npm-packages.txt | tr -d ' \t' | grep .)
    npm ls -g --depth=0 --json \
      | node -e 'let d="";process.stdin.on("data",c=>d+=c).on("end",()=>{for(const[k,v]of Object.entries(JSON.parse(d).dependencies||{}))console.log(k+"@"+v.version)})' \
      > /etc/agent-npm-packages.txt
    rm -rf /root/.npm
fi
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
