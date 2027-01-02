//! What apps are built on. It turns the kernel's requests into ordinary Rust,
//! so that apps themselves need no `unsafe`.
#![no_std]
#![deny(unsafe_op_in_unsafe_fn)]

pub extern crate alloc;
pub use abi::{key, row, text, Ending, Error, Gift, Kind, MAX_MESSAGE};

pub mod files;
pub mod pages;

use abi::{call, device, EDITION, NAME, SLOTS};
use alloc::{string::String, vec, vec::Vec};
use core::alloc::{GlobalAlloc, Layout};
use core::cell::UnsafeCell;
use core::sync::atomic::{fence, Ordering::SeqCst};

type Parts = [u64; 4];
fn request(number: u64, a: [u64; 6]) -> Result<Parts, Error> {
    let (mut first, mut more) = ((EDITION << 16 | number) as i64, [a[0], a[1], a[2]]);
    // SAFETY: the kernel only writes to memory that the callers below lend it,
    // and to these four registers.
    unsafe {
        core::arch::asm!("int 0x80", inout("rax") first, inout("rdi") more[0], inout("rsi") more[1], inout("rdx") more[2],
                         in("r10") a[3], in("r8") a[4], in("r9") a[5], options(nostack))
    };
    if first < 0 { Err(Error::from_code(first)) } else { Ok([first as u64, more[0], more[1], more[2]]) }
}
/// For requests with fewer arguments, and one thing to answer.
fn ask_kernel<const N: usize>(number: u64, arguments: [u64; N]) -> Result<u64, Error> {
    let mut a = [0; 6];
    a[..N].copy_from_slice(&arguments);
    request(number, a).map(|parts| parts[0])
}
/// For requests that answer with text: ask, and ask again if it didn't fit.
fn request_text(number: u64, before: [u64; 2], uses: usize) -> Result<String, Error> {
    let mut buffer = vec![0u8; 256];
    loop {
        let (at, room) = (buffer.as_mut_ptr() as u64, buffer.len() as u64);
        let n = match uses {
            0 => ask_kernel(number, [at, room])?,
            _ => ask_kernel(number, [before[0], before[1], at, room])?,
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
    let _ = ask_kernel(call::EXIT, [code as u64]);
    unreachable!()
}
pub fn sleep(milliseconds: u64) {
    let _ = ask_kernel(call::SLEEP, [milliseconds]);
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
    pub usb: Option<Usb>,
    /// A line to each service that it uses, by name. `line` takes one.
    pub lines: Vec<(String, Line)>,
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
        let find = |kind: Kind| (0..SLOTS as u64).find(|&s| ask_kernel(call::DESCRIBE, [s]) == Ok(kind as u64));
        let keyboard = find(Kind::Keyboard);
        App {
            screen: find(Kind::Screen).or(keyboard).map(Screen),
            keyboard: keyboard.map(Keyboard),
            clock: find(Kind::Clock).map(Clock),
            launcher: find(Kind::Launcher).map(Launcher),
            monitor: find(Kind::Monitor).map(Monitor),
            power: find(Kind::Power).map(Power),
            disk: find(Kind::Disk).map(Disk),
            usb: find(Kind::Usb).map(|slot| Usb(Disk(slot))),
            lines: (0..SLOTS as u64).filter_map(|slot| {
                let mut name = [0u8; NAME];
                let kind = ask_kernel(call::DESCRIBE, [slot, name.as_mut_ptr() as u64]).ok()?;
                let name = name.split(|b| *b == 0).next()?;
                (kind == Kind::Line as u64).then(|| (String::from_utf8_lossy(name).into(), Line(slot)))
            }).collect(),
            argument: request_text(call::ARGUMENT, [0; 2], 0).unwrap_or_default(),
        }
    }
    /// Take the line to a service.
    pub fn line(&mut self, service: &str) -> Option<Line> {
        let i = self.lines.iter().position(|(name, _)| name == service)?;
        Some(self.lines.swap_remove(i).1)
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
        ask_kernel(call::DEVICE, [self.0, device::OPEN]).map(|_| ())
    }
    /// One of the numbers that describe it.
    pub fn config(&self, offset: u8) -> Result<u32, Error> {
        ask_kernel(call::DEVICE, [self.0, device::CONFIG, offset as u64]).map(|v| v as u32)
    }
    pub fn registers(&self, group: u8) -> Result<Registers, Error> {
        let [base, length, ..] = request(call::DEVICE, [self.0, device::REGISTERS, group as u64, 0, 0, 0])?;
        Ok(Registers { base, length: length as usize })
    }
    /// Zeroed memory that the device can use too.
    pub fn share(&self, pages: usize) -> Result<Shared, Error> {
        let base = ask_kernel(call::GROW, [pages as u64])?;
        let mut first = None;
        for i in 0..pages as u64 {
            let at = ask_kernel(call::DEVICE, [self.0, device::SHARE, base + i * 4096])?;
            if at != *first.get_or_insert(at) + i * 4096 {
                return Err(Error::BadRequest);
            }
        }
        Ok(Shared { base, length: pages * 4096, device: first.ok_or(Error::BadRequest)? })
    }
}
/// A USB controller, for its driver to control. It is a device like a drive, and lets its driver type.
#[derive(Clone, Copy)]
pub struct Usb(Disk);
impl Usb {
    /// Take hold of it. Until `start`, it is still at work for the firmware, and only its registers can be used.
    pub fn open(&self) -> Result<(), Error> {
        self.0.open()
    }
    /// The firmware has let go and the controller stands still. From now on it can use what is shared with it.
    pub fn start(&self) -> Result<(), Error> {
        ask_kernel(call::DEVICE, [self.0.0, device::START]).map(|_| ())
    }
    pub fn registers(&self, group: u8) -> Result<Registers, Error> {
        self.0.registers(group)
    }
    /// Zeroed memory that the controller can use too.
    pub fn share(&self, pages: usize) -> Result<Shared, Error> {
        self.0.share(pages)
    }
    /// These keys were pressed.
    pub fn press(&self, keys: &[u8]) -> Result<(), Error> {
        keys.chunks(abi::KEYS).try_for_each(|k| ask_kernel(call::TYPE, [self.0.0, k.as_ptr() as u64, k.len() as u64]).map(|_| ()))
    }
    /// All that was plugged in at the start has been looked at, and so many of it are keyboards.
    pub fn looked(&self, keyboards: usize) -> Result<(), Error> {
        ask_kernel(call::LOOKED, [self.0.0, keyboards as u64]).map(|_| ())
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
    /// How many bytes there are.
    pub fn length(&self) -> usize {
        self.length
    }
    fn at(&self, offset: usize, size: usize) -> u64 {
        assert!(offset % size == 0 && offset.checked_add(size).is_some_and(|end| end <= self.length), "no such register");
        self.base + offset as u64
    }
    registers!(read8 write8 u8 read16 write16 u16 read32 write32 u32);
}
/// Memory that a device can use too, while it is our turn with it: we can write, and not read.
///
/// The device may change it at any moment, whatever it was told. So what it put there can't be
/// used in place, or looked at twice. It takes three steps, and each uses up the one before:
/// `hand_over` gives the device its turn, `Waiting` can only tell whether it has answered, and
/// `Answered` gives copies, once. `tests/run.py shared` checks that nothing else compiles.
pub struct Shared { base: u64, length: usize, device: u64 }
/// Shared memory while it is the device's turn. If no answer comes, it stays like this for good,
/// so nothing new is written where the device may still be at work.
pub struct Waiting(Shared);
/// Shared memory with an answer in it that nobody has looked at.
#[must_use]
pub struct Answered(Shared);
impl Shared {
    /// The device's address for a place in it.
    pub fn address(&self, offset: usize) -> u64 {
        assert!(offset < self.length);
        self.device + offset as u64
    }
    pub fn write(&mut self, offset: usize, data: &[u8]) {
        assert!(offset.checked_add(data.len()).is_some_and(|end| end <= self.length));
        fence(SeqCst);
        for (i, b) in data.iter().enumerate() {
            // SAFETY: inside our own pages, checked above.
            unsafe { ((self.base + (offset + i) as u64) as *mut u8).write_volatile(*b) };
        }
        fence(SeqCst);
    }
    /// All is written, and the device is about to be told, or can see it already.
    pub fn hand_over(self) -> Waiting {
        Waiting(self)
    }
    fn copy(&self, offset: usize, out: &mut [u8]) {
        assert!(offset.checked_add(out.len()).is_some_and(|end| end <= self.length));
        for (i, b) in out.iter_mut().enumerate() {
            // SAFETY: inside our own pages, checked above.
            *b = unsafe { ((self.base + (offset + i) as u64) as *const u8).read_volatile() };
        }
        fence(SeqCst);
    }
}
impl Waiting {
    /// The same where the device only sets or clears one bit to say so, and the rest of that byte isn't known.
    pub fn check_bit(self, offset: usize, bit: u32, on: bool) -> Result<Answered, Waiting> {
        let mut now = [0];
        self.0.copy(offset, &mut now);
        if (now[0] >> bit & 1 == 1) == on { Ok(Answered(self.0)) } else { Err(self) }
    }
    /// The device has answered once these bytes are at this place.
    pub fn check<const N: usize>(self, offset: usize, expected: [u8; N]) -> Result<Answered, Waiting> {
        const { assert!(N > 0, "nothing would be checked") };
        let mut now = [0; N];
        self.0.copy(offset, &mut now);
        if now == expected { Ok(Answered(self.0)) } else { Err(self) }
    }
}
impl Answered {
    /// Copy all that is needed of the answer, and have the memory back. The places must be in
    /// order and apart, so that no byte is read twice.
    pub fn take<const N: usize>(self, places: [(usize, &mut [u8]); N]) -> Shared {
        let mut free = 0;
        for (offset, out) in places {
            assert!(offset >= free, "a place is read twice, or out of order");
            self.0.copy(offset, out);
            free = offset + out.len();
        }
        self.0
    }
}

/// Leads to another container, which answers what is asked through it. Dropping it gives it
/// up. Whoever has a line can pass it on, and the other end can cut it.
pub struct Line(u64);
/// Something that can be asked: a line, or an app that we started.
pub trait Ask {
    #[doc(hidden)]
    fn number(&self) -> u64;
    /// Prepare a question. `send` asks it.
    fn question<'a>(&self, message: &'a [u8]) -> Question<'a> {
        Question { slot: self.number(), message, room: 4096 + 64, lend: 0, limit: 0 }
    }
    /// Ask, and wait for the answer, for as long as the other one lives.
    fn ask(&self, message: &[u8]) -> Result<Vec<u8>, Error> {
        self.question(message).send().map(|a| a.message)
    }
}
impl Ask for Line {
    fn number(&self) -> u64 {
        self.0
    }
}
impl Ask for Running {
    fn number(&self) -> u64 {
        self.0
    }
}
pub struct Question<'a> { slot: u64, message: &'a [u8], room: usize, lend: u64, limit: u64 }
pub struct Answer {
    pub message: Vec<u8>,
    /// A line that came along.
    pub line: Option<Line>,
}
impl<'a> Question<'a> {
    /// The longest answer that we take, if it can be over 4 KB. At most `abi::MAX_MESSAGE`.
    pub fn room(self, room: usize) -> Self {
        Question { room, ..self }
    }
    /// Send a copy of a line with it.
    pub fn lend(self, line: &Line) -> Self {
        Question { lend: line.0 + 1, ..self }
    }
    /// Give up after this many milliseconds.
    pub fn limit(self, milliseconds: u64) -> Self {
        Question { limit: milliseconds, ..self }
    }
    pub fn send(self) -> Result<Answer, Error> {
        let mut message = vec![0u8; self.room.max(self.message.len())];
        message[..self.message.len()].copy_from_slice(self.message);
        let (at, length) = (message.as_mut_ptr() as u64, self.message.len() as u64);
        let [length, line, ..] = request(call::ASK, [self.slot, at, length, self.room as u64, self.lend, self.limit])?;
        message.truncate(length as usize);
        Ok(Answer { message, line: line.checked_sub(1).map(Line) })
    }
}
impl Line {
    /// A line that leads to us, with a number that comes with each question asked through it.
    /// It can't be 0, which is for whoever started us.
    pub fn new(number: u64) -> Result<Line, Error> {
        ask_kernel(call::LINE, [number]).map(Line)
    }
    /// Cut the line to us that has this number, whoever holds it by now.
    pub fn cut(number: u64) -> Result<(), Error> {
        ask_kernel(call::CUT, [number]).map(|_| ())
    }
    /// For a new app, which will know it by the name of the service.
    pub fn named(&self, name: &str) -> Gift {
        let mut gift = Gift { slot: self.0, name: [0; NAME] };
        gift.name.iter_mut().zip(name.bytes()).for_each(|(to, from)| *to = from);
        gift
    }
}
impl Drop for Line {
    fn drop(&mut self) {
        let _ = ask_kernel(call::CLOSE, [self.0]);
    }
}

/// Someone who waits for our answer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Asker(pub u64);
impl Asker {
    pub fn answer(self, message: &[u8]) -> Result<(), Error> {
        ask_kernel(call::ANSWER, [self.0, message.as_ptr() as u64, message.len() as u64]).map(|_| ())
    }
    /// Answer with a line. We keep our copy until it is dropped.
    pub fn answer_with(self, message: &[u8], line: &Line) -> Result<(), Error> {
        ask_kernel(call::ANSWER, [self.0, message.as_ptr() as u64, message.len() as u64, line.0 + 1]).map(|_| ())
    }
}
/// What `receive` waits for.
pub enum Event {
    /// A question, which came through the line with this number and is `length` bytes long.
    Question { number: u64, from: Asker, length: usize, line: Option<Line> },
    /// Nobody holds the line with this number any more.
    Dropped(u64),
}
/// Wait for a question, for some milliseconds or (0) for as long as it takes.
pub fn receive(buffer: &mut [u8], limit: u64) -> Result<Event, Error> {
    let [length, number, asker, line] = request(call::RECEIVE, [buffer.as_mut_ptr() as u64, buffer.len() as u64, limit, 0, 0, 0])?;
    Ok(match asker {
        0 => Event::Dropped(number),
        _ => Event::Question { number, from: Asker(asker), length: length as usize, line: line.checked_sub(1).map(Line) },
    })
}

/// What whoever started a service asks to take back what it gave: a line's number, or for files
/// an account. That works for whoever has it by then.
pub fn end(number: u64) -> Vec<u8> {
    [&b"end"[..], &number.to_le_bytes()].concat()
}
fn to_end(question: &[u8]) -> Option<u64> {
    question.strip_prefix(b"end")?.try_into().ok().map(u64::from_le_bytes)
}

/// Run a service. Whoever started us gets a new line for each client that they ask for, with
/// its number, and `reply` turns each question into its answer. It ends when whoever started
/// us does.
pub fn serve(mut reply: impl FnMut(&[u8]) -> Vec<u8>) {
    serve_while(|question| (reply(question), true));
}
/// The same, but `reply` also says whether there is any use in going on.
pub fn serve_while(mut reply: impl FnMut(&[u8]) -> (Vec<u8>, bool)) {
    serve_with_rights(|_, question| reply(question));
}
/// With this question, whoever started a service gets a line that may also change things.
/// With any other, it is one that can only read.
pub const LINE_TO_WRITE: &[u8] = b"line to write";
/// The same, but `reply` is also told whether the question came through a line that may change
/// things. That never changes for a line, also when it is passed on.
pub fn serve_with_rights(mut reply: impl FnMut(bool, &[u8]) -> (Vec<u8>, bool)) {
    let mut buffer = vec![0u8; MAX_MESSAGE];
    let mut clients = 0u64;
    loop {
        match receive(&mut buffer, 0) {
            Ok(Event::Question { number: 0, from, length, .. }) => {
                if let Some(number) = to_end(&buffer[..length]) {
                    let _ = Line::cut(number);
                    let _ = from.answer(b"");
                    continue;
                }
                clients += 1;
                // The lowest bit says what the line may do. The kernel shows us the number with
                // each question, so nobody can claim another one.
                let number = clients << 1 | (&buffer[..length] == LINE_TO_WRITE) as u64;
                let _ = match Line::new(number) {
                    Ok(line) => from.answer_with(&u64::to_le_bytes(number), &line),
                    Err(_) => from.answer(b""),
                };
            }
            // If the answer is no use to them, that is their own loss. A line that came
            // along is dropped, unused.
            Ok(Event::Question { number, from, length, .. }) => {
                let (answer, go_on) = reply(number & 1 == 1, &buffer[..length]);
                let _ = from.answer(&answer);
                if !go_on {
                    return;
                }
            }
            Ok(Event::Dropped(_)) => {}
            Err(_) => return,
        }
    }
}

impl Screen {
    /// Usable columns, rows and display revision, or NotFound without a screen.
    pub fn size(&self) -> Result<(usize, usize, u64), Error> {
        self.row(0, &[], None)
    }

    /// Replace a row, padding it with spaces. Cursor is (column, row) or
    /// hidden. An empty slice only queries the size. Send one row::BLANK to
    /// erase a row. The first subsequent stream write clears the display.
    /// The returned revision includes this write. Check for skipped revisions
    /// to detect other output between rows.
    pub fn row(&self, y: usize, cells: &[row::Cell], cursor: Option<(usize, usize)>) -> Result<(usize, usize, u64), Error> {
        if cells.len() > row::MAX_COLUMNS {
            return Err(Error::BadRequest);
        }
        let (x, line) = match cursor {
            _ if cells.is_empty() => (u64::MAX, u64::MAX),
            None => (u64::MAX, u64::MAX),
            Some((x, line)) if x < row::MAX_COLUMNS => (x as u64, line as u64),
            Some(_) => return Err(Error::BadRequest),
        };
        let result = request(call::ROW, [self.0, y as u64, cells.as_ptr() as u64, cells.len() as u64, x, line])?;
        Ok((result[0] as usize, result[1] as usize, result[2]))
    }
}

impl core::fmt::Write for Screen {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        // The kernel shows a piece at a time and says how long it was, so that others get turns.
        // A piece ends with a whole letter, since another app may write before the next one.
        let mut rest = s.as_bytes();
        while !rest.is_empty() {
            let at = s.len() - rest.len();
            let length = s.floor_char_boundary(at + 512) - at;
            let shown = ask_kernel(call::WRITE, [self.0, rest.as_ptr() as u64, length as u64]).map_err(|_| core::fmt::Error)?;
            rest = rest.get(shown as usize..).filter(|r| r.len() < rest.len()).ok_or(core::fmt::Error)?;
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
        ask_kernel(call::READ, [self.0, &raw mut byte as u64, 1])?;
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
                k @ 32..=126 if line.len() < 1000 => {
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
        ask_kernel(call::TIME, [self.0, b.as_mut_ptr() as u64])?;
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
    /// What it takes of your files, which you name when you start it.
    pub takes: Option<filing::Takes>,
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
            let takes = lines.next().and_then(|t| filing::Takes::from_name(&t));
            Some(Available { name, wants, about, offers, takes, uses: uses.split(',').filter(|u| !u.is_empty()).map(String::from).collect() })
        }).collect()
    }
    /// Start an app and give it some of what we hold.
    pub fn start(&self, line: &str, gifts: &[Gift]) -> Result<Running, Error> {
        let (at, count) = (gifts.as_ptr() as u64, gifts.len() as u64);
        ask_kernel(call::LAUNCH, [self.0, line.as_ptr() as u64, line.len() as u64, at, count]).map(Running)
    }
}
/// Something that can be given to an app being started. We keep it too. For lines, see `Line::named`.
pub trait Give { fn gift(&self) -> Gift; }
macro_rules! give { ($($t:ty)*) => { $(impl Give for $t { fn gift(&self) -> Gift { Gift { slot: self.0, name: [0; NAME] } } })* } }
give!(Screen Keyboard Clock Launcher Monitor Power Disk);

impl Running {
    /// Wait for it to end. Err(Interrupted) means Ctrl+C was pressed, and it still runs.
    pub fn wait(&self) -> Result<Ending, Error> {
        ask_kernel(call::WAIT, [self.0]).map(Ending::decode)
    }
    /// How it ended, if it has. This doesn't wait.
    pub fn ended(&self) -> Option<Ending> {
        ask_kernel(call::WAIT, [self.0, 1]).ok().map(Ending::decode)
    }
    pub fn stop(&self) -> Result<(), Error> {
        ask_kernel(call::STOP, [self.0]).map(|_| ())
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
        [0, 1, 2].map(|n| ask_kernel(call::MEMORY, [self.0, n]).unwrap_or(0))
    }
    /// How many devices can't reach memory that isn't theirs: 0 = none, 1 = some, 2 = all.
    pub fn devices_held(&self) -> u64 {
        ask_kernel(call::MEMORY, [self.0, 3]).unwrap_or(0)
    }
}
impl Power {
    pub fn off(&self) {
        let _ = ask_kernel(call::POWER, [self.0]);
    }
    pub fn restart(&self) {
        let _ = ask_kernel(call::POWER, [self.0, 1]);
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
        match ask_kernel(call::GROW, [pages]) {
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
        matches!(ask_kernel(call::DESCRIBE, [s]), Ok(k) if k == Kind::Screen as u64 || k == Kind::Keyboard as u64)
    }) {
        // Without allocating, since running out of memory is one way to get here.
        let _ = core::fmt::Write::write_fmt(&mut Screen(slot), format_args!("{}\n", info.message()));
    }
    exit(101)
}
