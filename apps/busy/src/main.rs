//! Does nothing useful: it uses all the time it can get, or with "busy asleep" none.
//! With "busy hoarding" it first takes all the memory that it can get.
#![no_std]
#![no_main]

use rt::alloc::vec::Vec;
rt::app!(main);

fn main(app: rt::App) {
    if app.argument == "hoarding" {
        let mut hoard = Vec::new();
        while hoard.try_reserve_exact(1 << 12).is_ok() {
            core::mem::forget(core::mem::take::<Vec<u8>>(&mut hoard));
        }
    }
    loop {
        match app.argument.as_str() {
            "asleep" | "hoarding" => rt::sleep(60_000),
            _ => core::hint::spin_loop(),
        }
    }
}
