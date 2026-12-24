//! Shows what is on the disk drive: `drive`, `drive 5` for block 5, or
//! `drive check` to read all of it.
#![no_std]
#![no_main]

use rt::alloc::{format, string::String, vec::Vec};
use rt::{say, text::{ACCENT, DIM, PLAIN}, App, Ask, Line, Screen};
rt::app!(main);

fn main(mut app: App) {
    let Some(screen) = app.screen else { return };
    let Some(disk) = app.line("disk") else {
        return say!(screen, "I wasn't allowed to use your disk, so there is nothing I can show.");
    };
    if let Err(reason) = run(&screen, &disk, &app.argument) {
        say!(screen, "I can't read the drive: {reason}.");
    }
}

fn run(screen: &Screen, disk: &Line, argument: &str) -> Result<(), String> {
    let size = ask(disk, b"size")?;
    let blocks = u64::from_le_bytes(size.as_slice().try_into().map_err(|_| "the answer made no sense")?);
    match argument {
        "" => {
            say!(screen, "The drive holds {} MB.", blocks / 256);
            let mut first = Vec::new();
            for n in 0..blocks.min(16) {
                first.extend(read(disk, n, 1)?);
            }
            say!(screen, "{}", if first.iter().all(|b| *b == 0) { "It looks empty." } else { "There is something on it." });
            say!(screen, "{DIM}I can only look, so nothing here can change it. Try {ACCENT}drive 0{DIM} or {ACCENT}drive check{DIM}.{PLAIN}");
        }
        "check" => {
            // FNV-1a, to compare with what the drive should hold.
            let mut sum = 0xCBF2_9CE4_8422_2325u64;
            for n in (0..blocks).step_by(MOST) {
                for b in read(disk, n, (blocks - n).min(MOST as u64) as u8)? {
                    sum = (sum ^ b as u64).wrapping_mul(0x100_0000_01B3);
                }
            }
            say!(screen, "All {blocks} blocks can be read. {DIM}Checksum {sum:016x}{PLAIN}");
        }
        number => {
            let n: u64 = number.parse().map_err(|_| format!("{number} isn't a block number"))?;
            for (i, line) in read(disk, n, 1)?[..256].chunks(16).enumerate() {
                let hex: String = line.iter().map(|b| format!("{b:02x} ")).collect();
                let letters: String = line.iter().map(|b| if (32..127).contains(b) { *b as char } else { '.' }).collect();
                say!(screen, "  {DIM}{:>4}{PLAIN}  {hex} {ACCENT}{letters}{PLAIN}", i * 16);
            }
        }
    }
    Ok(())
}
/// The disk service reads at most this many blocks at once.
const MOST: usize = 14;
fn read(disk: &Line, block: u64, count: u8) -> Result<Vec<u8>, String> {
    let mut request = [0; 13];
    request[..4].copy_from_slice(b"read");
    request[4..12].copy_from_slice(&block.to_le_bytes());
    request[12] = count;
    ask(disk, &request).and_then(|data| if data.len() == count as usize * 4096 { Ok(data) } else { Err("the answer made no sense".into()) })
}
fn ask(disk: &Line, request: &[u8]) -> Result<Vec<u8>, String> {
    let mut answer = disk.question(request).room(MOST * 4096 + 64).send().map(|a| a.message).map_err(|_| String::from("its driver has stopped"))?;
    match answer.first() {
        Some(0) => {
            answer.remove(0);
            Ok(answer)
        }
        Some(1 | 2) => Err(String::from_utf8_lossy(&answer[1..]).into()),
        _ => Err("the answer made no sense".into()),
    }
}
