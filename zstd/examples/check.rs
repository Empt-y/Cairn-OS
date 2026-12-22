//! Decodes many streams at once, for `tests/against_reference.py`.
//!
//! Reads streams from standard input, each after its length and the size of the
//! output buffer to give it (4 bytes each, lowest first). For each, prints either
//! the length and the XXH64 hash of the output, or the error.

use std::io::{Read, Write};

fn main() {
    let mut input = Vec::new();
    std::io::stdin().read_to_end(&mut input).unwrap();
    let mut scratch: Box<zstd::Scratch> = vec![0; zstd::MAX_BLOCK].into_boxed_slice().try_into().unwrap();
    let mut output = Vec::new();
    let mut answers = String::new();
    let mut rest = &input[..];
    while let [a, b, c, d, e, f, g, h, tail @ ..] = rest {
        let len = u32::from_le_bytes([*a, *b, *c, *d]) as usize;
        let room = u32::from_le_bytes([*e, *f, *g, *h]) as usize;
        let (stream, tail) = tail.split_at(len);
        rest = tail;
        if output.len() < room {
            output.resize(room, 0);
        }
        match zstd::decompress(stream, &mut output[..room], &mut scratch) {
            Ok(n) => answers += &format!("{n} {:016x}\n", zstd::xxh64::hash(&output[..n])),
            Err(e) => answers += &format!("{e:?}\n"),
        }
    }
    std::io::stdout().write_all(answers.as_bytes()).unwrap();
}
