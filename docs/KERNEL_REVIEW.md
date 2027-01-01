# Kernel review, 2026-12-24

A critical look at the whole kernel before files are built on it: `kernel`, `hal`,
`abi`, `rt`, `heap`, `virtio` (now in `disks`), the shell and the services, at ac695fd. "Shown" means that
an attack app did it, in QEMU 11.2 with KVM, on a copy of the kernel. "Read" means that it
follows from the code and nobody has tried it.

**Everything under "Redo" and "Fix" has been done since,** and `tests/run.py` attacks
or checks each of them. The last was memory shared with a device, on 2027-01-01.
DESIGN.md says how it works now, and STATUS.md what is still weak.

## Keep

- One loop, one processor in the kernel at a time, no locks.
- Slots: what an app wasn't given, it can't name.
- No messages stored in the kernel.
- `unsafe` only in the hardware layer, pages with one owner, devices behind the IOMMU,
  nothing both writable and executable for apps.

## Redo

### 1. Messages: who is asking, and who gets the answer

A channel has two ends, and whoever holds an end may read what arrives there.

- **An app can take another's answer.** Shown: two apps shared a line, one asked, the other
  read the answer. The one that asked waits for ever. Today the shell gives each app a line
  of its own, but a line can be passed on, and folders as slots depend on that.
- **An answer that is too big leaves the asker waiting for ever.** Shown, both when it is
  over the limit and when the asker has too little room.
- **Lines can be swapped.** Shown: an app knows its lines only by the order of their slot
  numbers, and that isn't always the order that its listing names them in. It then talks to
  the wrong service.
- **At most 31 clients for each service** (read), as each takes one of its 32 slots. A file
  service needs a line for each folder and each open file.
- **No request can be given a time limit** (read).

Instead: a service has one *port*. It makes as many *lines* to it as it likes, each with a
number of its choosing, which the kernel shows it with every message. A folder is a line,
and so is an open file. An answer goes to the one who asked and nobody else, always arrives
as an answer or an error, and can carry a line. A service can cut a line, for everyone it was
passed on to. An app is told by name what it was given.

This logic becomes a crate of its own, without hardware or memory access, in the source that
Rust and Rattle share. So it can be tested without starting a computer, and proved: nobody
has a line that nobody gave, an answer reaches only its asker, a cut line is cut for all.

### 2. Whose turn it is

Every request ends the app's turn, and a message waits for the next round.

| | alone | beside one busy app |
|---|---|---|
| the smallest request | 0.4 µs | 10 ms |
| a question and its answer, 16 bytes | 1.7 µs | 20 ms |
| the same, 4096 bytes each way | 2.1 µs | not measured |

So one background app makes everything that asks a service about 10,000 times slower. Shown.

Instead: an app keeps its turn after a request that needs no waiting. A question hands the
rest of the turn to the service, and the answer hands it back.

### 3. The kernel's own memory

It has 16 MB, and stops the whole computer when that runs out.

- **A bad disk driver can stop the computer.** It may map its registers any number of times,
  and each time costs kernel memory that nobody counts. Shown, with the kernel's memory cut
  to 2 MB to save time; with all 16 MB it takes longer.
- With 16 MB for each app, the kernel needs 205 KB for each. 64 apps would just fit, which
  is too close. Shown for 26.

Instead: the page tables are the only record of an app's memory, everything that an app makes
the kernel keep counts towards its limit, and the kernel's own memory has a fixed upper bound.

### 4. What an app's memory map contains

- **All of the computer's memory is in every app's map** (read), marked as the kernel's.
  On processors with flaws such as Meltdown, that mark isn't enough. The kernel changes maps
  at every entry already, so leaving out all but the way in costs nothing.
- **The firmware's code is both writable and executable** in the kernel's map (read). It is
  only needed to turn the computer off, so it should only be there then.

## Fix

- **Four registers aren't cleared between apps** (ds, es, fs, gs). Shown: what one app leaves,
  the next one finds. We switched SSE off to prevent just that.
- **An app can switch off SMAP** for the time that the kernel works for it, with a flag of its
  own. Shown. By itself it does no harm: it takes away a second line of defence.
- **Some processor settings are kept as the firmware left them** (read), such as FSGSBASE,
  which would widen the first gap. It was off here. Set all of them.
- Memory shared with a device is read and written as if nobody else could change it (read).

## Later, but decided

| What | When |
|---|---|
| Loading apps moves out of the kernel, and with it the list of apps and the ELF reader | When apps come from a disk |
| The screen and the keyboard move into a container. The kernel keeps a plain one for its last words | With windows. It also ends apps imitating the shell |
| Several processors: still one in the kernel at a time, with one lock around the loop | Before Linux apps |
| Interrupts from devices, instead of asking over and over | When Cairn uses a real PC's drives. The NVMe driver asks over and over too |

## Looked at, and fine

- 64 apps with 16 MB each don't exhaust the kernel by themselves (see above).
- Fault handling, the ways into the kernel, address checks and the app loader: nothing found.
- A device could reach another device without passing the IOMMU on some PCs (read). It can't be
  tested in QEMU, and belongs to the first start on a real one.
