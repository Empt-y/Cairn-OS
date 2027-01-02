# Design

An operating system designed and written by AI, from the kernel up, along with
the things it needs: its file system, language, compiler and apps. "Cairn" is a
working name; it appears once in the code, in `kernel/src/main.rs`.

## Rules

These come from the project's owner. Changing one needs their say-so.

1. **Every app runs in a container.** There is no other way to run one, and that
   includes the shell and, later, drivers and system services.
2. **Memory safe by design.** `unsafe` is forbidden except in the few crates that
   can't exist without it. That exception is for development only: a finished
   Cairn, one that is called "production", has no unsafe code at all, and no C or
   C++, in anything that is in it or builds it. Until then, releases are previews.
3. **Intuitive to use.** Someone who has never seen it should manage without a manual.
4. **No third-party crates unless absolutely essential.** Cryptography is the one
   standing exception. Each crate is recorded in DECISIONS.md, with why.
5. **Post-quantum cryptography only.** Nothing may rest on RSA, elliptic curves
   or classical Diffie-Hellman alone. Hybrids that add a classical method to a
   post-quantum one are fine.
6. **Rattle wherever possible.** Rust is only for what Rattle can't do yet.
7. **No C or C++,** from the compiler to the maths library. [NO_C.md](NO_C.md)
   lists what is left.

`tests/run.py` checks what it can of rules 1, 2 and 4 on every run.

## Rattle

As of its first release (3237c14, December 2026) Rattle can't be used inside Cairn:
it makes programs for Linux only, and has no `asm!` and no volatile memory access.
So everything here is Rust for now. What rule 6 means until that changes:

- Keep logic apart from hardware, in plain functions over plain data, so that it
  can move to Rattle as it stands. The best candidates left are the code in `disks` that writes requests, and the services.
- Until it can run inside Cairn, write a Rattle twin of such a part, run it on Linux
  and compare the two on the same input. `rattle/` has them, for `heap` and `zstd` so far.
- Better: write the part so that Rattle and rustc accept the same source, and prove that.
  `lines`, `permits`, `finish`, `blocks` and `elf` are like that. What is claimed stands beside each function as a `//@` comment.
- Where such a part needs the hardware or `unsafe`, it asks for that through a trait. The claims on the
  trait say what is taken from the other side, and what it may be asked for is proved.
- Making Rattle run without Linux is stage 5.

## Containers

A container is an address space, a set of numbered **slots**, a memory limit and
a turn at the processor. Slots hold everything it may use: the screen, the
keyboard, the clock, an app it started. A request names a slot, so an app can't
even mention what it wasn't given. There are no users with special powers, no
global list of files, and no setting that lets an app out.

- An app passes on only what it holds, and the new app gets no more than its
  listing says it wants.
- The shell asks you before granting anything beyond the screen and keyboard.
- Ending a container ends all that it started and frees all it had.
- No memory is ever both writable and executable, and code, heap and stack go
  at random addresses on every run.

## Messages and services

A **line** leads to one container, which made it and answers what is asked through it. It
is the only way for containers to reach each other. All the rules are in the crate `lines`,
which touches no memory and no hardware, and they are proved (see `rattle/README.md`).

- **A question waits for its answer, as one step.** The answer goes to whoever asked and to
  nobody else. If it can't come any more, the asker gets an error that says why. The asker
  chooses how long it will wait at most, or not to limit it.
- **Every line has a number** that its maker chose, and the kernel shows it with each
  question. So one container can make many: an open file is a line, for example.
  An app gets its lines by name.
- **The maker can cut a line,** for everyone it was passed on to. It is also told when nobody
  holds a line any more.
- **A line can be made for one container only.** Then it moves from hand to hand and is never copied,
  and it ends with the very container that it was made for. Whoever gets the same place later
  has none of it. The rules for this are there and proved, but the kernel doesn't use them yet: all
  lines that apps make today can be passed on freely.
- **A question that waits keeps what it was asked with.** If its asker gives up the line that it asked
  through, or the one that it lends, the question comes back.
- **A line can go along with a question or an answer;** nothing else can. An app's other
  abilities stay what they were when it started.
- **The kernel stores no messages.** It copies straight from one container to the other when
  both are ready. So nobody can fill its memory with unread mail.
- **The oldest question goes first,** so a busy client can't shut out the others. Only whoever
  started a service comes before them all, so that you never have to wait behind apps.
- **Two can't wait for each other.** The question that would close the circle is refused.

A **service** is an app that works for other apps, and has no more power than
they do. `notebook` is an example: it was given nothing at all. When
you run an app that uses a service, the shell asks you, starts the service if
need be, asks it for a line, and gives that to the app. If a service crashes, the shell
starts it again the next time that it's needed, and says so.

## Files

An open file is a line to the service that has the files, and so is an open folder. An app
can't look around: it has the one line that it was given, and no request takes a path.

- **Naming a file is the permission.** `show Letters/hello.txt` lets `show` read that file, and
  there is no question about it. The shell finds the file, and hands over a line to it. An app
  that names nothing gets nothing. One that is to have the whole disk gets it only after a
  question, every time.
- **What an app takes is in its listing:** a `file`, a file that it may also `change`, a `folder` with all that is in it, the
  `names` in a folder without their contents, or only what something is (`about`). `apps` shows
  this in words. The shell holds the only line to all files, and gives that to nobody.
- **Saving replaces the whole file, or nothing.** An app that may change a file sends all of the new
  text and the version that it is based on. `desk` passes it on to whoever has the files, by the rules in
  `finish`. If the file is another version by then, nothing is saved. An app only says "saved" when that
  was confirmed, and says so if nobody can know. The right to change a file is for that one file,
  and no folder gives it. `permits` decides it, with proof.
- **A new file never replaces anything.** Its line is for one name in one folder, and nothing is there
  before the first save. That makes the file with all that is in it, in one step, and only if nothing has
  the name by then. For `finish` it is a save over the version "nothing is there".
- **Making files is a right of its own,** for one folder. Whoever has only that can't see, open or change
  anything there, but learns whether a name is taken. An app gets it with the file that you name, if its
  listing says so, as that of `edit` does. `apps` says it in words. `permits` decides it too. The names are up to `desk`.
- **Making a folder, renaming and deleting are three more rights,** and none comes with another. A line with one
  of them is for one name in one folder and good for that one thing. It can't be passed on, shows nothing of
  what is there, and no folder gives it. Whoever holds a file, even to change it, can do none of these. `permits` decides that.
- **Nothing is replaced or removed but what was named.** A rename fails if something has the new name. Only an
  empty folder can be deleted. If something else has the name by then, nothing happens. Each is a save for `finish`,
  so it is done once or not at all, and an app says "done" only when that was confirmed.
- **The shell asks before anything is deleted,** every time, and not the app, which could do without asking.
- **New names are plain,** so that none can look like another: up to 60 letters of ASCII, without what
  would be shown as something else or means something where names are typed.
- **The rules for rights are proved** (see `rattle/README.md`). They are in the crate `permits`, which knows
  neither names nor disks: each line has its rights (read, list, open, change, make files, make a folder, rename, delete); whoever passes it on can
  give fewer but never more; and all that was opened from what an app was given is one account.
- **A folder leads down**, never up or across, and links aren't followed. `desk` lets no name
  through that could lead elsewhere, which is tested and not proved. That the reader then gives
  what has this name in this folder, and says so if it is a link, is up to the reader.
- **It ends with the app.** Then the shell has the whole account cut, whoever has the lines by
  then. The same goes for a line to any other service, such as the one that reads the disk. An
  account has at most 40 lines, and fewer when there are many, so that there is room for what
  you open next.
- **Names can mislead**, so everybody shows them through one function. What can't be shown is a
  `?`, and names that look the same get a number that can be typed. It comes after two spaces,
  which no name is shown with. So whatever is on the screen leads to exactly one file. If part of
  the folder can't be read, others may be missing that look the same, so the shell asks first.
- **Damage is said, and never passed on.** Something that can't be read is an error. A folder
  is shown with whatever can be seen of it. What is damaged, what is too large and what the
  drive failed to read are different things, and so are the words for them.
- **Whoever keeps the permissions can't read the disk, and whoever reads it knows of no
  permissions.** Apps only ever talk to `desk`, which is open. It decides, and asks the reader for
  the file with a certain number. The reader is never told who wants it or who may have it, and no
  app can get a line to it. `library` reads and writes LCHFS disks. It comes from the LCHFS
  project, and holds a line to the disk service and the clock, and nothing else. `samples` has a
  few files built in, and takes its place where that is missing. A reader that lies can still give
  the contents of another file, but no more rights.
- **Saving is all or nothing.** A file gets a whole new text in one step, so after a crash or a power
  cut it is the old one or the new one. It is saved only over the version that was opened. `Saved`
  is said after the drive has confirmed it, and "not saved" only if that is sure. If nobody can
  know, Cairn says so, and saves nothing more on that disk until it starts again. The rules are in
  `finish/`. The shell remembers how things stood when a service ended, and tells the next one.
- **Nothing is written before the first save**, and nothing at all to a disk that isn't sound.
- **Nobody waits long for somebody else's trouble.** Searching a damaged disk goes in small steps.
  The reader answers *not yet* in between, others get their turn, and the app asks again, which
  `rt::files::Place` does by itself.

## Turns

A turn lasts for 10 ms. The rules are in `kernel/src/turns.rs`.

- A quick request doesn't end it. A question hands the rest of it to the one asked, and the
  answer hands it back to whoever gave it, and to nobody else. So asking a service costs
  microseconds, also beside an app that never rests.
- Turns go round by **family**: an app with all that it started counts as one. An app gets no
  more time by starting others. A family has at most 16 containers.
- The kernel works with interrupts off, so nothing that it does for one app may take long.
  Showing text stops after a millisecond, and the app asks again for the rest.

## Memory

- The page tables are the only record of what an app has. Everything counts towards its
  limit, the tables themselves too, and what a driver's device needs.
- The kernel's own memory is 4 MB and fixed. No app can make it keep more than a little.
- While an app runs, the map has nothing of the kernel but the way in: one page of code and
  a few of data. The kernel changes to a map of its own at each entry.

## Devices

A device can read and write memory by itself, so whoever controls one could control
everything. Cairn uses the PC's **IOMMU**, which gives devices page tables of their own.

- From the start, no device may touch any memory or raise any interrupt, whether there is a drive
  for Cairn or not. A PC can have several IOMMUs, each for some of its devices, and all are switched on.
- The exception is memory that the firmware says a device still needs, such as that of the chip
  that shows the picture. That device reaches this and nothing else, nobody else gets that memory, and
  no driver gets that device. If Cairn itself lies there, the firmware is wrong, and the device gets nothing.
- Whoever starts the computer can choose otherwise for that one start, with the firmware's keyboard: the graphics chip may use
  all memory, USB stays with the firmware, or the IOMMU stays off. It is for when a start went wrong. No app can choose it.
- `status` says whether all devices are held back, only some, or none.
- A driver is a container that holds the device in a slot. It can use its registers,
  and can share its own pages with it. The device sees those pages and nothing else.
- **What a device put into shared memory can only be copied out, once for each answer.** It could
  change the bytes between a check and their use. So the memory goes from hand to hand in `rt`:
  the driver writes, hands it over, can then only see whether the answer is there, and gets
  copies and the memory back in one step. Anything else doesn't compile. If no answer
  comes, the driver never gets that memory back.
- If a device reaches further, its driver is stopped, like an app that did the same.
- When a driver ends, its device is cut off first, and reset if it can be. Only then is its memory freed.
- **Without a working IOMMU, Cairn doesn't use the device**, and says why.
- Drivers check whether a device has finished, giving others a turn in between. There
  are no device interrupts yet.

**Reading and writing the disk are separate rights.** Each line to the disk service either can
only read, or can also write. The service decides that when it makes the line, from what whoever
started it asked for, and it stays so, whoever holds the line later. The kernel tells the service
which line a question came through. The shell gives one that can write to whoever has the files,
and to nobody else. `drive` gets one that can only read. What was written is safe from a power cut
after a flush, and a flush that fails is reported.

**Only drives on a short list are handed to a driver**, by maker and model, and so far that is two
that QEMU emulates. Whoever controls a drive can write to it, whatever its driver is meant to do. So the
kernel decides this, and not the driver: the drives inside a real PC can't be read or written by
anything in Cairn. The driver for NVMe would work with other makes, once the owner lets it.

**Keyboards on USB** have a driver in a container too, one for each USB controller. It differs from the one for disks:

- The kernel starts it, before there is a prompt, and starts it again after a crash. Without a keyboard nobody could ask for
  that. No app can be given a USB controller, and there is no way to start the driver by hand.
- It can type, as if you did. That adds nothing to what it has: whoever controls the controller could
  make up what the keyboards say. It gets the controller and the screen, and nothing else.
- The firmware may still use the controller, to play an older kind of keyboard. Until the driver has asked it to let go, the
  controller stays as the firmware left it, with the memory that this needs. Then it is reset, and from there on it
  reaches the driver's pages only. If the driver finds beforehand that it can't use the controller, or if there is no IOMMU, the firmware keeps it.
- What devices say about themselves isn't trusted. Only keyboards and hubs are set up. A device that isn't honest can
  still claim to be a keyboard and type, as on any system.
- It could reach everything else on the same controller, such as a drive on USB. It is written not to, but nothing enforces that.

A driver that takes over a drive first resets it, and gives up if the drive doesn't confirm
that. Otherwise something that an earlier driver asked for could still be written later.

## The guard (stage 4, not built yet)

Containers protect apps from each other. They rest on the kernel, so a serious
kernel bug could switch the protection off. The guard is a very small hypervisor
that the kernel runs on top of, and that it can't overrule. The idea comes from
the PlayStation 5, whose hypervisor protects its kernel in this way.

What it enforces, once the system has started:

- The kernel's code can't change, and nothing else can run with the kernel's powers.
- The processor's protection settings (write protection, no-execute, SMEP, SMAP)
  can't be switched off.
- The tables that limit which memory each device can reach (the IOMMU) can't be
  loosened behind its back.

How to keep it trustworthy:

- **Tiny.** It has no drivers, no file system, no scheduler and no knowledge of
  containers. Every request the kernel can make to it is a way in, so aim for
  fewer than ten.
- **Its own memory, shared with nobody.** Keep even its jump tables and stack out of
  the kernel's reach. An early PlayStation 5 exploit used tables that the two shared.
- **Waking from sleep is a fresh start.** Check and set up every processor again, and
  trust nothing left in memory. A later PlayStation 5 exploit came in that way.
  Until this is done, Cairn doesn't sleep.
- **Open.** It doesn't hide the kernel's code. Being checkable is worth more here.

It needs a processor with AMD-V and nested paging, or Intel VT-x and EPT. Without
one, the system should still run and say plainly that the guard is off. If we later
run whole systems such as Linux in a container, the guard has to take part, since
only one hypervisor can be in charge.

## Memory safety

Four crates may use `unsafe`. `lines`, `permits`, `kernel` and the rest can't:

| Crate | Why |
|---|---|
| `hal` | Page tables, registers and devices |
| `heap` | Reading and writing free memory. Its rules are in `blocks`, which is safe and proved |
| `rt` | The instruction that asks the kernel for something |
| `breakout` | A test app whose job is to break the rules |

The kernel proper and all other apps are safe Rust. Its main ideas:

- **The kernel is one loop with interrupts off.** `hal::run` runs a container
  and returns why it stopped, like a function call. So the kernel has no locks
  and no data races.
- **A page has one owner** (`hal::Frame`). Using it after freeing it, or freeing
  it twice, doesn't compile.
- **The kernel never follows an app's pointer.** `Space::read` and `Space::write`
  look each page up. Where the processor supports it (SMAP), it also enforces this.

## Ease of use

- Plain words, with no abbreviations to learn: `start`, `stop`, `status`.
- Every message says what happened, whether anything was harmed and what to do next.
- A mistyped name gets a suggestion.
- Permission questions say what the app wants to do, in the user's terms.

## Cryptography

| Purpose | Choice |
|---|---|
| Key exchange | X-Wing: ML-KEM-768 (FIPS 203) with X25519, as in LCHFS |
| Signatures, including on apps and updates | ML-DSA (FIPS 204); SLH-DSA (FIPS 205) for long-lived root keys |
| Encryption | 256-bit keys only: XChaCha20-Poly1305 |
| Hashing | BLAKE3-256, as in LCHFS |

There is one choice for each purpose and nothing to negotiate, so nothing can be
talked down to a weaker one.

Cryptography comes from well-reviewed crates, never our own code. Use as few as
possible, keep fixed copies in the project, and check them against the official
test vectors. They must build without the standard library, and any `unsafe` in
them stays inside the container or crate that uses them. For production, rule 2
applies to them as well.

One consequence of rule 5: most websites still prove who they are with classical
signatures alone, so a browser that follows it strictly couldn't open them.

## Stages

Each ends in something that boots.

1. **Kernel** (in progress): containers, memory protection, multitasking.
2. **Disk:** a driver, itself in a container, then read-only LCHFS. Done when a
   pool made on Windows can be read here.
3. **Writable LCHFS** directly on a disk, checked with its existing tests. Apps
   get folders as slots.
4. **Guard:** a tiny hypervisor beneath the kernel, described below. Done when
   `breakout` attacks that start inside the kernel fail too.
5. **Language:** a fork of Rattle (Apache 2.0, unmaintained) that runs without
   Linux. Then rewrite and prove small parts, starting with `blocks`, `elf` and
   the guard.
   This is research and may fail, so nothing earlier depends on it.
6. **The rest:** talking between containers, graphics, USB, networking, installing
   signed apps, a container for Linux apps in the style of WSL, a detachable container
   for local AI, and our own compiler running on it.

## LCHFS

LCHFS is to be Cairn's main file system. It is log-structured, and finds data by its content:
files are split into chunks, each known by its hash, so damage is noticed and nothing is stored
twice. Nothing is overwritten in place, so a crash can't lose the last complete version. It is a
separate project. Its licence is the AGPL 3.0, so a build of Cairn that includes it can only be
passed on under that, as a whole. Cairn's own code stays under Apache 2.0. Until its repository is
public, its code, and notes on how it works inside, don't belong in this one.
