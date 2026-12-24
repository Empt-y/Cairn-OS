# Status

Update this at the end of every session. Last: 2026-12-24.

## Works

UEFI boot, protected kernel memory, containers with slots, fair multitasking,
memory limits, app loading at random addresses, lines between containers,
services that start when needed, devices confined by the IOMMU, a read-only driver for
virtio disks, files and folders that are handed to apps one at a time, a shell, power off.
`tests/run.py` passes in QEMU. Cairn also runs in Hyper-V (`tests/hyperv.ps1`, tried by hand). `tests/no_c.py` finds no C in Cairn.

**Cairn reads LCHFS disks**, with the closed file service: `LCHFS=folder ./build.sh` includes it.
A disk made and filled on Linux in the normal way, with 12,667 files, folders and links and one
file of 1.4 GB, reads the same in Cairn as on Linux. On damaged ones, what was damaged was named,
and all the rest was right. Without that service, `samples` has a few files to try things with.

`zstd/` decompresses Zstandard data, which LCHFS uses. The file service has a copy of it.
It gives the same data as the reference on every valid stream tried, and
`zstd/tests/against_reference.py` compares the two on damaged ones.

**The rules for messages are proved** with Rattle, from the source that Cairn is built from:
`rattle/prove.sh lines`. `rattle/README.md` says what that covers and what it doesn't. The
memory allocator's logic and the zstd decoder exist in Rattle as twins that agree with the
Rust ones, without proofs.

## Next

1. Writing files.
2. A first start on a real PC, then an NVMe driver.
3. Rattle: prove the rules in `filing`, then `heap` and `elf`, in the same way as `lines`.

## Known gaps

- Never run on a real PC. It needs Secure Boot off, and a keyboard that the
  firmware presents as PS/2; there is no USB driver.
- One processor.
- Nothing is saved: the disk can only be read.
- **A rogue driver can reset the machine under QEMU 8.2**, by having its device send an
  old-format interrupt. Cairn turns that format off, as Intel's VT-d rules allow, but
  this QEMU ignores the setting. Not yet confirmed on real hardware. Try a newer QEMU.
- Only Intel's IOMMU is supported, not AMD's, and only one unit of it.
- On a real PC, cutting off devices at start may stop what the firmware does behind
  the scenes, such as making a USB keyboard look like PS/2.
- Apps come built into the kernel, unsigned.
- **The file service is trusted with all files.** It can't write, and has no line to anything but
  the disk service. But it could give one app the contents of another file, and nobody outside
  can check its source.
- It answers one question at a time. On a damaged or prepared disk one can take a moment, and
  everybody else waits for that long.
- What an app in the background was handed is taken back at your next command after it ended,
  not at once. The same goes for any app if the service is busy at that moment.
- An app that was given a folder can keep what it read, and pass on the contents. While it runs,
  whatever it passed a line to can use that line as well.
- A disk is opened by reading all that is written on it, which takes seconds or, for a large
  one, minutes. More than 4 GB in use, or about 50,000 files, are too much. It says so then.
- Text files are taken for UTF-8, and what isn't plain English shows as `?`.
- An app that sets no time limit waits for as long as a service takes. The apps here set
  none for `notes` and `disk`. Ctrl+C ends the wait.
- A service answers the oldest question first. An app that keeps asking makes others that use
  the same service wait for one of its questions each time, and that time comes out of
  their turn.
- An app may start 15 others. Four such apps can still take every place, but only you can
  start four.
- Text is limited to 1 ms at a time, but redrawing a large screen comes on top. Not measured
  on a real PC.
- The first time that a device is used, one page is kept for its bus for good.
- The rules for turns are tested, not proved.
- Memory shared with a device is read as if nobody else could change it. The disk driver
  copies what it needs first, but nothing makes it.
- A service's restart after a crash was tested by hand, not in `tests/run.py`.
- Any app with the screen can imitate the shell's messages, and could keep writing
  after it was started in the background.
- A serious bug in the kernel could switch off memory protection. The guard
  (stage 4) is meant to stop that.
- No defence against processor side channels such as Meltdown or Spectre. On
  processors with Meltdown, an app may be able to read kernel memory.
- When the kernel has to stop, the screen says why. It can't if the firmware offers no screen
  with 32-bit colours, or if a fault strikes in the short time between the firmware's own
  handling of faults and ours. An app with the screen could show a fake of this message.
- In Hyper-V, the keyboard and the disk don't work: both are of a kind that only Hyper-V has.
  Type through the serial port there.
- The clock's speed is measured once, at start. In a virtual machine on a very busy computer it
  can still come out too slow, by 7% in one of seven tries.
- It needs about 80 MB of memory to start. Every app that comes built into the kernel adds to
  that.
- Untested, since QEMU can't show it: faster drawing through write-combining, firmware that
  asks to keep the older interrupt mode, and firmware that leaves the IOMMU's queue on.
- UK keyboard layout only.
