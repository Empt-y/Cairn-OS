//! A disk driver that has turned bad. It needs no `unsafe`: whoever controls a
//! drive can tell it to put data anywhere. The tests check that it can't.
#![no_std]
#![no_main]

use rt::{say, sleep, App};
rt::app!(main);

fn main(app: App) {
    let Some(screen) = app.screen else { return };
    let Some(disk) = app.disk else { return say!(screen, "I wasn't given a drive to misuse.") };
    let mut drive = match virtio::Drive::open(disk) {
        Ok(drive) => drive,
        Err(reason) => return say!(screen, "I can't start: {reason}."),
    };
    let (target, about) = match app.argument.as_str() {
        "interrupt" => (0xFEE0_0000, "fake an interrupt"),
        "nearby" => (0x0100_2000, "write just past the memory it may use"),
        _ => (0x0010_0000, "overwrite the kernel's memory"),
    };
    say!(screen, "Telling the drive to {about}...");
    let _ = drive.read_to(0, target);
    sleep(100);
    say!(screen, "Still here.");
}
