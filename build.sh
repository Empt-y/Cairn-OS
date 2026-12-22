#!/bin/sh
# Builds esp/EFI/BOOT/BOOTX64.EFI, which holds the whole system.
set -e
cd "$(dirname "$0")"
apps=$(for a in apps/*/; do printf -- '-p %s ' "$(basename "$a")"; done)
cargo build --release --target x86_64-unknown-none $apps
cargo build --release --target x86_64-unknown-uefi -p kernel
mkdir -p esp/EFI/BOOT
cp target/x86_64-unknown-uefi/release/kernel.efi esp/EFI/BOOT/BOOTX64.EFI
ls -l esp/EFI/BOOT/BOOTX64.EFI
