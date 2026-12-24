//! Does nothing useful: it uses all the time it can get, or with "busy asleep" none.
#![no_std]
#![no_main]

rt::app!(main);

fn main(app: rt::App) {
    loop {
        match app.argument.as_str() {
            "asleep" => rt::sleep(60_000),
            _ => core::hint::spin_loop(),
        }
    }
}
