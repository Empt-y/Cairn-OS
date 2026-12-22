//! What apps are built on. It turns the kernel's requests into ordinary Rust,
//! so that apps themselves need no `unsafe`.
#![no_std]
#![deny(unsafe_op_in_unsafe_fn)]

pub extern crate alloc;
pub use abi::{key, text, Ending, Error, Kind};

use abi::{call, device, Received, MAX_MESSAGE, NOW, SLOTS};
use alloc::{string::String, vec, vec::Vec};
use core::alloc::{GlobalAlloc, Layout};
use core::cell::UnsafeCell;
use core::sync::atomic::{fence, Ordering::SeqCst};

fn request(number: u64, a: u64, b: u64, c: u64, d: u64) -> Result<u64, Error> {
    let answer: i64;
    // SAFETY: the kernel only writes to memory that the callers below lend it,
    // and keeps every register but RAX.
    unsafe {
        core::arch::asm!("int 0x80", inout("rax") number as i64 => answer,
                         in("rdi") a, in("rsi") b, in("rdx") c, in("r10") d, options(nostack))
    };
    if answer < 0 { Err(Error::from_code(answer)) } else { Ok(answer as u64) }
}
/// For requests that answer with text: ask, and ask again if it didn't fit.
fn request_text(number: u64, before: [u64; 2], uses: usize) -> Result<String, Error> {
    let mut buffer = vec![0u8; 256];
    loop {
        let (at, room) = (buffer.as_mut_ptr() as u64, buffer.len() as u64);
        let n = match uses {
            0 => request(number, at, room, 0, 0)?,
            _ => request(number, before[0], before[1], at, room)?,
        } as usize;
        if n <= buffer.len() {
            buffer.truncate(n);
            return String::from_utf8(buffer).map_err(|_| Error::BadRequest);
        }
        buffer.resize(n, 0);
    }
}

/// Starts `fn main(app: App)`.
#[macro_export]
macro_rules! app {
    ($main:path) => {
        const _: () = {
            #[no_mangle]
            extern "C" fn app_main() {
                $main($crate::App::new())
            }
        };
    };
}
unsafe extern "C" {
    safe fn app_main();
}
#[no_mangle]
#[unsafe(naked)]
unsafe extern "C" fn _start() -> ! {
    core::arch::naked_asm!("xor ebp, ebp", "call {run}", "ud2", run = sym run)
}
extern "C" fn run() -> ! {
    app_main();
    exit(0)
}
pub fn exit(code: u32) -> ! {
    let _ = request(call::EXIT, code as u64, 0, 0, 0);
    unreachable!()
}
pub fn sleep(milliseconds: u64) {
    let _ = request(call::SLEEP, milliseconds, 0, 0, 0);
}

/// What this app was given when it started. Anything it wasn't is None.
pub struct App {
    pub screen: Option<Screen>,
    pub keyboard: Option<Keyboard>,
    pub clock: Option<Clock>,
    pub launcher: Option<Launcher>,
    pub monitor: Option<Monitor>,
    pub power: Option<Power>,
    pub disk: Option<Disk>,
    /// Channels, in the order they were given: a service's line to whoever started
    /// it, or a line to each service that this app uses.
    pub channels: Vec<Channel>,
    pub argument: String,
}
#[derive(Clone, Copy)]
pub struct Screen(u64);
#[derive(Clone, Copy)]
pub struct Keyboard(u64);
#[derive(Clone, Copy)]
pub struct Clock(u64);
#[derive(Clone, Copy)]
pub struct Launcher(u64);
#[derive(Clone, Copy)]
pub struct Monitor(u64);
#[derive(Clone, Copy)]
pub struct Power(u64);
/// An app that this one started.
pub struct Running(u64);

impl App {
    #[doc(hidden)]
    pub fn new() -> App {
        let find = |kind: Kind| (0..SLOTS as u64).find(|&s| request(call::DESCRIBE, s, 0, 0, 0) == Ok(kind as u64));
        let keyboard = find(Kind::Keyboard);
        App {
            screen: find(Kind::Screen).or(keyboard).map(Screen),
            keyboard: keyboard.map(Keyboard),
            clock: find(Kind::Clock).map(Clock),
            launcher: find(Kind::Launcher).map(Launcher),
            monitor: find(Kind::Monitor).map(Monitor),
            power: find(Kind::Power).map(Power),
            disk: find(Kind::Disk).map(Disk),
            channels: (0..SLOTS as u64)
                .filter(|&s| request(call::DESCRIBE, s, 0, 0, 0) == Ok(Kind::Channel as u64)).map(Channel).collect(),
            argument: request_text(call::ARGUMENT, [0; 2], 0).unwrap_or_default(),
        }
    }
    /// The kinds of thing it holds.
    pub fn holds(&self) -> Vec<&'static str> {
        let have = [self.screen.is_some(), self.keyboard.is_some(), self.clock.is_some(),
                    self.launcher.is_some(), self.monitor.is_some(), self.power.is_some(), self.disk.is_some()];
        Kind::ALL.iter().zip(have).filter(|(_, h)| *h).map(|(k, _)| k.1).collect()
    }
}

/// A disk drive, for its driver to control. It can only reach memory in `Shared`.
#[derive(Clone, Copy)]
pub struct Disk(u64);
impl Disk {
    /// Take hold of it. This comes before everything else.
    pub fn open(&self) -> Result<(), Error> {
        request(call::DEVICE, self.0, device::OPEN, 0, 0).map(|_| ())
    }
    /// One of the numbers that describe it.
    pub fn config(&self, offset: u8) -> Result<u32, Error> {
        request(call::DEVICE, self.0, device::CONFIG, offset as u64, 0).map(|v| v as u32)
    }
    pub fn registers(&self, group: u8) -> Result<Registers, Error> {
        let answer = request(call::DEVICE, self.0, device::REGISTERS, group as u64, 0)?;
        Ok(Registers { base: abi::USER_START + (answer & 0xFFFF_FFFF_FFFF), length: (answer >> 48) as usize * 4096 })
    }
    /// Zeroed memory that the device can use too.
    pub fn share(&self, pages: usize) -> Result<Shared, Error> {
        let base = request(call::GROW, pages as u64, 0, 0, 0)?;
        let mut first = None;
        for i in 0..pages as u64 {
            let at = request(call::DEVICE, self.0, device::SHARE, base + i * 4096, 0)?;
            if at != *first.get_or_insert(at) + i * 4096 {
                return Err(Error::BadRequest);
            }
        }
        Ok(Shared { base, length: pages * 4096, device: first.ok_or(Error::BadRequest)? })
    }
}
/// A group of a device's registers. Every use is checked against its size.
pub struct Registers { base: u64, length: usize }
macro_rules! registers {
    ($($read:ident $write:ident $t:ty)*) => { $(
        pub fn $read(&self, offset: usize) -> $t {
            // SAFETY: the kernel mapped `length` bytes here, and `at` checks the place.
            unsafe { (self.at(offset, size_of::<$t>()) as *const $t).read_volatile() }
        }
        pub fn $write(&self, offset: usize, value: $t) {
            // SAFETY: as above.
            unsafe { (self.at(offset, size_of::<$t>()) as *mut $t).write_volatile(value) }
        }
    )* };
}
impl Registers {
    fn at(&self, offset: usize, size: usize) -> u64 {
        assert!(offset % size == 0 && offset.checked_add(size).is_some_and(|end| end <= self.length), "no such register");
        self.base + offset as u64
    }
    registers!(read8 write8 u8 read16 write16 u16 read32 write32 u32);
}
/// Memory that a device may change at any moment, so it is only ever copied.
pub struct Shared { base: u64, length: usize, device: u64 }
impl Shared {
    /// The device's address for a place in it.
    pub fn address(&self, offset: usize) -> u64 {
        assert!(offset < self.length);
        self.device + offset as u64
    }
    pub fn read(&self, offset: usize, out: &mut [u8]) {
        assert!(offset.checked_add(out.len()).is_some_and(|end| end <= self.length));
        for (i, b) in out.iter_mut().enumerate() {
            // SAFETY: inside our own pages, checked above.
            *b = unsafe { ((self.base + (offset + i) as u64) as *const u8).read_volatile() };
        }
        fence(SeqCst);
    }
    pub fn write(&self, offset: usize, data: &[u8]) {
        assert!(offset.checked_add(data.len()).is_some_and(|end| end <= self.length));
        fence(SeqCst);
        for (i, b) in data.iter().enumerate() {
            // SAFETY: as above.
            unsafe { ((self.base + (offset + i) as u64) as *mut u8).write_volatile(*b) };
        }
        fence(SeqCst);
    }
}

/// One end of a channel. Dropping it closes this end.
pub struct Channel(u64);
impl Channel {
    /// A new channel's two ends.
    pub fn pair() -> Result<(Channel, Channel), Error> {
        request(call::CHANNEL, 0, 0, 0, 0).map(|s| (Channel(s & 0xFF), Channel(s >> 8)))
    }
    /// Send, and wait until it has been taken.
    pub fn send(&self, message: &[u8]) -> Result<(), Error> {
        request(call::SEND, self.0, message.as_ptr() as u64, message.len() as u64, 0).map(|_| ())
    }
    /// Send a message with a channel. We keep our copy of it until it is dropped.
    pub fn send_with(&self, message: &[u8], channel: &Channel) -> Result<(), Error> {
        request(call::SEND, self.0, message.as_ptr() as u64, message.len() as u64, channel.0 + 1).map(|_| ())
    }
    /// Answer someone who is waiting. If they aren't, don't wait for them.
    pub fn answer(&self, message: &[u8]) -> Result<(), Error> {
        request(call::SEND, self.0, message.as_ptr() as u64, message.len() as u64, NOW).map(|_| ())
    }
    /// Ask something and wait for the answer.
    pub fn call(&self, message: &[u8]) -> Result<Vec<u8>, Error> {
        if message.len() > MAX_MESSAGE {
            return Err(Error::BadRequest);
        }
        let mut buffer = vec![0u8; MAX_MESSAGE];
        buffer[..message.len()].copy_from_slice(message);
        let answer = request(call::CALL, self.0, buffer.as_mut_ptr() as u64, message.len() as u64, MAX_MESSAGE as u64)?;
        let r = Received::decode(answer);
        if r.closed {
            return Err(Error::Closed);
        }
        buffer.truncate(r.length);
        Ok(buffer)
    }
}
impl Drop for Channel {
    fn drop(&mut self) {
        let _ = request(call::CLOSE, self.0, 0, 0, 0);
    }
}

/// Run a service. New clients arrive as channels on `control`, which is held by
/// whoever started us. `reply` turns each request into its answer. Ends when
/// `control` closes.
pub fn serve(control: Channel, mut reply: impl FnMut(&[u8]) -> Vec<u8>) {
    let mut clients: Vec<Channel> = Vec::new();
    let mut buffer = vec![0u8; MAX_MESSAGE];
    loop {
        let slots = clients.iter().fold(1 << control.0, |all, c| all | 1 << c.0);
        let Ok(answer) = request(call::RECEIVE, slots, buffer.as_mut_ptr() as u64, MAX_MESSAGE as u64, 0) else { return };
        let r = Received::decode(answer);
        let channel = r.channel.map(|slot| Channel(slot as u64));
        if r.from as u64 == control.0 {
            if r.closed {
                return;
            }
            clients.extend(channel);
        } else if r.closed {
            clients.retain(|c| c.0 != r.from as u64);
        } else if let Some(client) = clients.iter().find(|c| c.0 == r.from as u64) {
            // A client that asked with `call` is waiting. If one isn't, or has gone,
            // that's its own loss. A channel that it sent is dropped, unused.
            let _ = client.answer(&reply(&buffer[..r.length]));
        }
    }
}

impl core::fmt::Write for Screen {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        for part in s.as_bytes().chunks(4096) {
            request(call::WRITE, self.0, part.as_ptr() as u64, part.len() as u64, 0).map_err(|_| core::fmt::Error)?;
        }
        Ok(())
    }
}
/// `say!(screen, "Hello {name}")` prints a line; `ask!` leaves the cursor on it.
#[macro_export]
macro_rules! say {
    ($screen:expr) => { $crate::ask!($screen, "\n") };
    ($screen:expr, $($t:tt)*) => { $crate::show(&$screen, &($crate::alloc::format!($($t)*) + "\n")) };
}
#[macro_export]
macro_rules! ask { ($screen:expr, $($t:tt)*) => { $crate::show(&$screen, &$crate::alloc::format!($($t)*)) } }
pub fn show(screen: &Screen, text: &str) {
    let _ = core::fmt::Write::write_str(&mut { *screen }, text);
}

impl Keyboard {
    /// Wait for a key: a character, or one of `key`.
    pub fn key(&self) -> Result<u8, Error> {
        let mut byte = 0u8;
        request(call::READ, self.0, &raw mut byte as u64, 1, 0)?;
        Ok(byte)
    }
    /// Read a line, with backspace and Up and Down for earlier lines.
    pub fn line(&self, screen: &Screen, earlier: &[String]) -> Result<String, Error> {
        let mut line = String::new();
        let mut at = earlier.len();
        loop {
            let old = line.len();
            match self.key()? {
                key::ENTER => {
                    show(screen, "\n");
                    return Ok(line);
                }
                key::BACKSPACE => {
                    if line.pop().is_some() {
                        show(screen, "\x08");
                    }
                    continue;
                }
                key::UP if at > 0 => at -= 1,
                key::DOWN if at < earlier.len() => at += 1,
                k @ 32..=126 if line.len() < 200 => {
                    line.push(k as char);
                    show(screen, &line[old..]);
                    continue;
                }
                _ => continue,
            }
            line = earlier.get(at).cloned().unwrap_or_default();
            show(screen, &("\x08".repeat(old) + &line));
        }
    }
}
pub struct Time { pub year: u16, pub month: u8, pub day: u8, pub hour: u8, pub minute: u8, pub second: u8 }
impl Clock {
    pub fn now(&self) -> Result<Time, Error> {
        let mut b = [0u8; 7];
        request(call::TIME, self.0, b.as_mut_ptr() as u64, 0, 0)?;
        Ok(Time { year: u16::from_le_bytes([b[0], b[1]]), month: b[2], day: b[3], hour: b[4], minute: b[5], second: b[6] })
    }
}
/// An app that could be started.
pub struct Available {
    pub name: String,
    pub about: String,
    /// The service it runs for other apps, if any.
    pub offers: Option<String>,
    /// The services it would like to use.
    pub uses: Vec<String>,
    wants: u64,
}
impl Available {
    pub fn wants(&self) -> Vec<(Kind, &'static str)> {
        Kind::ALL.into_iter().filter(|(k, _)| self.wants & *k as u64 != 0).collect()
    }
}
impl Launcher {
    pub fn apps(&self) -> Vec<Available> {
        (0..).map_while(|n| request_text(call::APP, [self.0, n], 1).ok()).filter_map(|text| {
            let mut lines = text.lines().map(String::from);
            let (name, wants, about) = (lines.next()?, lines.next()?.parse().ok()?, lines.next()?);
            let offers = lines.next().filter(|o| !o.is_empty());
            let uses = lines.next().unwrap_or_default();
            Some(Available { name, wants, about, offers, uses: uses.split(',').filter(|u| !u.is_empty()).map(String::from).collect() })
        }).collect()
    }
    /// Start an app and lend it some of what we hold, as numbers from `Lend`.
    pub fn start(&self, line: &str, lend: u64) -> Result<Running, Error> {
        request(call::LAUNCH, self.0, line.as_ptr() as u64, line.len() as u64, lend).map(Running)
    }
}
/// Something that can be lent to an app being started.
pub trait Lend { fn slot(&self) -> u64; }
macro_rules! lend { ($($t:ty)*) => { $(impl Lend for $t { fn slot(&self) -> u64 { 1 << self.0 } })* } }
lend!(Screen Keyboard Clock Launcher Monitor Power Channel Disk);

impl Running {
    /// Wait for it to end. Err(Interrupted) means Ctrl+C was pressed, and it still runs.
    pub fn wait(&self) -> Result<Ending, Error> {
        request(call::WAIT, self.0, 0, 0, 0).map(Ending::decode)
    }
    pub fn stop(&self) -> Result<(), Error> {
        request(call::STOP, self.0, 0, 0, 0).map(|_| ())
    }
}
pub struct Status { pub id: u64, pub name: String, pub doing: String, pub kib: u64, pub ms: u64 }
impl Monitor {
    pub fn containers(&self) -> Vec<Status> {
        (0..).map_while(|n| request_text(call::CONTAINER, [self.0, n], 1).ok()).filter_map(|text| {
            let mut l = text.lines();
            Some(Status { id: l.next()?.parse().ok()?, name: l.next()?.into(), doing: l.next()?.into(),
                          kib: l.next()?.parse().ok()?, ms: l.next()?.parse().ok()? })
        }).collect()
    }
    /// KiB free, KiB in all, and bytes free in the kernel's own heap.
    pub fn memory(&self) -> [u64; 3] {
        [0, 1, 2].map(|n| request(call::MEMORY, self.0, n, 0, 0).unwrap_or(0))
    }
}
impl Power {
    pub fn off(&self) {
        let _ = request(call::POWER, self.0, 0, 0, 0);
    }
    pub fn restart(&self) {
        let _ = request(call::POWER, self.0, 1, 0, 0);
    }
}

struct Allocator(UnsafeCell<heap::Heap>);
// SAFETY: an app has one thread.
unsafe impl Sync for Allocator {}
// SAFETY: `Heap` meets the contract, and the pages come from the kernel, unused.
unsafe impl GlobalAlloc for Allocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: one thread, and nothing here calls back in.
        let heap = unsafe { &mut *self.0.get() };
        let at = heap.allocate(layout);
        if !at.is_null() {
            return at;
        }
        let Some(bytes) = layout.size().checked_add(layout.align()) else { return at };
        let pages = (bytes / 4096 + 1).max(8) as u64;
        match request(call::GROW, pages, 0, 0, 0) {
            // SAFETY: new pages that only we know of.
            Ok(start) => unsafe { heap.add(start as usize, pages as usize * 4096) },
            Err(_) => return at,
        }
        heap.allocate(layout)
    }
    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        // SAFETY: as above, and the caller got `at` from `alloc`.
        unsafe { (*self.0.get()).free(at, layout) }
    }
}
#[global_allocator]
static ALLOCATOR: Allocator = Allocator(UnsafeCell::new(heap::Heap::new()));

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    if let Some(slot) = (0..SLOTS as u64).find(|&s| {
        matches!(request(call::DESCRIBE, s, 0, 0, 0), Ok(k) if k == Kind::Screen as u64 || k == Kind::Keyboard as u64)
    }) {
        // Without allocating, since running out of memory is one way to get here.
        let _ = core::fmt::Write::write_fmt(&mut Screen(slot), format_args!("{}\n", info.message()));
    }
    exit(101)
}
