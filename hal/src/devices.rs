//! Screen, serial port, keyboard, clock and power.
use core::arch::asm;
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

fn outb(port: u16, value: u8) {
    // SAFETY: only the ports named in this file, none of which reach memory.
    unsafe { asm!("out dx, al", in("dx") port, in("al") value, options(nomem, nostack, preserves_flags)) }
}
fn inb(port: u16) -> u8 {
    let value;
    // SAFETY: as above.
    unsafe { asm!("in al, dx", in("dx") port, out("al") value, options(nomem, nostack, preserves_flags)) }
    value
}

pub(crate) fn outl(port: u16, value: u32) {
    // SAFETY: only for the two PCI configuration ports, in pci.rs.
    unsafe { asm!("out dx, eax", in("dx") port, in("eax") value, options(nomem, nostack, preserves_flags)) }
}
pub(crate) fn inl(port: u16) -> u32 {
    let value;
    // SAFETY: as above.
    unsafe { asm!("in eax, dx", in("dx") port, out("eax") value, options(nomem, nostack, preserves_flags)) }
    value
}

/// The screen, as rows of 32-bit pixels.
pub struct Framebuffer { base: *mut u32, pub width: usize, pub height: usize, stride: usize, bgr: bool }
impl Framebuffer {
    /// # Safety
    /// The range must be the mapped framebuffer, given to nobody else.
    pub(crate) unsafe fn new(base: u64, width: usize, height: usize, stride: usize, bgr: bool) -> Self {
        Self { base: base as *mut u32, width, height, stride, bgr }
    }
    /// The pixel value for a colour given as 0xRRGGBB.
    pub fn color(&self, rgb: u32) -> u32 {
        if self.bgr { rgb } else { rgb.swap_bytes() >> 8 }
    }
    /// Draw a run of pixels. Whatever falls off the screen is left out.
    pub fn draw(&mut self, x: usize, y: usize, pixels: &[u32]) {
        if x >= self.width || y >= self.height {
            return;
        }
        for (i, &p) in pixels.iter().take(self.width - x).enumerate() {
            // SAFETY: x + i < width <= stride and y < height, checked above.
            unsafe { self.base.add(y * self.stride + x + i).write_volatile(p) }
        }
    }
}

const COM1: u16 = 0x3F8;
pub(crate) fn init() {
    // Mask the two old interrupt controllers; we use the CPU's own timer.
    outb(0x21, 0xFF);
    outb(0xA1, 0xFF);
    for (register, value) in [(1, 0), (3, 0x80), (0, 1), (1, 0), (3, 3), (2, 0xC7), (4, 3)] {
        outb(COM1 + register, value);
    }
    // Keyboard controller: translate to the classic codes, no interrupts, mouse off.
    let ready = || (0..100_000).any(|_| inb(0x64) & 2 == 0);
    if inb(0x64) != 0xFF {
        for (port, value) in [(0x64, 0xA7), (0x64, 0x60), (0x60, 0x64), (0x64, 0xAE)] {
            ready();
            outb(port, value);
        }
        while keyboard_scancode().is_some() {}
    }
}
pub fn serial_send(byte: u8) {
    if (0..100_000).any(|_| inb(COM1 + 5) & 0x20 != 0) {
        outb(COM1, byte);
    }
}
pub fn serial_receive() -> Option<u8> {
    let status = inb(COM1 + 5);
    (status != 0xFF && status & 1 != 0).then(|| inb(COM1))
}
pub fn keyboard_scancode() -> Option<u8> {
    let status = inb(0x64);
    if status == 0xFF || status & 1 == 0 {
        return None;
    }
    let code = inb(0x60);
    (status & 0x20 == 0).then_some(code) // bit 5: it came from the mouse
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct DateTime { pub year: u16, pub month: u8, pub day: u8, pub hour: u8, pub minute: u8, pub second: u8 }

/// The battery-backed clock. Reads until two readings agree.
pub fn clock() -> DateTime {
    fn cmos(register: u8) -> u8 {
        outb(0x70, register);
        inb(0x71)
    }
    fn read() -> DateTime {
        for _ in 0..1_000_000 {
            if cmos(0x0A) & 0x80 == 0 { break }
        }
        let mode = cmos(0x0B);
        let number = |v: u8| if mode & 4 == 0 { (v >> 4) * 10 + (v & 15) } else { v };
        let raw = cmos(4);
        let mut hour = number(raw & 0x7F);
        if mode & 2 == 0 {
            hour = hour % 12 + if raw & 0x80 != 0 { 12 } else { 0 };
        }
        DateTime { year: 2000 + number(cmos(9)) as u16, month: number(cmos(8)), day: number(cmos(7)),
                   hour, minute: number(cmos(2)), second: number(cmos(0)) }
    }
    let mut last = read();
    for _ in 0..5 {
        let next = read();
        if next == last { break }
        last = next;
    }
    last
}

static RESET: AtomicU64 = AtomicU64::new(0);
pub(crate) fn set_reset(function: u64) {
    RESET.store(function, Relaxed);
}
#[derive(Clone, Copy)]
pub enum Power { Off, Restart }
impl Power {
    /// Ask the firmware to do it.
    pub fn go(self) -> ! {
        crate::boot::wake_firmware();
        type Reset = unsafe extern "efiapi" fn(u32, usize, usize, *const u8) -> !;
        // SAFETY: the firmware's own function, which `wake_firmware` made usable. It may use SSE.
        unsafe {
            asm!("mov {t}, cr0", "and {t}, -13", "mov cr0, {t}",
                 "mov {t}, cr4", "or {t}, 0x600", "mov cr4, {t}", t = out(reg) _);
            let reset: Reset = core::mem::transmute(RESET.load(Relaxed));
            reset(match self { Power::Off => 2, Power::Restart => 0 }, 0, 0, core::ptr::null())
        }
    }
}
