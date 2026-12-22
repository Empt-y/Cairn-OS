# Status

Update this at the end of every session. Last: 2026-12-22.

## Works

UEFI boot, protected kernel memory, containers with slots, fair multitasking,
memory limits, app loading at random addresses, shell, six apps in all, power off.
`tests/run.py` passes, in QEMU only.

## Next

1. Messages between containers, so that a service can be a container.
2. Find devices on PCI, and an NVMe or virtio disk driver in a container. A driver
   needs its device's memory as a slot. A device can write anywhere in RAM unless
   an IOMMU stops it, so decide how to handle that first.
3. Read a file from LCHFS.

## Known gaps

- Never run on a real PC. It needs Secure Boot off, and a keyboard that the
  firmware presents as PS/2; there is no USB driver.
- One processor.
- Nothing is saved: no disk access at all.
- Apps come built into the kernel, unsigned.
- Any app with the screen can imitate the shell's messages, and could keep writing
  after it was started in the background.
- A serious bug in the kernel could switch off memory protection. The guard
  (stage 4) is meant to stop that.
- No defence against processor side channels such as Meltdown or Spectre. On
  processors with Meltdown, an app may be able to read kernel memory.
- After a kernel panic, the message goes only to the serial port.
- UK keyboard layout only.
