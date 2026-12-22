//! Shows how a .zst file is put together, one step at a time.
//!
//!     cargo run -p zstd --example walk FILE.zst

use zstd::frame::{self, BlockHeader, BlockKind};
use zstd::huffman::{Table, Weights};
use zstd::literals::{self, Kind};
use zstd::sequences::{self, Reader, Recent, Tables};
use zstd::{Error, MAX_BLOCK};

/// How many sequences to print from each block.
const SHOWN: usize = 12;

fn main() {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("Which file? Try: cargo run -p zstd --example walk FILE.zst");
        std::process::exit(2);
    };
    let input = std::fs::read(&path).unwrap_or_else(|e| panic!("I couldn't read {path}: {e}"));
    let mut output = Vec::new();
    if let Err(e) = walk(&input, &mut output) {
        println!("\nThis is as far as it goes: {e}.");
        std::process::exit(1);
    }
    println!("\n{} bytes became {}. The start of the file:\n", input.len(), output.len());
    println!("  {}", text(&output[..output.len().min(300)]));
}

fn text(bytes: &[u8]) -> String {
    bytes.escape_ascii().to_string()
}

fn walk(input: &[u8], output: &mut Vec<u8>) -> Result<(), Error> {
    let mut at = 0;
    loop {
        if at > 0 && at == input.len() {
            return Ok(());
        }
        if let Some(len) = frame::skippable(&input[at..])? {
            println!("A skippable frame of {len} bytes, which holds no data of ours.");
            at += len;
            continue;
        }
        let header = frame::Header::read(&input[at..])?;
        println!("FRAME at byte {at}, with a header of {} bytes.", header.len);
        match header.content_size {
            Some(size) => println!("  It will unpack to {size} bytes."),
            None => println!("  It doesn't say how long the original was."),
        }
        println!("  Copies may reach {} bytes back.", header.window);
        at += header.len;

        let start = output.len();
        let max = header.max_block();
        let mut huffman = Table::new();
        let mut huffman_ready = false;
        let mut tables = Tables::new();
        let mut tables_ready = false;
        let mut recent = Recent::new();
        for number in 1.. {
            let block = BlockHeader::read(input, at)?;
            at += 3;
            let stored = if block.kind == BlockKind::Repeat { 1 } else { block.size };
            let data = input.get(at..at + stored).ok_or(Error::Truncated)?;
            at += stored;
            if block.size > max {
                return Err(Error::BlockTooBig);
            }
            let block_start = output.len();
            let last = if block.last { ", the last one" } else { "" };
            match block.kind {
                BlockKind::Raw => {
                    println!("\nBLOCK {number}{last}: {stored} bytes, stored as they are.");
                    output.extend(data);
                }
                BlockKind::Repeat => {
                    println!("\nBLOCK {number}{last}: '{}', {} times.", text(data), block.size);
                    output.extend(std::iter::repeat_n(data[0], block.size));
                }
                BlockKind::Compressed => {
                    println!("\nBLOCK {number}{last}: {stored} bytes, compressed.");
                    show_literals(data)?;
                    let mut space: Box<[u8; MAX_BLOCK]> =
                        vec![0; MAX_BLOCK].into_boxed_slice().try_into().unwrap();
                    let (count, used) =
                        literals::decode(data, max, &mut huffman, &mut huffman_ready, &mut space)?;
                    println!("  They are: {}", shorten(&space[..count]));
                    let rest = &data[used..];
                    let (sequences, used) = sequences::count(rest)?;
                    let mut taken = 0;
                    println!("  SEQUENCES: {sequences}, in {} bytes.", rest.len() - used);
                    if sequences == 0 && rest.len() > used {
                        return Err(Error::BadBitstream);
                    }
                    if sequences > 0 {
                        let mut reader =
                            Reader::new(&rest[used..], sequences, &mut tables, &mut tables_ready)?;
                        let mut shown = 0;
                        while let Some(next) = reader.read()? {
                            let new = &space[..count];
                            let new =
                                new.get(taken..taken + next.literals).ok_or(Error::NotEnoughLiterals)?;
                            taken += next.literals;
                            if output.len() - block_start + next.literals + next.length > max {
                                return Err(Error::BlockTooBig);
                            }
                            output.extend(new);
                            let distance = recent.resolve(next)?;
                            if distance > output.len() - start || distance as u64 > header.window {
                                return Err(Error::BadDistance);
                            }
                            let from = output.len();
                            for i in 0..next.length {
                                output.push(output[from - distance + i]);
                            }
                            shown += 1;
                            if shown <= SHOWN {
                                println!(
                                    "    take {:<34} then copy {} from {distance} back: {}",
                                    shorten(new),
                                    next.length,
                                    shorten(&output[from..])
                                );
                            } else if shown == SHOWN + 1 {
                                println!("    ... and {} more", sequences - SHOWN);
                            }
                        }
                    }
                    println!("  Left over at the end: {}", shorten(&space[taken..count]));
                    output.extend(&space[taken..count]);
                    if output.len() - block_start > max {
                        return Err(Error::BlockTooBig);
                    }
                }
            }
            if block.last {
                break;
            }
        }
        if header.content_size.is_some_and(|size| size != (output.len() - start) as u64) {
            return Err(Error::WrongSize);
        }
        if header.checksum {
            let stored = input.get(at..at + 4).ok_or(Error::Truncated)?;
            let ours = zstd::xxh64::hash(&output[start..]) as u32;
            let same = stored == ours.to_le_bytes();
            println!("\nCHECKSUM: {ours:08x}, which {}.", if same { "matches" } else { "is WRONG" });
            if !same {
                return Err(Error::WrongChecksum);
            }
            at += 4;
        }
    }
}

fn shorten(bytes: &[u8]) -> String {
    match bytes.len() {
        0 => "nothing".into(),
        1..=24 => format!("'{}'", text(bytes)),
        n => format!("'{}'... ({n})", text(&bytes[..20])),
    }
}

fn show_literals(block: &[u8]) -> Result<(), Error> {
    let header = literals::Header::read(block)?;
    let how = match header.kind {
        Kind::Raw => "stored as they are",
        Kind::Repeat => "one byte repeated",
        Kind::Huffman => "Huffman-coded, with a new table",
        Kind::SameTable => "Huffman-coded, with the last table again",
    };
    println!("  LITERALS: {} bytes, {how}, in {} bytes.", header.count, header.packed);
    if header.kind == Kind::Huffman {
        let data = block.get(header.len..header.len + header.packed).ok_or(Error::Truncated)?;
        let (mut weights, used) = Weights::read(data)?;
        let (last, longest) = weights.last()?;
        weights.of[weights.count] = last;
        let mut common: Vec<_> = (0..=weights.count).filter(|b| weights.of[*b] > 0).collect();
        common.sort_by_key(|b| std::cmp::Reverse(weights.of[*b]));
        let names: Vec<_> = common.iter().take(8).map(|b| format!("'{}'", text(&[*b as u8]))).collect();
        println!("  The table takes {used} of those. Shortest codes: {}. Longest: {longest} bits.", names.join(" "));
        println!("  It leaves out '{}', whose code can only be what remains.", text(&[weights.count as u8]));
    }
    Ok(())
}
