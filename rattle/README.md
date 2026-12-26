# Rattle parts of Cairn

Rule 6 is to use Rattle wherever possible. It can't yet make programs that run inside
Cairn. So there are two kinds of parts here: proofs about Rust source that Rattle accepts
too, and twins of Rust parts, which run on Linux.

## Proofs

`lines/` proves the crate of the same name, which decides who may ask whom, who gets the
answer, and what happens when an app ends with all that it started. It is the very source that
rustc compiles.

    rattle/prove.sh lines       # 15 seconds and 2.5 GB, prints ALL PROVED or what is open

Proved, for every order of steps and with any numbers from any app:

- No function can panic or run for ever.
- An answer is only accepted from the one who took the question, for that question, once.
- Nobody gets a line other than from its maker or from somebody who holds it.
- Whoever cuts a line cuts it for all, and whoever waits for an answer through it is told.
- When containers end, one (`leave`) or a whole set at once (`leave_set`), nothing leads to them any
  more and nobody waits for them. Nobody else gains anything, and the lines of the others keep
  their numbers. What holds always holds again after the set has gone, though not halfway through:
  the kernel must not hand out anything in between, and doesn't.
- No circle of questions can come about.
- A line's number always stays the one that its maker chose.

`specs/` has the words that the claims are written in. Read those and the `//@` comments in
`lines/src/lib.rs` to see what is claimed; `proofs/` doesn't have to be trusted.

`permits/` proves the crate that decides who may do what with which file, in the same way
(`rattle/prove.sh permits`, 4 seconds and 0.8 GB):

- No function can panic or run for ever.
- Nothing can be read, listed or opened without the right to, nor by a line that was closed.
- Whoever passes a line on can give the same rights or fewer, and to the same file only.
- What was opened in a folder has that folder's rights and account, never others.
- No number of a line comes twice, also not after it was closed: each new one is above all that
  were given before. It is the same with the numbers of accounts.
- Ending an account leaves none of its lines.

Not proved there: how many lines an account may have, that the kernel gives `desk` the right
number with each question, that `desk` asks at every step and passes on only what it may, and that
what was opened in a folder is really in it: `desk` checks the name, and the reader finds the file.

Not proved for `lines`, and so still to be trusted or tested:

- That the kernel uses `lines` rightly. One claim rests on it: a container that lets go of a
  line isn't waiting for an answer at that moment.
- Whose turn it is, copying the messages, time limits, and waiting for an app to end.
- rustc, which makes the program that runs, and Rattle itself.

`prove.sh` needs the full compiler, set up in `/root/rattle-prebuilt`, with its library
proofs and lists in `/root/rp`. Setting those up isn't automated yet.

## Twins

`compare.sh` checks that each does the same as the Rust part.

| Part | Twin of | What is compared |
|---|---|---|
| `heap/` | `heap/src/lib.rs` | The address given for each of 20,000 random steps of allocating and freeing |
| `zstd/` | `zstd/src` | The length and hash of the output, or the error, for each stream in `zstd/tests`: whole, with too little room, and after 60 random changes |

Nothing is proved about these yet. `compare.sh` uses the first-stage compiler, which skips
proofs and doesn't check borrows.

The heap twin keeps free blocks in a table of 128, where the Rust one keeps them
inside the free memory. Safe Rattle can't do that, and raw pointers need long proofs
by hand. The choices that it makes are the same.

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
