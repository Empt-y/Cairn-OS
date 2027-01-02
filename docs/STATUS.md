# Status

Update this at the end of every session. Last: 2027-01-02.

## Works

UEFI boot, protected kernel memory, containers with slots, fair multitasking,
memory limits, app loading at random addresses, lines between containers,
services that start when needed, devices confined by the IOMMU, a driver for
virtio and NVMe disks, files and folders that are handed to apps one at a time, a shell, power off.
`tests/run.py` passes in QEMU. Cairn also runs in Hyper-V (`tests/hyperv.ps1`, tried by hand). `tests/no_c.py` finds no C in Cairn.
GitHub runs `build.sh` and both of these on every push and pull request (`.github/workflows/checks.yml`),
but not the Rattle proofs, LCHFS or Hyper-V. Without KVM, `machines` in `tests/run.py` can't pass.

**Cairn reads LCHFS disks**, with the file service from that project: `LCHFS=folder ./build.sh` includes it.
A disk made on Linux with 14,987 files, folders and links reads the same in Cairn as on Linux.
On damaged ones, what was damaged was named, and all the rest was right. A disk with 59,000 files
and 8 GB gives its first answer in 0.04 seconds, and the service needs 3 MB for that.
Without that service, `samples` has a few files to try things with.

**A text editor that saves, on LCHFS disks too**: `edit Letters/hello.txt` opens the file, Ctrl+S
saves it, and whoever opens it next gets the new text. On a disk it stays. In the samples it lasts
until Cairn restarts or `samples` ends, since that has nothing but memory. This was tried in QEMU
on disk images only, with a test in the LCHFS repository. After 151 power cuts around saves, each
file was the old or the new text, whole, and whatever had been confirmed was there. It was also
tried with services that were stopped or crashed, a drive that failed or stalled in the middle of
a save, a damaged disk, a full one, and 30 saves in a row on a small one. Reading alone writes
nothing. Alone, `edit` still has a practice text and keeps nothing. Its text (`text/`), its keys
and picture (`editor/`) and the screen's rows (`terminal/`) are crates of their own that run on
any computer. An app draws whole rows with the request ROW, and what it drew last goes when
somebody writes in the ordinary way.

**`edit` makes new files too**, if you name one that isn't there, and with Ctrl+N it saves the text under a new
name in the same folder. It never replaces what has the name already. Tried in the same way on LCHFS disks:
after 136 power cuts while files were made, each was there whole or not at all, and was there once that had been
confirmed. Also on a full disk, a damaged one, and with a drive that failed. `finish` didn't change for this.

**Folders can be made, and files and folders renamed and deleted**: `newfolder Photos/Summer`, `rename Photos/cat.jpg`,
`delete Photos/cat.jpg`. Each of the three apps has a right of its own to one name, and the shell asks before
anything is deleted. A rename stays in the same folder and never replaces anything, and only an empty folder can be
deleted. Who may do which of these is proved. Tried on LCHFS disks in QEMU, and compared with what Linux finds
there: with things of all kinds, services that were stopped or crashed in between, a full disk, a damaged one, a
drive that failed at each step, and 248 power cuts. Each change was there whole or not at all, and was there
once that had been confirmed. `finish` didn't change for this either.

**507 letters**, in the crate `font/`: Latin for most of Europe, Greek and Cyrillic. The screen, `show`
and `edit` have them, and `edit` treats them like any other letter. What the font lacks is a `?`, or
an empty box if an app draws it, and stays protected in `edit`. `samples` has a short letter in 33
languages. An AI wrote them, and nobody who grew up with the language has read them. Still missing:
typing these letters, showing them in file names, and accents that are stored as a sign of their own.

An app and all that it started end in one step. For 16 small apps in QEMU that took up to
0.5 ms, of which 0.06 ms for their lines. An app with all of its 4 MB took up to 0.16 ms.

**A driver for NVMe drives**, in `disks/`, beside the one for virtio. It reads and writes QEMU's NVMe
drive, also with pieces of 4096 bytes, with a small limit for each request, and divided into parts. A
rogue driver can't get out with it. **Cairn doesn't touch the drives of a real PC**: the kernel
hands out only drives on a short list (`OURS` in `hal/src/pci.rs`), which has QEMU's two. `tests/run.py
stick` has an NVMe drive that says it is Intel's, and neither reads nor writes it. With that
make on the list, the same test fails, as it should. Saving on LCHFS disks was tried with it too, by the
test in the LCHFS repository: after 151 power cuts, each file was whole, the old or the new one.

**Devices are held back on PCs with several Intel IOMMUs, and without a drive for Cairn too.** What the
firmware says its devices still need, they keep, and nobody else gets it. `tests/run.py units` tries this in
QEMU with a changed firmware table: devices that copy memory on command reach what they were given and
nothing else. QEMU has only one IOMMU, so the second is a stand-in that answers commands and stops nothing. The
test reads what Cairn wrote for it. Never tried on real hardware. `status` says whether devices are held back.

**AMD's IOMMU works in the same way** (`hal/src/iommu/amd.rs`): several of them, what the firmware says its devices
still need, and no drive needed. The tests for drives, rogue drivers and late answers also run on a PC that QEMU gives
AMD's IOMMU, and `tests/run.py amd_units` does what `units` does for Intel's. They need QEMU 10.2 or newer, and are
left out with a note otherwise. GitHub's has it. Never tried on real hardware, and there is no AMD PC to try it on.

**Keyboards on USB work, in QEMU.** Cairn starts a driver (`apps/keyboard`) for each USB controller of the kind called xHCI. It finds
keyboards that are there from the start or plugged in later, also behind hubs, and reads them as the older kind, which
works as before. `tests/run.py keyboards` tries it on PCs without an older keyboard: several controllers, hubs in a row, keys that are held, Ctrl+C,
plugging in and out, and a driver that crashes. `usb_kept` does so where the firmware says that the
controller needs some memory. Since QEMU's controllers are simple, `usb/tests/driver.rs` runs the same driver on an imitation that is strict about the
specification and can do more: larger tables, memory of the controller's own, firmware that has to let go or never
does, slow keyboards behind fast hubs, refusals, faults on the way, and devices that say anything at all. Never tried on real hardware.

**A start that went wrong can be done differently the next time.** Before anything else, Cairn asks for four seconds: P for a picture that went
dark, K for a keyboard that did nothing, V if it stopped before the sixth block. `tests/run.py choices` tries them with nothing but a keyboard on
USB, and with graphics that have an IOMMU of their own. `amd_choices` does P for AMD's. `docs/REAL_PC.md` says when to press what.

`zstd/` decompresses Zstandard data, which LCHFS uses. The file service has a copy of it.
It gives the same data as the reference on every valid stream tried, and
`zstd/tests/against_reference.py` compares the two on damaged ones.

**The rules for messages and for files are proved** with Rattle, from the source that Cairn is
built from: `rattle/prove.sh lines` and `rattle/prove.sh permits`. That includes who may change a file, make one, make a folder, rename and delete. `rattle/README.md` says what that covers and what it doesn't. The
zstd decoder exists in Rattle as a twin that agrees with the Rust one, without proofs.

**The memory allocator and the app loader are proved** in the same way (`rattle/prove.sh blocks` and
`rattle/prove.sh elf`). Memory that is given out is nobody else's, for the kernel and for every app. No app file can
make the kernel's loader panic, run for ever or reach outside of the app's 1 GB, nor get a page that is writable and
executable. What does the reading and writing isn't proved: `heap`, and the kernel's `Space` in `hal`. No mistake was found in
either part.

**The rules for saving a file** are in the crate `finish/`: who may save, what is asked again
after a crash, and what Cairn may then say. It has a model of its own that tries every order of
events in a small world, and it is proved with Rattle for any number of steps (`rattle/prove.sh
finish`). `desk` and whoever has the files keep to it when `edit` saves. What they add is in
`filing/` (`saving.rs`, `storing.rs` and `client.rs`), tested with lost and wrong messages but not
proved.

Lines that are made for one app only, and end with it, are in the crate `lines` with proof and
tests. The kernel doesn't make any yet.

## Next

1. A first start on a real PC (`docs/REAL_PC.md`), with its keyboard on USB, then its NVMe drive. The IOMMU is ready for
   that as far as QEMU can show. `status` on the PC says whether it works there. It also needs the
   owner's word on whether Cairn may write there. Whoever has the drive can, so reading alone would rest on
   `disks` and the disk service, or on the drive's own write protection where it has one.

## Known gaps

- Never run on a real PC. `docs/REAL_PC.md` has the steps. It needs Secure Boot off.
- **The USB driver has only met QEMU's controllers and our own imitation.** Untested: every real controller, hub and keyboard, whether the
  firmware lets go, and how long all of it takes. If the driver takes the controller over and then fails, a keyboard that
  the firmware imitated is gone too. K at the next start leaves USB to the firmware.
- USB is used only where the IOMMU works, and only through xHCI. PCs from before about 2015 can have keyboards at an older controller beside it, and
  some with Intel processors need a switch to be set for that, which Cairn doesn't do.
- Of keyboards on USB, only those that know the simple form for firmware work, which nearly all do. The lamp for Caps Lock stays off. Of a
  device with several keyboards in it, the first is used. Each controller can have 16 keyboards and hubs, and a hub 15 ports.
- The driver for USB could reach drives on USB, and only its own code keeps it from that. The kernel's list of drives doesn't cover them.
- What a USB keyboard says takes up to about 20 ms, since the driver looks every 10 ms.
- One processor.
- **The NVMe driver has only met QEMU's drive.** Untested: real drives, how long they take to start
  or to make writes safe (it waits about 5 seconds for each answer), and whether one without a
  limit of its own gets too warm or uses too much power. QEMU doesn't say beforehand that a drive can't
  be written, so that is only refused when it is tried. `off` doesn't tell the drive first. What
  was confirmed is safe, but a drive may count it as a power cut.
- A device that can't be reset by the kernel is only cut off when its driver ends. On a real PC the
  IOMMU should stop whatever it still sends. QEMU's doesn't stop what was asked for before, but its
  NVMe drive can be reset, and `tests/run.py late` finds nothing of the kind with its virtio drive.
- Of a drive in several parts (namespaces), only the first is used. One that keeps extra bytes for
  checking with each piece isn't used at all, and Cairn says so.
- Of several drives, only the first is used.
- Saving on a disk was never tried on a real drive, only on images in QEMU.
- After a save in doubt, nothing is saved until Cairn restarts, even if the drive works again.
- A disk with any damage can't be saved to at all, even if only one of its spare copies is damaged.
  Nothing can repair one yet.
- When a disk is nearly full, a save first makes room. Whoever wants to read a file waits meanwhile.
- A file in very many small pieces can't be edited, nor one above 1 MB. `edit` says it is too large.
- The date of a saved file comes from the PC's clock, taken as Greenwich time.
- GitHub's checks don't try any of this, since they don't have LCHFS.
- That a new file replaces nothing, and that its line then leads to that very file, is up to `desk` and whoever
  has the files. Both are tested and not proved. It is the same with names: that the right thing is renamed or deleted,
  that nothing is replaced, and that a deleted folder was empty.
- What was deleted can't be brought back: there is no bin, and no undo.
- An app that may make files beside the one you named can find out which names are taken there, and fill the
  disk. Only `edit` and the test app `snoop-change` may.
- `edit` can't save into another folder than that of the file that you named, and nothing can be moved to another
  folder. Folders can only be deleted one at a time, once they are empty. New names can only have plain letters.
- A sample that was saved keeps its old date, since `samples` has no clock.
- If `desk` crashes, the shell ends the reader too, and what was saved in the samples is gone.
- The rule that a drive has to confirm its reset is untested: QEMU's always does.
- **A rogue driver can reset the machine under QEMU 8.2**, by having its device send an
  old-format interrupt. Cairn turns that format off, as Intel's VT-d rules allow, but
  this QEMU ignores the setting. Not yet confirmed on real hardware. QEMU 10.2.1 fails
  the same check.
- **AMD's IOMMU has only met QEMU's**, which skips much of what a real one checks. Untested: everything on a real AMD PC, and
  the workarounds that Linux has for mistakes in some older AMD chips, which Cairn doesn't have.
- QEMU's AMD IOMMU only holds devices back with `dma-remap=on`. Without that Cairn can't tell, and `status` is wrong.
- If an AMD PC's firmware says that all devices need some memory, no drive is used there.
- **Untested, since QEMU can't show it:** the IOMMUs of a real PC, and whether its firmware lists all
  memory that the graphics chip still needs. If not, the picture may go dark, and P at the next start should help.
  QEMU's graphics chip uses no memory of the PC's, so the tests only see that it could. Some old IOMMUs can't let a device through to all
  memory. If graphics share such a one with other devices, P changes nothing, and V is left.
- Cairn can only ask about the last start if the firmware gives it a keyboard. With a quick start set in the firmware, some may not.
- An IOMMU for a second group of PCI buses (a segment), as some servers have, is left alone, and `status`
  then says that only some devices are held back.
- A device behind an old PCI bridge doesn't get the memory that the firmware says it needs, since it uses the
  bridge's name. It is held back all the same.
- Between the end of the firmware and the IOMMU's start, devices can still reach memory for a moment.
- A fault in the first moments of the start, before Cairn has its own handlers, still hangs or
  restarts the PC. Only the marks at the top left show how far it got.
- Apps come built into the kernel, unsigned.
- **The file service could give the contents of another file** than the one asked for, or spoil
  what is on the disk, since it can write now. Nobody outside can check its source until LCHFS is
  public. It has nothing but the clock and a line to the disk service, answers only `desk`, isn't
  told who asks, and can give nobody more rights.
- It answers one question at a time, and others wait until it is done. It gives what it has after
  reading about 512 KB, so that isn't long, unless the drive takes long to report errors.
- If the file service itself turned hostile, it could make a list that goes on for ever, one name
  at a time. Ctrl+C ends that. The shell says that it is still looking, `files` and `check` don't.
- That `desk` uses the proved rules rightly, and passes on from the reader only what was asked
  for, is tested, not proved, and so are the limits on how many lines an app may have.
- What an app in the background was handed is taken back at your next command after it ended,
  not at once. The same goes for any app if the service is busy at that moment.
- An app that was given a folder can keep what it read, and pass on the contents. While it runs,
  whatever it passed a line to can use that line as well.
- A disk may have up to 4 TB. The file service refuses larger ones, and says so.
- LCHFS disks from before December 2026 can't be read any more. Cairn calls them another version.
- `files` sorts what it shows, but only up to 5000 things. In a larger folder it shows any 5000,
  and says so.
- Text files are taken for UTF-8, and what isn't plain English shows as `?`.
- An app that sets no time limit waits for as long as a service takes. The apps here set
  none for `notes` and `disk`. Ctrl+C ends the wait.
- A service answers the oldest question first. An app that keeps asking makes others that use
  the same service wait for one of its questions each time, and that time comes out of
  their turn.
- An app may start 15 others. Four such apps can still take every place, but only you can
  start four.
- **While `edit` runs, an app in the background can still write over it.** `edit` notices, and doesn't
  use the next key, since it was pressed without seeing the text. That key is lost.
- The serial port gets only what 1 ms allows of each row that an app draws, so not always all of
  it. The screen gets all. `letters` in `tests/drive.py` reads the screen for that reason.
- 16 apps that each fill their 4 MB would take about 2.5 ms to end, by the numbers above. Not tried.
- Text is limited to 1 ms at a time, but redrawing a large screen comes on top. Not measured
  on a real PC.
- The first time that a device is used, one page is kept for its bus for good.
- The rules for turns are tested, not proved.
- No test has a device that changes its answer while it is being read, since QEMU's doesn't. What
  is tested is that a driver which looks twice, or without copying, doesn't compile.
- A service's restart after a crash is tested with `notebook` and `desk` only (`tests/run.py crashes saving`).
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
