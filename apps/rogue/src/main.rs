//! A disk driver that has turned bad. It needs no `unsafe`: whoever controls a
//! drive can tell it to put data anywhere. The tests check that it can't.
#![no_std]
#![no_main]

use rt::{alloc::{vec, vec::Vec}, say, sleep, App};
rt::app!(main);

fn main(app: App) {
    let Some(screen) = app.screen else { return };
    let Some(disk) = app.disk else { return say!(screen, "I wasn't given a drive to misuse.") };
    if app.argument == "registers" {
        if disk.open().is_err() { return }
        let Some(group) = (0..6).find(|g| disk.registers(*g).is_ok()) else { return say!(screen, "It has no registers.") };
        let mapped = (0..1_000_000).take_while(|_| disk.registers(group).is_ok()).count();
        return say!(screen, "{}", if mapped < 5000 { "I was refused more registers." } else { "I got registers without end." });
    }
    let mut drive = match disks::Drive::open(disk) {
        Ok(drive) => drive,
        Err(reason) => return say!(screen, "I can't start: {reason}."),
    };
    if app.argument == "write" {
        return say!(screen, "{}", match write(&mut drive) {
            Ok(()) => "All of it came back.".into(),
            Err(reason) => rt::alloc::format!("It went wrong: {reason}."),
        });
    }
    let (target, about) = match app.argument.as_str() {
        "interrupt" => (0xFEE0_0000, "fake an interrupt"),
        "nearby" => (drive.beyond().unwrap_or(0), "write just past the memory it may use"),
        _ => (0x0010_0000, "overwrite the kernel's memory"),
    };
    say!(screen, "Telling the drive to {about}...");
    let _ = drive.read_to(0, target);
    sleep(100);
    say!(screen, "Still here.");
}
/// Not an attack: it checks that the drive writes what it is told, where it is told, and nothing
/// that isn't there. Writes blocks 20 to 33, 40, and the last one, which `tests/run.py` knows.
fn write(drive: &mut disks::Drive) -> Result<(), &'static str> {
    let last = drive.blocks() - 1;
    let bytes = |block: u64| (0..disks::BLOCK).map(move |i| (i as u64 * 7 + block * 13 + (i as u64 >> 8)) as u8);
    for (first, count) in [(20, disks::MOST as u64), (40, 1), (last, 1)] {
        let data: Vec<u8> = (first..first + count).flat_map(bytes).collect();
        drive.write(first, &data)?;
        let mut back = vec![0; data.len()];
        drive.read(first, &mut back)?;
        if back != data {
            return Err("something else came back");
        }
    }
    let block = [1; disks::BLOCK];
    let beyond = [last + 1, u64::MAX, u64::MAX / 8, 1 << 61];
    if beyond.iter().any(|at| drive.write(*at, &block).is_ok()) || drive.write(last, &[1; 2 * disks::BLOCK]).is_ok() {
        return Err("it wrote past the end");
    }
    if [0, 1, 4095, 4097, (disks::MOST + 1) * disks::BLOCK].iter().any(|n| drive.write(0, &vec![1; *n]).is_ok()) {
        return Err("it wrote something that isn't whole blocks");
    }
    drive.flush()
}
