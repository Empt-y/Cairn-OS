//! Screen, serial port, keyboard, clock and power.
use core::arch::asm;
use core::sync::atomic::{fence, AtomicBool, AtomicU64, Ordering::{Relaxed, SeqCst}};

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

struct Output { base: *mut u32, width: usize, height: usize, stride: usize, bgr: bool }
impl Output {
    fn draw(&mut self, x: usize, y: usize, colors: impl Iterator<Item = u32>) {
        if y >= self.height {
            return;
        }
        for (x, rgb) in (x..self.width).zip(colors) {
            let dot = if self.bgr { rgb } else { rgb.swap_bytes() >> 8 };
            // SAFETY: x < width and y < height, checked above, and `new` checked the rest.
            unsafe { self.base.add(y * self.stride + x).write_volatile(dot) }
        }
    }
}
/// The screen, as rows of dots with colours as 0xRRGGBB. If there are several, they all show
/// the same, and it is as large as fits on each.
pub struct Framebuffer { outputs: [Option<Output>; 4], pub width: usize, pub height: usize }
impl Framebuffer {
    /// None if there are no screens.
    /// # Safety
    /// Each must be a mapped framebuffer that nobody reads: base, width, height, stride in
    /// dots, and whether blue comes first.
    pub(crate) unsafe fn new(screens: impl Iterator<Item = (u64, usize, usize, usize, bool)>) -> Option<Self> {
        let mut outputs = [const { None }; 4];
        for (to, (base, width, height, stride, bgr)) in outputs.iter_mut().zip(screens.filter(|s| s.0 % 4 == 0 && s.1 <= s.3)) {
            *to = Some(Output { base: base as *mut u32, width, height, stride, bgr });
        }
        let all = || outputs.iter().flatten();
        let (width, height) = (all().map(|o| o.width).min()?, all().map(|o| o.height).min()?);
        Some(Framebuffer { outputs, width, height })
    }
    /// Draw a run of dots. Whatever falls off the screen is left out.
    pub fn draw(&mut self, x: usize, y: usize, colors: &[u32]) {
        self.outputs.iter_mut().flatten().for_each(|o| o.draw(x, y, colors.iter().copied()));
    }
    /// One colour everywhere, to the edges of each screen.
    pub fn fill(&mut self, color: u32) {
        for o in self.outputs.iter_mut().flatten() {
            (0..o.height).for_each(|y| o.draw(0, y, core::iter::repeat(color)));
        }
    }
    /// What was drawn may wait in the processor. Let it out.
    pub fn flush(&mut self) {
        fence(SeqCst);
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
    // Whatever it sent before. A broken one may never run out.
    let empty = || (0..1000).take_while(|_| inb(0x64) & 1 != 0).for_each(|_| _ = inb(0x60));
    if inb(0x64) != 0xFF {
        empty();
        for (port, value) in [(0x64, 0xA7), (0x64, 0x60), (0x60, 0x64), (0x64, 0xAE), (0x60, 0xF4)] {
            ready();
            outb(port, value);
        }
        // The last one tells the keyboard to send keys, since the firmware may have stopped it.
        // It answers soon, or not at all.
        let start = crate::cycles();
        while inb(0x64) & 1 == 0 && crate::cycles().saturating_sub(start) < 50 * crate::cycles_per_ms() {
            core::hint::spin_loop();
        }
        empty();
    }
}
/// Is there a keyboard, or what looks like one? Where there is no chip, all bits read as one.
pub fn has_keyboard() -> bool {
    inb(0x64) != 0xFF
}
/// A port that is there remembers what is put in its spare register.
pub fn has_serial() -> bool {
    [0x55, 0xAA].into_iter().all(|n| {
        outb(COM1 + 7, n);
        inb(COM1 + 7) == n
    })
}
pub fn serial_send(byte: u8) {
    // A port that once didn't get ready isn't waited for again until it is.
    static STUCK: AtomicBool = AtomicBool::new(false);
    let tries = if STUCK.load(Relaxed) { 1 } else { 100_000 };
    let ready = (0..tries).any(|_| inb(COM1 + 5) & 0x20 != 0);
    STUCK.store(!ready, Relaxed);
    if ready {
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
        // It shouldn't come back, but firmware has bugs.
        type Reset = unsafe extern "efiapi" fn(u32, usize, usize, *const u8) -> usize;
        let function = RESET.load(Relaxed);
        if function == 0 {
            crate::cpu::halt();
        }
        // SAFETY: the firmware's own function, which `wake_firmware` made usable. It may use SSE.
        unsafe {
            asm!("mov {t}, cr0", "and {t}, -13", "mov cr0, {t}",
                 "mov {t}, cr4", "or {t}, 0x600", "mov cr4, {t}", t = out(reg) _);
            let reset: Reset = core::mem::transmute(function);
            reset(match self { Power::Off => 2, Power::Restart => 0 }, 0, 0, core::ptr::null());
        }
        crate::cpu::halt()
    }
}
