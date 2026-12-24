//! The kernel. Everything here is safe Rust: `unsafe` won't compile.
//!
//! It is one loop: let a container run, look at why it stopped, deal with it.
#![no_std]
#![no_main]

extern crate alloc;

mod apps;
mod console;
mod container;
mod elf;
mod font;
mod input;
mod turns;
mod kernel;

pub const NAME: &str = "Cairn";

hal::entry!(start);

fn start(machine: hal::Machine) -> ! {
    kernel::Kernel::new(console::Console::new(machine.screen)).run()
}

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    use core::{fmt::Write, sync::atomic::{AtomicBool, Ordering::Relaxed}};
    // If even this fails, don't try again.
    static TRIED: AtomicBool = AtomicBool::new(false);
    if !TRIED.swap(true, Relaxed) {
        let _ = write!(console::Serial, "\nKERNEL STOPPED: {info}\n");
        if let Some(mut screen) = console::LastWords::new() {
            let _ = write!(screen, "{NAME} had to stop.\n\nSomething went wrong in the system itself or in the computer's hardware, or this \
                computer lacks something that Cairn needs. Stopping is the safe thing to do then. To start again, hold the power button until the computer is off, \
                and then turn it on.\n\nWhat went wrong:\n{info}\n");
        }
    }
    hal::halt()
}
