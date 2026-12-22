# Status

Update this at the end of every session. Last: 2026-12-22.

## Works

UEFI boot, protected kernel memory, containers with slots, fair multitasking,
memory limits, app loading at random addresses, messages between containers,
services that start when needed, devices confined by the IOMMU, a read-only driver
for virtio disks, shell, twelve apps in all, power off.
`tests/run.py` passes, in QEMU only.

## Next

1. Read a file from LCHFS.
2. An NVMe driver, for real PCs.
3. Rattle: build AnTT and its first-stage compiler, and try it on `heap`. The owner
   has to approve the build where auto mode blocks it.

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
- A client waits for as long as a service takes. Ctrl+C is the only way out.
- A service's restart after a crash was tested by hand, not in `tests/run.py`.
- Any app with the screen can imitate the shell's messages, and could keep writing
  after it was started in the background.
- A serious bug in the kernel could switch off memory protection. The guard
  (stage 4) is meant to stop that.
- No defence against processor side channels such as Meltdown or Spectre. On
  processors with Meltdown, an app may be able to read kernel memory.
- After a kernel panic, the message goes only to the serial port.
- UK keyboard layout only.
