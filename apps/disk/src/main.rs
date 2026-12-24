//! The disk service. It can read the drive, and nothing can make it write.
//!
//! Requests: "size", or "read", a block number as 8 bytes, and how many as one byte. The
//! answer is a 0 and then the number of blocks or their bytes, or a 1 and then a reason.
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
    rt::serve_while(|request| {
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
        _ => Err("unknown request"),
    }
}
