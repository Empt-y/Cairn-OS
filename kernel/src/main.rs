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
    // The screen belongs to the kernel, which just failed, so use the serial port.
    let _ = core::fmt::Write::write_fmt(&mut console::Serial, format_args!("\nKERNEL STOPPED: {info}\n"));
    loop {
        hal::idle()
    }
}
