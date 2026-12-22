//! The disk service. It can read the drive, and nothing can make it write.
//!
//! Requests: "size", or "read" and a block number as 8 bytes. The answer is a 0
//! and then the number of blocks or the block's bytes, or a 1 and then a reason.
#![no_std]
#![no_main]

use rt::{alloc::vec::Vec, App};
use virtio::{Drive, BLOCK};
rt::app!(main);

fn main(mut app: App) {
    if app.channels.is_empty() {
        return;
    }
    let mut drive = match app.disk {
        Some(disk) => Drive::open(disk),
        None => Err("I found no disk drive that I can use".into()),
    };
    rt::serve(app.channels.remove(0), |request| {
        let result = match &mut drive {
            Ok(drive) => answer(drive, request),
            Err(reason) => Err(reason.as_str()),
        };
        let (first, rest) = match &result {
            Ok(data) => (0, data.as_slice()),
            Err(reason) => (1, reason.as_bytes()),
        };
        let mut out = Vec::with_capacity(1 + rest.len());
        out.push(first);
        out.extend(rest);
        out
    });
}

fn answer<'a>(drive: &mut Drive, request: &[u8]) -> Result<Vec<u8>, &'a str> {
    match request {
        b"size" => Ok(drive.blocks().to_le_bytes().into()),
        [b'r', b'e', b'a', b'd', number @ ..] => {
            let number = number.try_into().map_err(|_| "unknown request")?;
            let mut block = [0; BLOCK];
            drive.read(u64::from_le_bytes(number), &mut block)?;
            Ok(block.into())
        }
        _ => Err("unknown request"),
    }
}
