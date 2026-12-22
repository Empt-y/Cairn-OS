//! Tests against streams that the reference zstd made or checked: see make_streams.py.

use std::collections::BTreeSet;
use zstd::huffman::Weights;
use zstd::frame::{self, BlockHeader, BlockKind};
use zstd::{decompress, literals, sequences, xxh64, Error, Scratch, MAX_BLOCK};

struct Stream {
    name: &'static str,
    len: usize,
    half_hash: u32,
    data: Vec<u8>,
}

fn from_hex(hex: &str) -> Vec<u8> {
    (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect()
}

/// Streams that have to give an error: a name, the error and the stream.
fn bad_streams() -> impl Iterator<Item = (&'static str, &'static str, Vec<u8>)> {
    include_str!("bad.txt").lines().map(|line| {
        let parts: Vec<&str> = line.split(';').collect();
        (parts[0], parts[1], from_hex(parts[2]))
    })
}

fn streams() -> Vec<Stream> {
    include_str!("streams.txt")
        .lines()
        .map(|line| {
            let parts: Vec<&str> = line.split(';').collect();
            Stream {
                name: parts[0],
                len: parts[1].parse().unwrap(),
                half_hash: u32::from_str_radix(parts[2], 16).unwrap(),
                data: from_hex(parts[3]),
            }
        })
        .collect()
}

fn scratch() -> Box<Scratch> {
    vec![0; MAX_BLOCK].into_boxed_slice().try_into().unwrap()
}

fn unpack(data: &[u8], room: usize) -> Result<Vec<u8>, Error> {
    let mut output = vec![0; room];
    let len = decompress(data, &mut output, &mut scratch())?;
    output.truncate(len);
    Ok(output)
}

#[test]
fn every_stream_unpacks() {
    for s in streams() {
        let output = unpack(&s.data, s.len).unwrap_or_else(|e| panic!("{}: {e}", s.name));
        assert_eq!(output.len(), s.len, "{}", s.name);
        assert_eq!(xxh64::hash(&output) as u32, s.half_hash, "{}", s.name);
    }
}

/// Every reason to refuse a stream is tried, and gives the right error.
#[test]
fn bad_streams_give_the_right_error() {
    let mut seen = BTreeSet::new();
    for (name, error, data) in bad_streams() {
        let answer = unpack(&data, 1 << 18).map(|output| output.len());
        assert_eq!(format!("{answer:?}"), format!("Err({error})"), "{name}");
        seen.insert(error);
    }
    assert_eq!(seen.len(), 13, "not every error is tried: {seen:?}");
    assert_eq!(unpack(b"", 10), Err(Error::Truncated));
}

/// The streams are only a good test if they use everything.
#[test]
fn the_streams_cover_the_format() {
    let mut seen = BTreeSet::new();
    for s in streams() {
        let mut at = 0;
        while at < s.data.len() {
            if let Some(len) = frame::skippable(&s.data[at..]).unwrap() {
                seen.insert("skippable frame".into());
                at += len;
                continue;
            }
            let header = frame::Header::read(&s.data[at..]).unwrap();
            seen.insert(format!("size given {}", header.content_size.is_some()));
            seen.insert(format!("checksum {}", header.checksum));
            seen.insert(format!("header of {}", header.len));
            seen.insert(format!("window is a power of two {}", header.window.is_power_of_two()));
            at += header.len;
            loop {
                let block = BlockHeader::read(&s.data, at).unwrap();
                at += 3;
                seen.insert(format!("block {:?}", block.kind));
                let stored = if block.kind == BlockKind::Repeat { 1 } else { block.size };
                let data = &s.data[at..at + stored];
                at += stored;
                if block.kind == BlockKind::Compressed {
                    let header = literals::Header::read(data).unwrap();
                    seen.insert(format!("literals {:?}", header.kind));
                    seen.insert(format!("literals header of {}", header.len));
                    seen.insert(format!("four streams {}", header.four_streams));
                    if header.kind == literals::Kind::Huffman {
                        seen.insert(format!("plain weights {}", data[header.len] >= 128));
                        let (weights, _) = Weights::read(&data[header.len..]).unwrap();
                        seen.insert(format!("codes of {} bits", weights.last().unwrap().1));
                    }
                    let rest = &data[header.len + header.packed..];
                    let (count, used) = sequences::count(rest).unwrap();
                    seen.insert(format!("sequences {}", count > 0));
                    seen.insert(format!("sequence count of {used}"));
                    if count > 0 {
                        for (table, shift) in [("literals", 6), ("offsets", 4), ("lengths", 2)] {
                            seen.insert(format!("{table} table mode {}", rest[used] >> shift & 3));
                        }
                    }
                }
                if block.last {
                    break;
                }
            }
            at += if header.checksum { 4 } else { 0 };
        }
    }
    let mut missing = vec![];
    let modes = ["literals", "offsets", "lengths"].iter().flat_map(|t| (0..4).map(move |m| format!("{t} table mode {m}")));
    for wanted in [
        "skippable frame", "size given true", "size given false", "checksum true", "checksum false", "block Raw",
        "block Repeat", "block Compressed", "literals Raw", "literals Repeat", "literals Huffman", "literals SameTable",
        "four streams true", "four streams false", "plain weights true", "plain weights false", "sequences true",
        "sequences false", "header of 14", "window is a power of two false", "literals header of 1",
        "literals header of 2", "literals header of 3", "literals header of 4", "literals header of 5", "codes of 11 bits",
        "sequence count of 1", "sequence count of 2", "sequence count of 3",
    ].map(String::from).into_iter().chain(modes) {
        if !seen.contains(&wanted) {
            missing.push(wanted);
        }
    }
    assert!(missing.is_empty(), "no stream has: {missing:?}");
}

/// A buffer that is one byte short has to give an error, and so does a stream
/// that ends early, wherever that is.
#[test]
fn too_little_room_or_data_is_an_error() {
    for s in streams() {
        if s.len > 0 {
            assert_eq!(unpack(&s.data, s.len - 1), Err(Error::OutputFull), "{}", s.name);
        }
        for end in 0..s.data.len() {
            let cut = unpack(&s.data[..end], s.len);
            // Only where the first of several frames ends is what is left valid.
            assert!(cut.is_err() || s.name.contains("frames"), "{} cut at {end}", s.name);
        }
    }
}

/// Any single damaged bit is either noticed or gives data of some kind, but
/// never a panic. With a checksum, it never gives different data.
#[test]
fn damage_never_panics() {
    let mut space = scratch();
    let mut output = vec![0; 1 << 19];
    for s in streams() {
        let mut data = s.data.clone();
        for bit in 0..data.len() * 8 {
            data[bit / 8] ^= 1 << (bit % 8);
            let result = decompress(&data, &mut output, &mut space);
            data[bit / 8] ^= 1 << (bit % 8);
            // The flag that says there is a checksum is itself one of the bits.
            if let (Ok(len), true, true) = (result, s.data[4] & 4 != 0, bit >= 40) {
                assert_eq!(xxh64::hash(&output[..len]) as u32, s.half_hash, "{} bit {bit}", s.name);
            }
        }
    }
}

/// An app in Cairn has 64 KiB of stack, and needs some of it for itself.
#[test]
fn a_small_stack_is_enough() {
    let run = || {
        for s in streams() {
            unpack(&s.data, s.len).unwrap();
        }
    };
    std::thread::Builder::new().stack_size(32 << 10).spawn(run).unwrap().join().unwrap();
}

/// Well-known values, which don't come from our own code.
#[test]
fn xxh64_is_right() {
    assert_eq!(xxh64::hash(b""), 0xEF46_DB37_51D8_E999);
    assert_eq!(xxh64::hash(b"a"), 0xD24E_C4F1_A98C_6E5B);
    assert_eq!(xxh64::hash(b"abc"), 0x44BC_2CF5_AD77_0999);
    assert_eq!(xxh64::hash(b"Nobody inspects the spammish repetition"), 0xFBCE_A83C_8A37_8BF1);
}

/// Decodes every stream, good and bad, whole and then damaged in ways that the
/// Rattle version repeats, in rattle/zstd/src/main.rt. Whatever decodes is tried
/// again with one byte too little room. Prints a digest of the answers, which
/// `rattle/compare.sh` passes on to it.
#[test]
fn digest_for_rattle() {
    let mut output = vec![0; 327_680];
    let mut space = scratch();
    let mut seed = 12345u64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let mut sum = 0xCBF2_9CE4_8422_2325u64;
    let (mut good, mut bad) = (0, BTreeSet::new());
    let mut try_one = |data: &[u8]| {
        let mut add = |value: u64| sum = (sum ^ value).wrapping_mul(0x100_0000_01B3);
        match decompress(data, &mut output, &mut space) {
            Ok(len) => {
                add(len as u64);
                add(xxh64::hash(&output[..len]));
                if len > 0 {
                    add(decompress(data, &mut output[..len - 1], &mut space).unwrap_err() as u64 + 1);
                }
                good += 1;
            }
            Err(error) => {
                add(error as u64 + 1);
                bad.insert(format!("{error:?}"));
            }
        }
    };
    for mut data in streams().into_iter().map(|s| s.data).chain(bad_streams().map(|b| b.2)) {
        try_one(&data);
        for _ in 0..60 {
            let random = next();
            let near = if random & 256 == 0 { data.len().min(40) } else { data.len() };
            let place = (random >> 16) as usize % near;
            data[place] ^= random as u8;
            try_one(&data);
            data[place] ^= random as u8;
        }
    }
    println!("digest {sum} good {good} errors {bad:?}");
}
