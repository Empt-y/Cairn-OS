# Starting Cairn on a real PC

Nobody has done this yet. Cairn leaves a real PC's own drives alone: nothing in it can read them or
write to them. It has a driver for NVMe drives, but the kernel only hands it the one that QEMU
emulates, by maker and model. `tests/run.py stick` checks that, with an NVMe drive that says it is
Intel's, and a SATA one. **Drives on USB are another matter:** Cairn has a driver for keyboards on USB, and whoever
controls a USB controller could reach everything that is plugged into it. That driver asks each device what it is, and leaves
all but keyboards and hubs alone. But nothing outside of it enforces that, so unplug USB drives that
you care about. Nothing in Cairn can write to the firmware's settings or to the security
chip either. Cairn runs from memory, and is gone after switching off. What needs care is the PC's
own set-up: **Secure Boot and BitLocker**.

## What you need

- A 64-bit PC with UEFI, and a keyboard. One on USB should work, also behind a hub, and those built into laptops
  mostly do as well (in Windows' Device Manager they are called *Standard PS/2 Keyboard*). If you have several, the
  plainest is the best bet. Bluetooth doesn't work, but a wireless one with its own USB receiver may.
- For a keyboard on USB, **VT-d** has to be on in the firmware's settings (on a PC with an AMD processor, *IOMMU* or *AMD-Vi*).
  Cairn doesn't use USB without it.
- A USB stick of 32 GB or less, with nothing on it that you need.
- **If Windows is on the PC: your BitLocker recovery key,** on paper or on another device. With
  Secure Boot off, Windows may ask for it. Many PCs have BitLocker or *device encryption* on
  without anybody having chosen it. Look at <https://aka.ms/myrecoverykey>. To see whether it
  is the right one, run `manage-bde -protectors -get C:` as administrator: the ID there must be the
  one beside your saved key. Don't go on without it.

## Prepare the stick

1. Unplug other USB drives, and screens other than the PC's own.
2. In Windows, format the stick as **FAT32**. Everything on it is lost, so check the letter twice.
3. Build Cairn (`./build.sh`), and copy the folder `EFI` from `esp` to the top of the stick. The
   file is then at `EFI\BOOT\BOOTX64.EFI`. Look at its date: an old build may still lie there.

## Start it

1. Restart, and enter the firmware's settings (often F2 or Del).
2. Switch **Secure Boot** off.
   - On some PCs, such as Acer's, it is grey until you set a *supervisor password*. Choose a short
     one, and **write it down first**: only a service centre can remove a forgotten one.
   - If there is a setting for an *F12 boot menu*, switch it on.
3. **Change nothing else.** Above all, leave the storage mode (AHCI, RAID, RST, Optane or VMD) as it
   is: Windows may not start with another one. Don't choose *Clear TPM*, *Erase all Secure Boot
   settings* or *Restore factory keys*.
4. Save, open the start menu of the firmware (often F12), and choose the stick.
5. Cairn shows a prompt. Try `hello`, `status`, `files` and `clock`, and answer its question with
   `y`. `off` switches the PC off.

## If something goes wrong

- **The screen stays black, or nothing reacts:** hold the power button for ten seconds. That also
  goes for `off`, if it shows an error instead. Nothing can be lost by it.
- **Small blocks at the top left** show how far the start got. Up to six are orange, one for each
  step, and a red one is a step that failed. When Cairn stops later, the screen says why. In both
  cases a photo helps most.
- **The picture goes dark after the sixth block**, or soon after: then the firmware may not have said that the
  graphics chip still needs memory, and Cairn cut it off. Switch *VT-d* off in the firmware's settings (also
  called *Intel Virtualization Technology for Directed I/O*; on a PC with an AMD processor, *IOMMU* or *AMD-Vi*), and try again. Cairn then starts without
  holding devices back, and `status` says so. Switch it on again afterwards, since Windows may use it.
  This is less likely when the screen hangs on a graphics card of its own, such as Nvidia's: the picture should
  then lie in the card's memory, which the IOMMU doesn't touch. In many laptops with such a card, the built-in screen
  still hangs on Intel's graphics chip. Neither has been tried.
- **The PC restarts by itself:** go to the firmware's settings at once, as below, before Windows
  starts.

- **Typing does nothing:** read the lines above the prompt. They say if Cairn found no keyboard on USB, or couldn't use a
  controller. Wait ten seconds, then pull the keyboard out and put it into another port, if there is one at the
  back of the PC directly. Then try another keyboard. If nothing helps, switch VT-d off as above: Cairn then leaves USB to the firmware, and some
  firmware makes a keyboard on USB look like an older one. A photo of the screen helps in any case.

## Afterwards, before Windows starts

1. Go to the firmware's settings again, and switch **Secure Boot on**. If you set a supervisor
   password for this, remove it by setting an empty one.
2. Take the stick out, and only then let Windows start.

If Windows asks for the recovery key all the same, nothing is lost. Switch off, check that Secure Boot
is on, and try again, or type in the key.

## What isn't known yet

- **Whether keyboards on USB work on a real PC.** The driver was tried with QEMU's two controllers, and on an imitation that is
  stricter and has what those in real PCs have and QEMU's lack. Both were made from the same reading of the specification.
- Whether the picture, the clock's speed and switching off work outside of
  emulators.
- **Whether devices are held back.** On a PC with Intel's VT-d or AMD's IOMMU, Cairn lets devices reach only the memory
  that the firmware says they need. This was only tried in QEMU, with a table like that of a real PC.
  The last line of `status` says how it went. Please note it down. Without an IOMMU, or with it switched off, devices aren't held
  back, so don't plug in any that you don't trust.
