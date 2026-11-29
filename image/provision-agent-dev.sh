#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
# Run only inside the disposable RVVM build guest as root, with explicitly enabled NAT.
set -eu
[ "$(id -u)" = 0 ] || { echo 'must run as root in the build guest' >&2; exit 1; }
[ "$(uname -m)" = riscv64 ] || { echo 'must run in riscv64 guest' >&2; exit 1; }
REPOSITORY=${AGENT_APK_REPOSITORY:?Set AGENT_APK_REPOSITORY to the controlled Alpine 3.24 main snapshot}
COMMUNITY=${AGENT_APK_COMMUNITY_REPOSITORY:-${REPOSITORY%/main}/community}
PACKAGES=/tmp/agent-dev-packages.txt
[ -f "$PACKAGES" ] || { echo "copy image/agent-dev-packages.txt to $PACKAGES" >&2; exit 1; }
printf '%s\n%s\n' "$REPOSITORY" "$COMMUNITY" > /etc/apk/repositories
# Use a controlled immutable snapshot; record all resolved versions in the image.
# shellcheck disable=SC2046
apk add --no-cache $(sed '/^[[:space:]]*#/d; /^[[:space:]]*$/d' "$PACKAGES")
: > /etc/apk/repositories
apk info -v > /etc/agent-packages.txt
install -m 755 /tmp/agent-firstboot /etc/init.d/agent-firstboot
install -m 755 /tmp/agent-control /usr/local/bin/agent-control
install -m 755 /tmp/agent-control-openrc /etc/init.d/agent-control
install -m 755 /tmp/agent-growdisk /usr/local/bin/agent-growdisk
install -m 755 /tmp/agent-growdisk-openrc /etc/init.d/agent-growdisk
install -m 644 /tmp/sshd-agent.conf /etc/ssh/sshd_config.d/agent.conf
install -m 644 /tmp/agent-environment.sh /etc/profile.d/agent-environment.sh
install -m 755 /tmp/agent-fstrim /etc/periodic/weekly/agent-fstrim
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
mkdir -p /workspace /var/cache/ccache /home/agent
chown -R agent:agent /workspace /var/cache/ccache /home/agent
rm -f /etc/ssh/ssh_host_*
rm -rf /tmp/* /var/log/* /root/.ash_history
sync
printf 'Provisioning complete; power off before final template packaging.\n'
