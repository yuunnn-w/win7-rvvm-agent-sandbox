#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
# Run only inside the disposable RVVM build guest as root, with explicitly enabled NAT.
set -eu
[ "$(id -u)" = 0 ] || { echo 'must run as root in the build guest' >&2; exit 1; }
[ "$(uname -m)" = riscv64 ] || { echo 'must run in riscv64 guest' >&2; exit 1; }
REPOSITORY=${AGENT_APK_REPOSITORY:?Set AGENT_APK_REPOSITORY to the controlled Alpine 3.24 main snapshot}
COMMUNITY=${AGENT_APK_COMMUNITY_REPOSITORY:-${REPOSITORY%/main}/community}
LOCK=/tmp/agent-packages.lock
[ -f "$LOCK" ] || { echo "copy image/alpine-3.24.4-packages.lock to $LOCK" >&2; exit 1; }
printf '%s\n%s\n' "$REPOSITORY" "$COMMUNITY" > /etc/apk/repositories
# Exact versions make a missing snapshot entry a build failure, not an upgrade.
# shellcheck disable=SC2046
apk add --no-cache $(sed 's/^\(.*\)-\([^-]*\)-\([^-]*\)$/\1=\2-\3/' "$LOCK")
: > /etc/apk/repositories
apk info -v > /etc/agent-packages.txt
cmp /etc/agent-packages.txt "$LOCK" || { echo 'package lock drift after provisioning' >&2; exit 1; }
install -m 755 /tmp/agent-task /usr/local/bin/agent-task
install -m 755 /tmp/agent-firstboot /etc/init.d/agent-firstboot
install -m 644 /tmp/sshd-agent.conf /etc/ssh/sshd_config.d/agent.conf
install -m 644 /tmp/agent-offline.sh /etc/profile.d/agent-offline.sh
install -m 755 /tmp/agent-fstrim /etc/periodic/weekly/agent-fstrim
for service in procfs sysfs devfs; do
    [ ! -f "/etc/init.d/$service" ] || rc-update add "$service" sysinit
done
rc-update add agent-firstboot boot
rc-update add networking boot
rc-update add sshd default
if ! id agent >/dev/null 2>&1; then
    addgroup -g 1000 agent
    adduser -D -u 1000 -G agent -h /home/agent -s /bin/sh agent
fi
mkdir -p /workspace /var/lib/agent-vm/tasks /var/cache/ccache /home/agent
chown -R agent:agent /workspace /var/lib/agent-vm /var/cache/ccache /home/agent
chmod 700 /var/lib/agent-vm/tasks
rm -f /etc/ssh/ssh_host_*
rm -rf /tmp/* /var/log/* /root/.ash_history
sync
printf 'Provisioning complete; power off before final template packaging.\n'
