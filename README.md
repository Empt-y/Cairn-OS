# Cairn OS

An operating system designed from the ground up by AI, and written by it too: the
kernel, the drivers and the apps. It aims to be safe by construction and easy to use
without a manual.

It is an early hobby project. Today it boots to a shell in QEMU and Hyper-V, on 64-bit PCs with
UEFI. It has never run on a real PC; [here is how to try](docs/REAL_PC.md).

## How it is designed

**Every app runs in a container.** There is no other way to run one, and that includes
the shell, the services and the drivers. A container has its own memory and a set of
numbered slots, which hold everything it may use: the screen, the clock, a line to a
service. It can't even name what it wasn't given, and the shell asks you before it
gives an app anything beyond the screen and keyboard.

**Naming a file is the permission to open it.** `show Letters/hello.txt` lets that app read that
file, and nothing else. An app that is given a folder can't get out of it, and when the app
ends, whatever it opened is closed, even if it passed it on.

**The kernel is small and memory safe.** Cairn is written in Rust, and `unsafe` is
forbidden outside the few crates that can't do without it. There is no C or C++ in it, and
there are no third-party crates. Parts are also being written in
[Rattle](https://github.com/anthropics/rattle), a language whose code can be proved
correct, which is to replace Rust wherever it can. The rules for messages between apps are
the first part that is proved: an answer reaches only the app that asked, a line that is cut
is cut for everyone, and no app gets one that nobody gave it. So are the rules for who may do
what with which file.

**Drivers are apps too.** The PC's IOMMU limits each device to the memory that its driver
shares with it. If a driver or its device reaches for more, it is stopped, and
everything else carries on.

**Cryptography is post-quantum.** Nothing may rest on RSA or elliptic curves alone.

## The file system

Cairn's main file system will be LCHFS, a separate project that is not in this repository. Its
licence is the AGPL 3.0, and its source isn't public yet. It is a log-structured file system that
finds data by its content:

- Files are split into chunks, and each chunk is known by its BLAKE3 hash. The hash is
  the chunk's address, and it also proves that the chunk is undamaged. Identical chunks
  are stored once.
- Nothing is overwritten in place. New data goes at the end of a log, and then a small
  record switches to the new version of the whole tree. After a crash, the last complete
  version is still there.
- A snapshot is only a note of an earlier version, so making one copies nothing.
- Chunks are compressed with Zstandard, and a disk can be encrypted.

Cairn can read such disks, and `edit` can save over a file on one and make new ones. You can make folders,
rename and delete. The part that understands these disks is an app in a container of its own,
which can reach the disk and the clock and nothing else. Who may open or change which file is
decided outside of it, in this repository. Without it, as in a build from this repository, Cairn
has a few sample files instead.

## Planned

- **A hypervisor beneath the kernel.** A very small guard, inspired by the PlayStation 5's,
  that keeps the protections on even if the kernel itself has a serious bug.
- **A container for Linux apps,** in the style of WSL, so that existing software can run
  without weakening the rest of the system.
- **A container for local AI.** Built in, for running AI models on your own machine, and
  detachable from the rest of the system.

[The guide](docs/GUIDE.md) shows how to use Cairn. [The design](docs/DESIGN.md) has the reasons and the stages, and [the status](docs/STATUS.md)
says what works, what comes next and what is known to be missing.

## Build and run

On Linux or WSL, with [Rust](https://rustup.rs), QEMU and OVMF (its UEFI firmware):

    ./build.sh
    qemu-system-x86_64 -machine q35 -cpu max -m 256 -bios /usr/share/ovmf/OVMF.fd \
        -device intel-iommu,intremap=on -drive format=raw,file=fat:rw:esp

To give it a disk to read, add a copy of any raw image:

        -drive if=none,id=disk,format=raw,readonly=on,file=copy.img \
        -device virtio-blk-pci,drive=disk,disable-legacy=on,iommu_platform=on

Or make it an NVMe drive, with `-device nvme,drive=disk,serial=1` as the last line. Cairn uses only
drives that QEMU emulates. Those of a real PC stay out of its reach.

`python3 tests/run.py` tests it, in about one minute.

## Layout

| Folder | Contents |
|---|---|
| `hal/` | The hardware layer, where `unsafe` lives |
| `kernel/` | Containers, requests, app loading, screen and keyboard. Safe Rust |
| `lines/` | Who may ask whom, and who gets the answer. Safe Rust, proved with Rattle |
| `abi/` | Every request that an app can make |
| `permits/` | Who may do what with which file. Safe Rust, proved with Rattle |
| `finish/` | When a file counts as saved, also after a crash. Safe Rust, proved with Rattle. `desk` and `samples` keep to it |
| `filing/` | What apps, `desk` and the reader say to each other, and how names are shown. Safe Rust |
| `disks/` | The disk driver's workings, for virtio and NVMe drives. Safe Rust |
| `usb/` | What USB keyboards and controllers say, for the driver in `apps/keyboard`, and its tests. Safe Rust |
| `zstd/` | Unpacks Zstandard data, which LCHFS stores. Safe Rust |
| `rattle/` | Proofs, and parts of Cairn in Rattle, compared with the Rust ones |
| `blocks/` | The rules of the memory allocator: what is given out, and what is free. Safe Rust, proved with Rattle |
| `heap/` | The memory allocator that the kernel and apps share. Reads and writes for `blocks` |
| `elf/` | The rules for loading an app. Safe Rust, proved with Rattle |
| `rt/` | The library that apps are written with |
| `apps/` | The apps. `hello` is the shortest example, and `notebook` shows a service |

## Licence

Cairn is under the [Apache 2.0](LICENSE) licence. LCHFS is not part of it: it has a licence of its
own, the AGPL 3.0. Cairn built from this repository alone has nothing of LCHFS in it. Whoever
passes on a build that includes LCHFS has to follow the AGPL for the whole of it, which means
offering its source, Cairn's included. Cairn's own code stays under Apache 2.0 all the same.
