#!/usr/bin/env bash
# Writes a stick image to a USB drive. Everything on the drive is lost.
#
#   stick/write-usb.sh IMAGE /dev/sdX
#
# Refuses anything that is not a whole USB disk, that is too small, or that holds a mounted
# filesystem of the running system.
set -euo pipefail

usage() { sed -n '2,/^set -euo/{/^set -euo/d;s/^# \{0,1\}//;p}' "$0"; }
die() { echo "error: $*" >&2; exit 1; }
if (( $# == 1 )) && [[ $1 == -h || $1 == --help ]]; then
    usage
    exit 0
fi
(( $# == 2 )) || { usage >&2; exit 1; }
IMG=$1; DEV=$2
[[ -f $IMG ]] || die "$IMG not found"
[[ -b $DEV ]] || die "$DEV is not a block device"
DEV=$(readlink -f "$DEV")

read -r type tran size < <(lsblk -bdno TYPE,TRAN,SIZE "$DEV")
[[ $type == disk ]] || die "$DEV is a $type, not a whole disk"
[[ $tran == usb ]] || die "$DEV is not a USB drive (transport: ${tran:-none})"
img_size=$(stat -c %s "$IMG")
(( size >= img_size )) || die "$DEV holds $(( size >> 30 )) GiB, the image needs $(( (img_size + (1 << 30) - 1) >> 30 )) GiB"
for mp in / /boot /boot/efi /home; do
    src=$(findmnt -no SOURCE "$mp" 2> /dev/null) || continue
    [[ $(lsblk -no PKNAME "$src" 2> /dev/null | head -n 1) == "${DEV#/dev/}" ]] && die "$DEV holds $mp of this system"
done

echo "About to erase $DEV: $(lsblk -dno SIZE,VENDOR,MODEL "$DEV" | tr -s ' ')"
lsblk -no NAME,SIZE,FSTYPE,LABEL,MOUNTPOINTS "$DEV" | sed 's/^/    /'
read -r -p "Type the device name (${DEV#/dev/}) to continue: " answer
[[ $answer == "${DEV#/dev/}" ]] || die "not confirmed"

while read -r part; do
    sudo umount "/dev/$part" 2> /dev/null || true
done < <(lsblk -rno NAME "$DEV" | tail -n +2)
[[ -z $(lsblk -rno MOUNTPOINTS "$DEV" | tr -d '\n') ]] || die "$DEV still has mounted filesystems"

# dsync: every block is on the drive before the next one starts, so the progress line shows
# what the drive has taken. "direct" alone is not enough: the dd of uutils coreutils switches
# it off around each write, counts blocks as copied while they are still in RAM, and then
# sits silent in the final flush.
sudo dd if="$IMG" of="$DEV" bs=4M oflag=direct,dsync conv=fsync status=progress
sync
echo "Verifying"
sudo blockdev --flushbufs "$DEV"       # drop the cached copy: the comparison must read the drive
sudo cmp -n "$img_size" "$IMG" "$DEV" || die "$DEV does not match the image after writing"
# After the comparison: moving the backup partition table to the end of the drive also
# rewrites the header in sector 1.
sudo sgdisk -e "$DEV" > /dev/null
sync
echo "Done: $DEV was read back and matches the image. It can be unplugged."
