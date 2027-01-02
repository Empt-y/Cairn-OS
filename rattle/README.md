# Rattle parts of Cairn

Rule 6 is to use Rattle wherever possible. It can't yet make programs that run inside
Cairn. So there are two kinds of parts here: proofs about Rust source that Rattle accepts
too, and twins of Rust parts, which run on Linux.

## Proofs

`lines/` proves the crate of the same name, which decides who may ask whom, who gets the
answer, and what happens when an app ends with all that it started. It is the very source that
rustc compiles.

    rattle/prove.sh lines       # up to a minute and 1.5 GB, prints ALL PROVED or what is open

Proved, for every order of steps and with any numbers from any app:

- No function can panic or run for ever.
- An answer is only accepted from the one who took the question, for that question, once. No
  number of a question ever comes again, also not for the next container in the same place.
- A container asks, takes, answers and hands over only what it holds, and each step gives one thing to
  one container at most.
- Whoever cuts a line cuts it for all. A question that was waiting in it comes back closed. One that
  was taken already can still be answered.
- When containers end, everybody that they started ends with them, and nobody else. Nothing leads to
  them any more, and nobody waits for them. The others lose only lines that led to one of these, or
  were bound to one. Whoever waited for one of these is told, and the tables of makers who stay
  keep each line, or a notice with its number. This holds after the whole set has gone, though not halfway through: the kernel
  must not hand out anything in between, and doesn't.
- No circle of questions can come about.
- A line's number always stays the one that its maker chose.
- A line that is made for one container is in one pair of hands at any time, until it is bound to a
  container that is there. It moves and is never copied, and nobody can ask through
  it before it was first given away.
- What is bound to a container ends with that very container. Whoever gets its place later has none
  of it, and nobody gets the place before its parent has collected it.
- A line that comes with an answer is one that everybody may have, or one for the lifetime that was
  noted with the question. If that lifetime is over, none comes.
- A question that still waits has the line that it was asked through, and the line that it lends, just
  as when it was asked. If its asker gives up either, the question is closed.

These say what can't go wrong. They don't say that a request which should succeed does: refusing
everything would meet most of them. The tests are there for that.

`specs/` has the words that the claims are written in. Read those and the `//@` comments in
`lines/src/lib.rs` to see what is claimed; `proofs/` doesn't have to be trusted.

`permits/` proves the crate that decides who may do what with which file, in the same way
(`rattle/prove.sh permits`, 4 seconds and 0.8 GB):

- No function can panic or run for ever.
- Nothing can be read, listed, opened or changed without the right to, nor by a line that was closed.
  It is the same with making files or folders, renaming and deleting.
- Whoever passes a line on can give the same rights or fewer, and to the same file only.
- What was opened in a folder has that folder's rights and account, never others. For an app, these never
  include the right to change a file, to make one, to make a folder, to rename or to delete: no folder gives any of them.
- An app's right to change is for one file only, and is handed over only with the right to read it. Its right to
  make files is for a folder only, and never comes with another. Whoever started the desk can give the
  right to change, and can't use it.
- Whoever may make files gets a line that is good for saving one new file, and for nothing else. When the file
  is there, that line changes to lead to it, with the same rights, and no other line changes.
- A line to make a folder, to rename or to delete is for one name in the folder that it came from, and has none of the
  other rights. It can't be passed on, and nothing can be opened with it. Whoever started the desk can give these rights and
  can't use them.
- No number of a line comes twice, also not after it was closed: each new one is above all that
  were given before. It is the same with the numbers of accounts.
- Ending an account leaves none of its lines.

Not proved there: how many lines an account may have, that the kernel gives `desk` the right
number with each question, that `desk` asks at every step and passes on only what it may, that
what was opened in a folder is really in it: `desk` checks the name, and the reader finds the file. Nor that
a new file has the name that was asked for and replaces nothing, and that the number which `desk` gives for
it is that of the file just made. Nor which name a line is for, that it still leads to the same thing, that a rename
replaces nothing, or that a deleted folder was empty.

`finish/` proves the crate with the rules for saving a file (`rattle/prove.sh finish`, about
half a minute and 1 GB). `desk` and `samples` use that crate. For any order of calls, with crashes and
restarts in between:

- No function can panic or run for ever.
- Storage publishes a save at most once, and only after it was accepted with the revision that
  it was based on. Desk never sends an order or a draft twice.
- "Not saved" is never said about something that was published before, and what it was said about is
  never published later. What desk cancelled was never sent, and never is.
- "Saved" is only said after storage confirmed this very save, with that revision, and it says the
  same when asked again.
- Desk only sends what its owner asked for with the same right and the same edit, and only once each
  byte was reported, one piece after the other.
- While an answer is missing the gate stays closed. It opens for the answer to that very order, or
  for a recovery that was asked for and completed. One that was interrupted can't open it.
- Nothing but a new start ends a doubt, and a driver that dies while work is outstanding leads to doubt.
- A refused call changes nothing, except that a wrong piece drops its draft, and a senseless
  revision leads to doubt.
- An app can only cancel or replace its own drafts. When it ends, none of them is left.
- "On disk", "earlier", "changed" and "deleted" are only shown when the work is over, the drive isn't in doubt,
  and this very file was compared for this very draft.

Not proved there: that desk and storage are connected rightly, since each is proved alone and the
caller has to pass orders, answers and recoveries on unchanged; what the header of
`finish/src/lib.rs` asks of the caller; that messages mean the same after packing and unpacking; how
much memory drafts may take; and that "published" or "confirmed" is true of the drive.

`blocks/` proves the crate with the rules of the memory allocator (`rattle/prove.sh blocks`, 5
seconds). The kernel and every app use it. For any requests, in any order:

- No function can panic or run for ever.
- What is given out was free in all its bytes, and no longer is. So nobody gets memory that
  somebody else still has.
- It is as long as was asked for, rounded up to 16 bytes, and at a multiple of what was asked for.
- Nothing else changes: all other free memory stays free, and no memory is lost.
- It refuses only if there is no place for it, and otherwise takes the first one.
- What is given back is free again, and becomes one block with free neighbours. The count of free
  bytes is always right.
- The list of free blocks is only ever read and written in free memory, or in what is just being
  given back.

Not proved there: `heap/`, the few lines that do the reading and writing with `unsafe`. The
proof takes from them that what is read at an address is what was last written there. Nor what
`heap` asks of its users: that memory given to it is real and unused, and that each piece is given
back once, with the size that it was asked for, and not used any more. In the kernel and the apps,
safe Rust sees to the latter. Nor that alignments are powers of two, which Rust's `Layout` sees to.

`elf/` proves the crate that loads apps (`rattle/prove.sh elf`, 3 seconds). For any file, also one
made to do harm:

- No function can panic or run for ever.
- Loading only reaches addresses within 1 GB from the app's start.
- Every page that it adds has a part of the file's own list, with exactly the access that the file gives that
  part. A part that wants to be writable and executable is refused, and no page is ever both.
- If loading succeeds, the app starts inside a part that the file marks as executable, and all pages of
  that part are there and are executable.

Not proved there: that the right bytes get into the pages, that the pointers in the app are moved
rightly, and that a good file is accepted. Every app that starts tests these, and so do the crate's
own tests. Nor that the kernel's pages do what the proof takes from them: that a page is only added where
none was, with the access that was asked for, and that copying changes no access.
`kernel/src/elf.rs` connects the two, and `hal` checks every address once more.

For both, the numbers are those of a 64-bit processor. Cairn has no other.

The proofs were tried with mistakes put in on purpose: 25 in `blocks` and 47 in `elf`. Each was
noticed. Two more changes to `elf` did no harm, and passed.

Not proved for `lines`, and so still to be trusted or tested:

- That a family has at most 16 containers.
- That everybody who ends with a container is found: only up to 64 steps from child to parent. There
  are 64 places and nobody is their own ancestor, so that is enough, but this last part isn't proved.
- What `start`, `start_with` and `cancel` give when they succeed. Proved is only that they keep
  the rules, and that a refusal changes nothing. The kernel doesn't use them yet, nor `hand`,
  `make`, `ask_for` and `leave`.
- That each child has one parent with one handle to it, that only a parent can use `hand`,
  `ask_for`, `start` and `cancel`, and which identity `reserve` gives.
- That a maker is told when the last holder of a line closes it or ends, and that the lifetime noted with
  a question to a child stays the same when it is taken.
- That the kernel uses `lines` rightly. It has to start with empty tables (that the rules hold for
  those is proved), change them only through these functions, give a new app only what its
  starter holds, ask only for somebody who isn't waiting, and wake whoever has a closed
  question after each cut and each end. It does all of this, by reading and by the tests.
- Whose turn it is, copying the messages, time limits, and waiting for an app to end.
- rustc, which makes the program that runs, and Rattle itself. This goes for every proof here.

### Running them

GitHub proves every crate on each push and pull request (`.github/workflows/checks.yml`). By hand, as
root on Linux with 8 GB of memory:

    rattle/setup.sh             # once, about two minutes: fetches Rattle, and checks its logic and library
    rattle/prove.sh             # every crate, under a minute
    rattle/prove.sh permits     # or only one

`setup.sh` gets the compiler that others built (see `docs/DECISIONS.md`) and stops if it isn't the very file
that was checked before. The rest is Rattle's own source, at one fixed commit. All of it goes to `/root/rattle`,
`/root/rattle-prebuilt` and `/root/rp`, unless `RATTLE`, `PREBUILT` and `PROOFS` name other folders. The
compiler only ever runs through `alone.sh`, without network and with one folder to write to. Of Rattle's library,
the contracts are checked. That its code keeps to them is for Rattle's own proofs, which don't run here.

A new crate is included as soon as it has a folder here with `proofs/`. One that has `//@` claims and no
such folder fails. What no check can notice is a claim that was taken out or made weaker, here or in
`specs/`. So look at those lines in every change.

## Twins

`compare.sh` checks that each does the same as the Rust part.

| Part | Twin of | What is compared |
|---|---|---|
| `heap/` | `blocks/`, through `heap/` | The address given for each of 20,000 random steps of allocating and freeing |
| `zstd/` | `zstd/src` | The length and hash of the output, or the error, for each stream in `zstd/tests`: whole, with too little room, and after 60 random changes |

Nothing is proved about these. `compare.sh` uses the first-stage compiler, which skips
proofs and doesn't check borrows.

The heap twin keeps free blocks in a table of 128, where the Rust one keeps them
inside the free memory. Safe Rattle can't do that, and raw pointers need long proofs
by hand. The choices that it makes are the same. It is older than the proof of `blocks`, which says more.

## Setting up `compare.sh`

On Linux, with 8 GB of memory:

    git clone https://github.com/anthropics/rattle && cd rattle/antt
    CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=64 \
        CARGO_PROFILE_RELEASE_OPT_LEVEL=1 cargo build --release --package antt -j 1
    export RATTLE=$(dirname "$PWD")

The three settings keep it within memory, and make it slower. With 16 GB, try without
them. Then:

    rattle/compare.sh                         # in Cairn's folder: every part
    rattle/compare.sh zstd                    # or only one
    rattle/build.sh FILE.rt PROGRAM           # to compile any one file

The first run compiles Rattle's core library, which took 51 minutes on two cores.
Later ones take about two and a half minutes. Programs can use the core library only,
so they have no way to print: `main` returns a number from 0 to 255.

Tested with Rattle 3237c14.
