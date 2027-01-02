//! The hardware layer: the one part of the kernel that may use `unsafe`.
//!
//! Everything public here is safe to call. The rest of the kernel is compiled
//! with `unsafe` forbidden, so a memory bug can only come from this crate, from
//! `heap`, or from the compiler.
//!
//! One rule keeps this simple: the kernel runs on one CPU with interrupts off.
//! It only takes interrupts while an app runs or while it is idle.
#![no_std]
#![deny(unsafe_op_in_unsafe_fn)]

mod boot;
mod cpu;
mod devices;
mod iommu;
mod memory;
mod pci;
mod space;

pub use boot::{choices, screen_for_last_words, Choices, Machine};
pub use cpu::{cycles, cycles_per_ms, halt, idle, random, run, ticks, Context, Fault, Trap, TICKS_PER_SECOND};
pub use devices::{clock, has_keyboard, has_serial, keyboard_scancode, serial_receive, serial_send, DateTime, Framebuffer, Power};
pub use iommu::{device_fault, devices_held, AttachError, Held};
pub use memory::{free_frames, heap_free, total_frames, Frame, PAGE};
pub use pci::{find_disks, find_usb, Device};
pub use space::{Access, MapError, OutsideContainer, Space, Wrong, USER_END, USER_START};

use core::cell::{Cell, UnsafeCell};

/// A global that is only used by one caller at a time, which it checks.
pub(crate) struct Global<T> {
    busy: Cell<bool>,
    value: UnsafeCell<T>,
}
// SAFETY: one CPU, and interrupt handlers never touch a Global.
unsafe impl<T> Sync for Global<T> {}
impl<T> Global<T> {
    pub const fn new(value: T) -> Self {
        Self { busy: Cell::new(false), value: UnsafeCell::new(value) }
    }
    pub fn with<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        assert!(!self.busy.replace(true), "a global was used twice at once");
        // SAFETY: `busy` says that nobody else has it.
        let result = f(unsafe { &mut *self.value.get() });
        self.busy.set(false);
        result
    }
}

/// Names the function that the kernel starts in.
#[macro_export]
macro_rules! entry {
    ($main:path) => {
        const _: () = {
            #[no_mangle]
            extern "Rust" fn kernel_main(machine: $crate::Machine) -> ! {
                $main(machine)
            }
        };
    };
}
