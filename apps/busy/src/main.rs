#![no_std]
#![no_main]

rt::app!(main);

fn main(_: rt::App) {
    loop {
        core::hint::spin_loop();
    }
}
