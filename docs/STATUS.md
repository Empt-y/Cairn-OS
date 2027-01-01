# Status

Update this at the end of every session. Last: 2027-01-01.

## Works

UEFI boot, protected kernel memory, containers with slots, fair multitasking,
memory limits, app loading at random addresses, lines between containers,
services that start when needed, devices confined by the IOMMU, a driver for
virtio disks, files and folders that are handed to apps one at a time, a shell, power off.
`tests/run.py` passes in QEMU. Cairn also runs in Hyper-V (`tests/hyperv.ps1`, tried by hand). `tests/no_c.py` finds no C in Cairn.
GitHub runs `build.sh` and both of these on every push and pull request (`.github/workflows/checks.yml`),
but not the Rattle proofs, LCHFS or Hyper-V. Without KVM, `machines` in `tests/run.py` can't pass.

**Cairn reads LCHFS disks**, with the closed file service: `LCHFS=folder ./build.sh` includes it.
A disk made on Linux with 14,987 files, folders and links reads the same in Cairn as on Linux.
On damaged ones, what was damaged was named, and all the rest was right. A disk with 59,000 files
and 8 GB gives its first answer in 0.04 seconds, and the service needs 3 MB for that.
Without that service, `samples` has a few files to try things with.

**A text editor that saves, over the sample files**: `edit Letters/hello.txt` opens the file, Ctrl+S
saves it, and whoever opens it next gets the new text. It lasts until Cairn restarts or `samples`
ends, since that has nothing but memory. Files on a disk can't be changed yet: the closed file service
doesn't offer it, so `edit` says that and doesn't open them. That was tried with a stand-in and not
with the real service. Alone, `edit` still has a practice text and keeps nothing. Its text (`text/`), its
keys and picture (`editor/`) and the screen's rows (`terminal/`) are crates of their own that run
on any computer. An app draws whole rows with the request ROW, and what it drew last goes when
somebody writes in the ordinary way.

**507 letters**, in the crate `font/`: Latin for most of Europe, Greek and Cyrillic. The screen, `show`
and `edit` have them, and `edit` treats them like any other letter. What the font lacks is a `?`, or
an empty box if an app draws it, and stays protected in `edit`. `samples` has a short letter in 33
languages. An AI wrote them, and nobody who grew up with the language has read them. Still missing:
typing these letters, showing them in file names, and accents that are stored as a sign of their own.

An app and all that it started end in one step. For 16 small apps in QEMU that took up to
0.5 ms, of which 0.06 ms for their lines. An app with all of its 4 MB took up to 0.16 ms.

`zstd/` decompresses Zstandard data, which LCHFS uses. The file service has a copy of it.
It gives the same data as the reference on every valid stream tried, and
`zstd/tests/against_reference.py` compares the two on damaged ones.

**The rules for messages and for files are proved** with Rattle, from the source that Cairn is
built from: `rattle/prove.sh lines` and `rattle/prove.sh permits`. `rattle/README.md` says what that covers and what it doesn't. The
memory allocator's logic and the zstd decoder exist in Rattle as twins that agree with the
Rust ones, without proofs.

**The rules for saving a file** are in the crate `finish/`: who may save, what is asked again after a
crash, and what Cairn may then say. It has a model of its own that tries every order of events in a
small world, and it is proved with Rattle for any number of steps (`rattle/prove.sh finish`). `desk` and
`samples` keep to it when `edit` saves. What they add is in `filing/` (`saving.rs`, `storing.rs` and
`client.rs`), tested with lost and wrong messages but not proved. It was never tried on a disk.

Lines that are made for one app only, and end with it, are in the crate `lines` with proof and
tests. The kernel doesn't make any yet.

## Next

1. Writing files on a disk. The file service has to offer `Tree::revision` and `Tree::replace`, get a
   line that can write, and go through the barrier of `finish` when it starts again. A text is given
   to `replace` whole, from memory. Then the right to change a file should move into `permits`, with proof.
2. A first start on a real PC (`docs/REAL_PC.md`), then an NVMe driver. That needs the IOMMU on
   real PCs, with the memory that the firmware says its devices still need.
3. Rattle: prove `heap` and `elf`, in the same way as `lines` and `permits`.

## Known gaps

- Never run on a real PC. `docs/REAL_PC.md` has the steps. It needs Secure Boot off, and a
  keyboard that the firmware presents as PS/2; there is no USB driver.
- One processor.
- Nothing is saved on a disk yet. The disk service can write, through a line that the shell gives to
  nobody so far. The file service will be the first.
- Who may change a file is checked by `desk` and tested, and isn't among the proved rules of `permits`.
- `edit` can only save over the file that it opened. There is no way to save under another name, or to
  make a new file. So if somebody else has changed it meanwhile, what you typed can't be saved.
- A sample that was saved keeps its old date, since `samples` has no clock.
- If `desk` crashes, the shell ends the reader too, and what was saved in the samples is gone. That
  path wasn't tried in a running system, only stopping `desk` by hand was.
- The rule that a drive has to confirm its reset is untested: QEMU's always does.
- **A rogue driver can reset the machine under QEMU 8.2**, by having its device send an
  old-format interrupt. Cairn turns that format off, as Intel's VT-d rules allow, but
  this QEMU ignores the setting. Not yet confirmed on real hardware. QEMU 10.2.1 fails
  the same check.
- Only Intel's IOMMU is supported, not AMD's, and only one unit of it.
- Without a drive that Cairn can use, devices aren't held back from memory at all.
- A fault in the first moments of the start, before Cairn has its own handlers, still hangs or
  restarts the PC. Only the marks at the top left show how far it got.
- Apps come built into the kernel, unsigned.
- **The closed reader could give the contents of another file** than the one asked for, and nobody
  outside can check its source. It can't write, has no line to anything but the disk service,
  answers only `desk`, isn't told who asks, and can give nobody more rights.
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
