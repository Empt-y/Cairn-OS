# Status

Update this at the end of every session. Last: 2026-12-22.

## Works

UEFI boot, protected kernel memory, containers with slots, fair multitasking,
memory limits, app loading at random addresses, messages between containers,
services that start when needed, shell, nine apps in all, power off.
`tests/run.py` passes, in QEMU only.

## Next

1. Decide how to keep a device from writing anywhere in memory. On a PC with an
   IOMMU, set it up first. Without one, a driver has to be trusted with the devices
   that it controls: say so in the interface, and keep such drivers few.
2. Find devices on PCI. Start with the virtio disk, which is simple and which QEMU
   offers, and then NVMe, which real PCs have.
3. A disk driver as a service. It needs new kinds of slot: a device's registers,
   memory that the device may use, and its interrupts.
4. Read a file from LCHFS.

## Known gaps

- Never run on a real PC. It needs Secure Boot off, and a keyboard that the
  firmware presents as PS/2; there is no USB driver.
- One processor.
- Nothing is saved: no disk access at all.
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
