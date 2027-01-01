# No C or C++

The owner's rule 7: remove C and C++ entirely, from the compiler to the maths
library and beyond. This is the list of where they are. Checked on 2026-12-22.

## Inside Cairn: none

The kernel and all apps are built from Rust alone. There is no libc: apps talk to
the kernel through `rt`. `tests/no_c.py` asks the linker what it used, because
Rust's own support library does hold some objects built from C. None are used.

## About to come in, unless we take care

| What | Where the C is | Instead |
|---|---|---|
| zstd, for reading LCHFS | The `zstd` crate wraps the C library | Done: our own decoder in `zstd/`, with a Rattle twin. Writing compressed data will need a compressor too |
| BLAKE3 | The `blake3` crate builds C and assembly by default | Its `pure` option, or our own checked against the official tests |
| Post-quantum and other cryptography | Many crates wrap C libraries | Only crates in pure Rust |
| TPM keys | `tss-esapi` wraps a C library | Talk to the TPM directly, later |
| Maths functions | Usually libm | Rust's core has none for floats, so write them in Rattle when an app needs them |

## The tools that build and test it

| Tool | Written in | Way out |
|---|---|---|
| LLVM and LLD, inside Rust's compiler | C++ | Rattle's own compiler makes machine code and links without LLVM. For Rust code meanwhile, try Cranelift, a code generator in Rust |
| Rattle's proof tool, AnTT | Rust, with one C memory allocator (mimalloc) | It is built by Rust, so by LLVM. Replace the allocator, then build it with Cranelift or port it to Rattle |
| Bash and the other tools that Rattle's first stage uses | C | A small build tool of our own |
| QEMU, Python | C | Only for testing, and never part of Cairn. Real hardware is the way out. Python's zstd made `zstd/tests/streams.txt`, and `against_reference.py` compares ours with it |
| Linux or Windows | C | Build Cairn on Cairn |

## Underneath

A PC's own firmware is mostly C, and it starts Cairn. It is dismissed at start, but
some of it stays active out of sight. On a few PCs it can be replaced with open
firmware, though that is largely C as well. This is the last and hardest part, and on
most PCs out of our hands.

## Order

1. Keep C out of Cairn: pure crates, our own zstd decoder, `tests/no_c.py`.
2. Build parts of Cairn with Rattle's compiler, which needs no LLVM.
3. Make that compiler run on Cairn, and build itself there.
4. Have it build all of Cairn. Then no C++ has touched the result, apart from the
   compiler's first ancestor. Building it by two separate routes and comparing the
   results is how to show that the ancestor left nothing behind.
