#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
set -eu
ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
ROOTFS=${1:?usage: build-template.sh ROOTFS KERNEL_IMAGE OUTPUT.img [AGENT_PUB [ROOT_PUB]]}
KERNEL=${2:?kernel Image required}
OUTPUT=${3:?output image required}
AGENT_PUB=${4:-}
ROOT_PUB=${5:-}
ROOT_HASH_FILE=${6:-}
AGENT_HASH_FILE=${7:-}
DISK_GIB=${AGENT_VM_DISK_SIZE_GIB:-16}
case "$DISK_GIB" in
    ''|*[!0-9]*|0) echo 'AGENT_VM_DISK_SIZE_GIB must be a positive integer' >&2; exit 2 ;;
esac
if [ ! -f "$ROOTFS/etc/alpine-release" ] && [ ! -f "$ROOTFS/etc/agent-packages.txt" ]; then
    echo 'rootfs is not an agent-VM template rootfs: need Alpine release or the recorded package manifest' >&2
    exit 1
fi
[ -x "$ROOTFS/usr/local/bin/agent-control" ] || { echo 'rootfs lacks agent-control' >&2; exit 1; }
[ -x "$ROOTFS/usr/lib/ssh/sftp-server" ] || { echo 'rootfs lacks native OpenSSH sftp-server' >&2; exit 1; }
[ -f "$OUTPUT" ] && { echo 'refusing to overwrite output' >&2; exit 1; }
STAGE="$OUTPUT.rootfs.tmp"
PART="$OUTPUT.partition.tmp"
rm -rf "$STAGE" "$PART"
cp -a "$ROOTFS" "$STAGE"
mkdir -p "$STAGE/boot/extlinux" "$STAGE/home/agent/.ssh" "$STAGE/root/.ssh" \
  "$STAGE/usr/local/bin" "$STAGE/etc/init.d" "$STAGE/etc/ssh/sshd_config.d" \
  "$STAGE/etc/profile.d"
install -m 755 "$ROOT/guest/agent-control" "$STAGE/usr/local/bin/agent-control"
install -m 755 "$ROOT/guest/agent-control-openrc" "$STAGE/etc/init.d/agent-control"
install -m 755 "$ROOT/guest/agent-growdisk" "$STAGE/usr/local/bin/agent-growdisk"
install -m 755 "$ROOT/guest/agent-growdisk-openrc" "$STAGE/etc/init.d/agent-growdisk"
install -m 755 "$ROOT/guest/agent-firstboot" "$STAGE/etc/init.d/agent-firstboot"
install -m 644 "$ROOT/guest/sshd-agent.conf" "$STAGE/etc/ssh/sshd_config.d/agent.conf"
install -m 644 "$ROOT/guest/agent-environment.sh" "$STAGE/etc/profile.d/agent-environment.sh"
install -m 755 "$ROOT/guest/agent-fstrim" "$STAGE/usr/local/bin/agent-fstrim"
install -m 755 "$ROOT/guest/win7-check" "$STAGE/usr/local/bin/win7-check"
install -m 755 "$ROOT/guest/agent-chroot-prepare" "$STAGE/usr/local/bin/agent-chroot-prepare"
install -m 755 "$ROOT/guest/agent-cross" "$STAGE/usr/local/bin/agent-cross"
install -m 755 "$ROOT/guest/chroot-tool" "$STAGE/usr/local/bin/chroot-tool"
CHROOT_BINDS=
# The mingw chroot (when the builder prepared one) carries the Windows cross toolchain.
# Its binaries are glibc programs and this rootfs is musl, so they are reached through
# chroot(1) — a wrapper that keeps the ordinary command names for users and CMake.
if [ -d "$STAGE/opt/debian-mingw/usr/bin" ]; then
    mkdir -p "$STAGE/opt/mingw"
    install -m 644 "$ROOT/image/mingw/toolchain-x86_64-w64-mingw32.cmake"         "$STAGE/opt/mingw/toolchain-x86_64-w64-mingw32.cmake"
    for tool in gcc g++ ar ranlib strip objdump nm size windres dlltool; do
        ln -sf chroot-tool "$STAGE/usr/local/bin/x86_64-w64-mingw32-$tool"
    done
    # The chroot sees host files at the same absolute paths (agent-chroot-prepare).
    for path in /tmp /var/tmp /root /home /opt; do
        mkdir -p "$STAGE/opt/debian-mingw$path"
        CHROOT_BINDS="$CHROOT_BINDS$path /opt/debian-mingw$path none bind,nofail 0 0
"
    done
fi
cp "$KERNEL" "$STAGE/boot/Image"
cat > "$STAGE/boot/extlinux/extlinux.conf" <<'EOF'
DEFAULT agent
PROMPT 0
TIMEOUT 10
LABEL agent
  MENU LABEL Agent Linux
  LINUX /boot/Image
  APPEND root=/dev/nvme0n1p1 rw rootflags=discard console=ttyS0
EOF
cat > "$STAGE/etc/fstab" <<'EOF'
/dev/nvme0n1p1 / ext4 rw,relatime,discard 0 1
EOF
# The kernel mounts root itself, so the discard option has to come from the command
# line; the fstab entry covers remounts, fsck ordering and a root that is re-mounted
# by hand. The chroot binds are static mounts, not a service: no daemon, no wakeups.
if [ -n "$CHROOT_BINDS" ]; then
    printf '%s' "$CHROOT_BINDS" >> "$STAGE/etc/fstab"
fi
# Swap belongs here, not in provisioning: this block owns /etc/fstab and rewrites it from scratch,
# so an entry appended during provisioning is simply thrown away (that is how the first attempt at
# this failed — the file existed on the work disk, /proc/swaps stayed empty).
if [ -f "$STAGE/etc/agent-swap-mib" ] && [ "$(cat "$STAGE/etc/agent-swap-mib")" -gt 0 ]; then
    printf '/swapfile none swap sw,discard 0 0\n' >> "$STAGE/etc/fstab"
fi
# RVVM's user-mode NAT runs a DHCP server on its own subnet, so the guest configures
# the single emulated NIC the normal way. Without this file OpenRC's networking service
# fails, the guest has no address, and the host can never verify the control channel.
cat > "$STAGE/etc/network/interfaces" <<'EOF'
auto lo
iface lo inet loopback

auto eth0
iface eth0 inet dhcp
EOF
cat > "$STAGE/etc/inittab" <<'EOF'
::sysinit:/sbin/openrc sysinit
::sysinit:/sbin/openrc boot
::wait:/sbin/openrc default
# The local serial console is the VM owner's root rescue channel.
ttyS0::respawn:/bin/sh
::ctrlaltdel:/sbin/reboot
::shutdown:/sbin/openrc shutdown
EOF
if [ -n "$AGENT_PUB" ]; then
    install -m 600 "$AGENT_PUB" "$STAGE/home/agent/.ssh/authorized_keys"
fi
if [ -n "$ROOT_PUB" ]; then
    install -m 600 "$ROOT_PUB" "$STAGE/root/.ssh/authorized_keys"
fi
for account in root agent; do
    if [ "$account" = root ]; then HASH_FILE=$ROOT_HASH_FILE; else HASH_FILE=$AGENT_HASH_FILE; fi
    if [ -n "$HASH_FILE" ]; then
        ACCOUNT=$account HASH_FILE=$HASH_FILE python3 - "$STAGE" <<'PY'
from pathlib import Path
import os, sys
root = Path(sys.argv[1]); account = os.environ["ACCOUNT"]
value = Path(os.environ["HASH_FILE"]).read_text().strip()
if not value.startswith("$") or "\n" in value or ":" in value:
    raise SystemExit("password hash must be a single crypt hash")
path = root / "etc/shadow"
lines = path.read_text().splitlines()
lines = [f"{account}:{value}:20300:0:99999:7:::" if line.startswith(account + ":") else line for line in lines]
path.write_text("\n".join(lines) + "\n")
os.chmod(path, 0o600)
PY
    fi
done
chmod 700 "$STAGE/home/agent/.ssh" "$STAGE/root/.ssh"
chown -R 1000:1000 "$STAGE/home/agent"
if [ ! -e "$STAGE/opt/agent-apk-cache/APKINDEX.tar.gz" ]; then
    : > "$STAGE/etc/apk/repositories"
fi
# agent-control reports this through the health channel; without it the host shows "unknown".
if [ -f "$ROOTFS/etc/alpine-release" ]; then
    printf 'alpine-%s
' "$(cat "$ROOTFS/etc/alpine-release")" > "$STAGE/etc/agent-image-release"
fi
rm -f "$STAGE"/etc/ssh/ssh_host_*
EPOCH=${SOURCE_DATE_EPOCH:-0}
export E2FSPROGS_FAKE_TIME=$EPOCH
find "$STAGE" -xdev -exec touch -h -d "@$EPOCH" {} +
truncate -s "${DISK_GIB}G" "$OUTPUT"
# The partition UUID has to be pinned as well as the disk label id: sfdisk generates a
# random one per run, which changes the partition array, its CRC and the GPT header CRC
# — two builds of the same rootfs then differ in the first bytes of the image.
printf 'label: gpt\nlabel-id: 6A6B3C6E-0F4D-4F5A-9E8A-7A16B37B8F01\nstart=2048, type=0FC63DAF-8483-4772-8E79-3D69D8477DE4, uuid=6A6B3C6E-0F4D-4F5A-9E8A-7A16B37B8F02\n' | sfdisk -q "$OUTPUT"
# Size the filesystem from the partition sfdisk actually created. Deriving it from
# the disk size is wrong: the tail is reserved for the backup GPT, so the fs ends
# up 1 MiB larger than the partition and the guest kernel refuses to mount it
# (EXT4-fs: bad geometry).
TABLE=$(sfdisk -d "$OUTPUT")
START=$(printf '%s\n' "$TABLE" | sed -n 's/.*start=[[:space:]]*\([0-9][0-9]*\).*/\1/p' | head -1)
SECTORS=$(printf '%s\n' "$TABLE" | sed -n 's/.*size=[[:space:]]*\([0-9][0-9]*\).*/\1/p' | head -1)
[ -n "$START" ] && [ -n "$SECTORS" ] || { echo 'cannot read back the partition table' >&2; exit 1; }
[ $((START % 2048)) -eq 0 ] || { echo 'partition start is not 1 MiB aligned' >&2; exit 1; }
truncate -s "$((SECTORS * 512))" "$PART"
mkfs.ext4 -q -F -m 0 -i 65536 -U 6a6b3c6e-0f4d-4f5a-9e8a-7a16b37b8f01 \
  -E hash_seed=6a6b3c6e-0f4d-4f5a-9e8a-7a16b37b8f01 -d "$STAGE" "$PART"
dd if="$PART" of="$OUTPUT" bs=1M seek=$((START / 2048)) conv=sparse,notrunc status=none
rm -rf "$STAGE" "$PART"
chmod 444 "$OUTPUT"
sha256sum "$OUTPUT" > "$OUTPUT.sha256"
printf 'Template: %s (%s GiB)\n' "$OUTPUT" "$DISK_GIB"
