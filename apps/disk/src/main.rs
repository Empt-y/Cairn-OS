//! The disk service. Every line to it can read the drive. Only one that was made for that can
//! write, and only whoever started the service can have it made (`rt::LINE_TO_WRITE`).
//!
//! Requests: "size", or "read", a block number as 8 bytes, and how many as one byte, or "writ",
//! a block number, and the bytes of 1 to 14 blocks, or "flus", which makes all that was
//! written before safe from a power cut. The answer is a 0 and then the number of blocks,
//! their bytes or nothing, or a 1 and then a reason.
//! A 2 in place of the 1 means that there is no use in asking anything else. Then this
//! service ends, and the next one that is started looks at the drive afresh.
#![no_std]
#![no_main]

use rt::{alloc::{string::String, vec, vec::Vec}, App};
use virtio::{Drive, BLOCK};
rt::app!(main);

fn main(app: App) {
    let mut drive = match app.disk {
        Some(disk) => Drive::open(disk),
        None => Err("I found no disk drive that I can use".into()),
    };
    rt::serve_with_rights(|may_write, request| {
        // This comes first, so it doesn't depend on the drive or on what else is asked.
        if !may_write && !matches!(request, b"size" | [b'r', b'e', b'a', b'd', ..]) {
            return ([&[1], &b"this line can only read"[..]].concat(), true);
        }
        let result = match &mut drive {
            Ok(drive) => answer(drive, request).map_err(String::from),
            Err(reason) => Err(reason.clone()),
        };
        match result {
            Ok(data) => ([&[0], data.as_slice()].concat(), true),
            Err(reason) => {
                let useless = drive.as_ref().map_or(true, |drive| drive.is_silent());
                ([&[1 + useless as u8], reason.as_bytes()].concat(), !useless)
            }
        }
    });
}

fn answer(drive: &mut Drive, request: &[u8]) -> Result<Vec<u8>, &'static str> {
    match request {
        b"size" if drive.is_silent() => Err("the drive didn't answer"),
        b"size" => Ok(drive.blocks().to_le_bytes().into()),
        [b'r', b'e', b'a', b'd', number @ .., count] => {
            let number = number.try_into().map_err(|_| "unknown request")?;
            let mut blocks = vec![0; *count as usize * BLOCK];
            drive.read(u64::from_le_bytes(number), &mut blocks)?;
            Ok(blocks)
        }
        [b'w', b'r', b'i', b't', rest @ ..] => {
            let (number, data) = rest.split_first_chunk().ok_or("unknown request")?;
            drive.write(u64::from_le_bytes(*number), data)?;
            Ok(Vec::new())
        }
        b"flus" => drive.flush().map(|_| Vec::new()),
        _ => Err("unknown request"),
    }
}
