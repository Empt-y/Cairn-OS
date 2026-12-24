#!/bin/bash
# disk.sh FILE: puts Cairn on a small disk image that UEFI computers can start from.
# FILE ends in .vhdx for Hyper-V, or in .img for a plain image. Needs mtools, dosfstools and,
# for .vhdx, qemu-img. Run build.sh first.
set -euo pipefail
file=$(realpath -m "${1:?which file?}"); cd "$(dirname "$0")/.."; work=$(mktemp -d); trap 'rm -r "$work"' EXIT
truncate -s 64M $work/disk
printf 'label: gpt\nstart=2048, size=126976, type=C12A7328-F81F-11D2-BA4B-00A0C93EC93B\n' | sfdisk -q $work/disk
mkfs.vfat --offset 2048 -F 32 -s 1 $work/disk 63488 > /dev/null
mmd -i $work/disk@@1M ::/EFI ::/EFI/BOOT; mcopy -i $work/disk@@1M esp/EFI/BOOT/BOOTX64.EFI ::/EFI/BOOT/
[[ $file == *.vhdx ]] && { qemu-img convert -O vhdx -o subformat=dynamic $work/disk $work/new; mv $work/new $work/disk; }
cat $work/disk > "$file" # without gaps: Hyper-V refuses files that have them
