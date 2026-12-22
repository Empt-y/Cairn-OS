# Cairn

An operating system written from scratch by AI, in which every app runs in its
own container. Start with [the design](docs/DESIGN.md), then
[what works and what comes next](docs/STATUS.md).

## Build and run

On Linux or WSL, with [Rust](https://rustup.rs), QEMU and OVMF (its UEFI firmware):

    ./build.sh
    qemu-system-x86_64 -machine q35 -cpu max -m 256 -bios /usr/share/ovmf/OVMF.fd \
        -device intel-iommu,intremap=on -drive format=raw,file=fat:rw:esp

To give it a disk to read, add a copy of any raw image:

        -drive if=none,id=disk,format=raw,readonly=on,file=copy.img \
        -device virtio-blk-pci,drive=disk,disable-legacy=on,iommu_platform=on

`python3 tests/run.py` tests it, in about six minutes.

## Layout

| Folder | Contents |
|---|---|
| `hal/` | The hardware layer, where `unsafe` lives |
| `kernel/` | Containers, requests, app loading, screen and keyboard. Safe Rust |
| `abi/` | Every request that an app can make |
| `virtio/` | The disk driver's workings. Safe Rust |
| `zstd/` | Unpacks Zstandard data, which LCHFS stores. Safe Rust |
| `rattle/` | Parts of Cairn in Rattle, compared with the Rust ones |
| `heap/` | The memory allocator that the kernel and apps share |
| `rt/` | The library that apps are written with |
| `apps/` | The apps. `hello` is the shortest example, and `notebook` shows a service |
