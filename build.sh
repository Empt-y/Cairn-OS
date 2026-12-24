#!/bin/sh
# Builds esp/EFI/BOOT/BOOTX64.EFI, which holds the whole system.
#
# Reading real disks needs LCHFS, which is a closed part. If LCHFS is set to the folder that
# has its source, it is built and included. Otherwise the system has a few sample files.
set -e
cd "$(dirname "$0")"
apps=$(for a in apps/*/; do printf -- '-p %s ' "$(basename "$a")"; done)
cargo build --release --target x86_64-unknown-none $apps
files=
if [ -n "$LCHFS" ]; then
    "$LCHFS/cairn-app/build.sh" "$PWD"
    files="--features lchfs"
fi
cargo build --release --target x86_64-unknown-uefi -p kernel $files
mkdir -p esp/EFI/BOOT
cp target/x86_64-unknown-uefi/release/kernel.efi esp/EFI/BOOT/BOOTX64.EFI
ls -l esp/EFI/BOOT/BOOTX64.EFI
