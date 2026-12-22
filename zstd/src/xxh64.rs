//! XXH64, the checksum at the end of a frame. It catches accidental damage. It
//! is not a cryptographic hash, and offers no protection against tampering.

const P1: u64 = 0x9E37_79B1_85EB_CA87;
const P2: u64 = 0xC2B2_AE3D_27D4_EB4F;
const P3: u64 = 0x1656_67B1_9E37_79F9;
const P4: u64 = 0x85EB_CA77_C2B2_AE63;
const P5: u64 = 0x27D4_EB2F_1656_67C5;

fn word64(data: &[u8], at: usize) -> u64 {
    let mut bytes = [0u8; 8];
    bytes.copy_from_slice(&data[at..at + 8]);
    u64::from_le_bytes(bytes)
}

fn word32(data: &[u8], at: usize) -> u64 {
    let mut bytes = [0u8; 4];
    bytes.copy_from_slice(&data[at..at + 4]);
    u32::from_le_bytes(bytes) as u64
}

fn round(lane: u64, word: u64) -> u64 {
    lane.wrapping_add(word.wrapping_mul(P2)).rotate_left(31).wrapping_mul(P1)
}

fn merge(hash: u64, lane: u64) -> u64 {
    (hash ^ round(0, lane)).wrapping_mul(P1).wrapping_add(P4)
}

/// The XXH64 hash of `data` with a seed of zero.
pub fn hash(data: &[u8]) -> u64 {
    let mut at = 0;
    let mut hash;
    if data.len() >= 32 {
        // Four lanes, each taking every fourth word.
        let mut a = P1.wrapping_add(P2);
        let mut b = P2;
        let mut c = 0u64;
        let mut d = 0u64.wrapping_sub(P1);
        while data.len() - at >= 32 {
            a = round(a, word64(data, at));
            b = round(b, word64(data, at + 8));
            c = round(c, word64(data, at + 16));
            d = round(d, word64(data, at + 24));
            at += 32;
        }
        hash = a
            .rotate_left(1)
            .wrapping_add(b.rotate_left(7))
            .wrapping_add(c.rotate_left(12))
            .wrapping_add(d.rotate_left(18));
        hash = merge(hash, a);
        hash = merge(hash, b);
        hash = merge(hash, c);
        hash = merge(hash, d);
    } else {
        hash = P5;
    }
    hash = hash.wrapping_add(data.len() as u64);

    while data.len() - at >= 8 {
        hash ^= round(0, word64(data, at));
        hash = hash.rotate_left(27).wrapping_mul(P1).wrapping_add(P4);
        at += 8;
    }
    if data.len() - at >= 4 {
        hash ^= word32(data, at).wrapping_mul(P1);
        hash = hash.rotate_left(23).wrapping_mul(P2).wrapping_add(P3);
        at += 4;
    }
    while at < data.len() {
        hash ^= (data[at] as u64).wrapping_mul(P5);
        hash = hash.rotate_left(11).wrapping_mul(P1);
        at += 1;
    }

    hash ^= hash >> 33;
    hash = hash.wrapping_mul(P2);
    hash ^= hash >> 29;
    hash = hash.wrapping_mul(P3);
    hash ^ (hash >> 32)
}
