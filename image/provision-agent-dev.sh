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
rm -f /etc/ssh/ssh_host_*
rm -rf /tmp/* /var/log/* /root/.ash_history
sync
printf 'Provisioning complete; power off before final template packaging.\n'
