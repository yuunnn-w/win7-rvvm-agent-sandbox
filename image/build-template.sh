#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
set -eu
ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
ROOTFS=${1:?usage: build-template.sh ROOTFS KERNEL_IMAGE OUTPUT.img AGENT_PUB ROOT_PUB ROOT_HASH_FILE AGENT_HASH_FILE}
KERNEL=${2:?kernel Image required}
OUTPUT=${3:?output image required}
AGENT_PUB=${4:?agent public key required}
ROOT_PUB=${5:?root public key required}
ROOT_HASH_FILE=${6:?file containing root password hash required}
[ -f "$ROOTFS/etc/alpine-release" ] || { echo 'invalid provisioned rootfs' >&2; exit 1; }
[ -x "$ROOTFS/usr/local/bin/agent-task" ] || { echo 'rootfs lacks agent-task' >&2; exit 1; }
[ -f "$OUTPUT" ] && { echo 'refusing to overwrite output' >&2; exit 1; }
STAGE="$OUTPUT.rootfs.tmp"
PART="$OUTPUT.partition.tmp"
rm -rf "$STAGE" "$PART"
cp -a "$ROOTFS" "$STAGE"
mkdir -p "$STAGE/boot/extlinux" "$STAGE/home/agent/.ssh" "$STAGE/root/.ssh" \
  "$STAGE/usr/local/bin" "$STAGE/etc/init.d" "$STAGE/etc/ssh/sshd_config.d" \
  "$STAGE/etc/profile.d" "$STAGE/etc/periodic/weekly"
install -m 755 "$ROOT/guest/agent-task" "$STAGE/usr/local/bin/agent-task"
install -m 755 "$ROOT/guest/agent-firstboot" "$STAGE/etc/init.d/agent-firstboot"
install -m 644 "$ROOT/guest/sshd-agent.conf" "$STAGE/etc/ssh/sshd_config.d/agent.conf"
install -m 644 "$ROOT/guest/agent-offline.sh" "$STAGE/etc/profile.d/agent-offline.sh"
install -m 755 "$ROOT/guest/agent-fstrim" "$STAGE/etc/periodic/weekly/agent-fstrim"
cp "$KERNEL" "$STAGE/boot/Image"
cat > "$STAGE/boot/extlinux/extlinux.conf" <<'EOF'
DEFAULT agent
PROMPT 0
TIMEOUT 10
LABEL agent
  MENU LABEL Agent Linux
  LINUX /boot/Image
  APPEND root=/dev/nvme0n1p1 rw console=ttyS0
EOF
cat > "$STAGE/etc/fstab" <<'EOF'
/dev/nvme0n1p1 / ext4 rw,relatime,discard 0 1
EOF
cat > "$STAGE/etc/inittab" <<'EOF'
::sysinit:/sbin/openrc sysinit
::sysinit:/sbin/openrc boot
::wait:/sbin/openrc default
# The local serial console is the VM owner's explicit root rescue channel.
ttyS0::respawn:/bin/sh
::ctrlaltdel:/sbin/reboot
::shutdown:/sbin/openrc shutdown
EOF
install -m 600 "$AGENT_PUB" "$STAGE/home/agent/.ssh/authorized_keys"
install -m 600 "$ROOT_PUB" "$STAGE/root/.ssh/authorized_keys"
ROOT_HASH=$(cat "$ROOT_HASH_FILE")
AGENT_HASH=$(cat "${7:?file containing agent password hash required}")
python3 - "$STAGE" "$ROOT_HASH" "$AGENT_HASH" <<'PY'
from pathlib import Path
import os, sys
root=Path(sys.argv[1]); password_hash=sys.argv[2]; agent_hash=sys.argv[3]
for value in (password_hash, agent_hash):
    if not value.startswith('$') or '\n' in value or ':' in value:
        raise SystemExit('password hash must be a single crypt hash')
p=root/'etc/shadow'; lines=p.read_text().splitlines()
lines=[f'root:{password_hash}:20300:0:99999:7:::' if x.startswith('root:') else x for x in lines]
lines=[x for x in lines if not x.startswith('agent:')]
lines.append(f'agent:{agent_hash}:20300:0:99999:7:::')
p.write_text('\n'.join(lines)+'\n'); os.chmod(p,0o600)
p=root/'etc/passwd'; lines=[x for x in p.read_text().splitlines() if not x.startswith('agent:')]
lines.append('agent:x:1000:1000:Agent:/home/agent:/bin/sh'); p.write_text('\n'.join(lines)+'\n')
p=root/'etc/group'; lines=[x for x in p.read_text().splitlines() if not x.startswith('agent:')]
lines.append('agent:x:1000:'); p.write_text('\n'.join(lines)+'\n')
PY
chown -R 1000:1000 "$STAGE/home/agent"
chmod 700 "$STAGE/home/agent/.ssh" "$STAGE/root/.ssh"
: > "$STAGE/etc/apk/repositories"
rm -f "$STAGE"/etc/ssh/ssh_host_*
EPOCH=${SOURCE_DATE_EPOCH:-0}
export E2FSPROGS_FAKE_TIME=$EPOCH
find "$STAGE" -xdev -exec touch -h -d "@$EPOCH" {} +
truncate -s 8G "$OUTPUT"
printf 'label: dos\nlabel-id: 0x6a6b3c6e\nstart=2048, type=83, bootable\n' | sfdisk -q "$OUTPUT"
truncate -s 8191M "$PART"
mkfs.ext4 -q -F -m 0 -i 65536 -U 6a6b3c6e-0f4d-4f5a-9e8a-7a16b37b8f01 \
  -E hash_seed=6a6b3c6e-0f4d-4f5a-9e8a-7a16b37b8f01 -d "$STAGE" "$PART"
dd if="$PART" of="$OUTPUT" bs=1M seek=1 conv=sparse,notrunc status=none
rm -rf "$STAGE" "$PART"
chmod 444 "$OUTPUT"
sha256sum "$OUTPUT" > "$OUTPUT.sha256"
printf 'Template: %s\n' "$OUTPUT"
