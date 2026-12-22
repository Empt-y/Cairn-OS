# Design

An operating system designed and written by AI, from the kernel up, along with
the things it needs: its file system, language, compiler and apps. "Cairn" is a
working name; it appears once in the code, in `kernel/src/main.rs`.

## Rules

These come from the project's owner. Changing one needs their say-so.

1. **Every app runs in a container.** There is no other way to run one, and that
   includes the shell and, later, drivers and system services.
2. **Memory safe by design.** `unsafe` is forbidden except in the few crates that
   can't exist without it.
3. **Intuitive to use.** Someone who has never seen it should manage without a manual.
4. **No third-party crates unless absolutely essential.** Cryptography is the one
   standing exception. Each crate is recorded in DECISIONS.md, with why.
5. **Post-quantum cryptography only.** Nothing may rest on RSA, elliptic curves
   or classical Diffie-Hellman alone. Hybrids that add a classical method to a
   post-quantum one are fine.

`tests/run.py` checks what it can of rules 1, 2 and 4 on every run.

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

## Memory safety

Four crates may use `unsafe`:

| Crate | Why |
|---|---|
| `hal` | Page tables, registers and devices |
| `heap` | A memory allocator |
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
them stays inside the container or crate that uses them.

One consequence of rule 5: most websites still prove who they are with classical
signatures alone, so a browser that follows it strictly couldn't open them.

## Stages

Each ends in something that boots.

1. **Kernel** (in progress): containers, memory protection, multitasking.
2. **Disk:** a driver, itself in a container, then read-only LCHFS. Done when a
   pool made on Windows can be read here.
3. **Writable LCHFS** directly on a disk, checked with its existing tests. Apps
   get folders as slots.
4. **Language:** a fork of Rattle (Apache 2.0, unmaintained) that runs without
   Linux. Then rewrite and prove small parts, starting with `heap` and `elf`.
   This is research and may fail, so nothing earlier depends on it.
5. **The rest:** talking between containers, graphics, USB, networking, installing
   signed apps, and our own compiler running on it.

## LCHFS

LCHFS is to be Cairn's main file system. It is log-structured, and finds data by its
content: files are split into chunks, each known by its hash, so damage is noticed and
nothing is stored twice. Nothing is overwritten in place, so a crash can't lose the last
complete version. It is a separate project that isn't open source. Its code, and notes on
how it works inside, don't belong in this repository.
