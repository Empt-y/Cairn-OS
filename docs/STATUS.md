# Status

Update this at the end of every session. Last: 2026-12-24.

## Works

UEFI boot, protected kernel memory, containers with slots, fair multitasking,
memory limits, app loading at random addresses, lines between containers,
services that start when needed, devices confined by the IOMMU, a read-only driver for
virtio disks, a shell, power off.
`tests/run.py` passes, in QEMU only. `tests/no_c.py` finds no C in Cairn.

`zstd/` decompresses Zstandard data, which LCHFS uses. Nothing in Cairn calls it yet.
It gives the same data as the reference on every valid stream tried, and
`zstd/tests/against_reference.py` compares the two on damaged ones.

**The rules for messages are proved** with Rattle, from the source that Cairn is built from:
`rattle/prove.sh lines`. `rattle/README.md` says what that covers and what it doesn't. The
memory allocator's logic and the zstd decoder exist in Rattle as twins that agree with the
Rust ones, without proofs.

## Next

1. A file service, and apps that list and show files from an LCHFS disk.
2. Writing files.
3. A first start on a real PC, then an NVMe driver.
4. Rattle: prove `heap` and `elf` in the same way as `lines`.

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
- After a kernel panic, the message goes only to the serial port.
- UK keyboard layout only.
