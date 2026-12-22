# Rattle parts of Cairn

Rule 6 is to use Rattle wherever possible. It can't yet make programs that run inside
Cairn, so for now each part here is a twin of a Rust part. It runs on Linux, and
`compare.sh` checks that the two do the same.

| Part | Twin of | What is compared |
|---|---|---|
| `heap/` | `heap/src/lib.rs` | The address given for each of 20,000 random steps of allocating and freeing |
| `zstd/` | `zstd/src` | The length and hash of the output, or the error, for each stream in `zstd/tests`: whole, with too little room, and after 60 random changes |

**Nothing is proved yet.** The first-stage compiler skips proofs, and also doesn't
check borrows. The full compiler does both, and needs a bigger machine: Rattle's
README asks for 32 GB of memory and several hours.

The heap twin keeps free blocks in a table of 128, where the Rust one keeps them
inside the free memory. Safe Rattle can't do that, and raw pointers need long proofs
by hand. The choices that it makes are the same.

## Setting up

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
