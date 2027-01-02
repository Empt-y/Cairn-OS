//! The contract between apps and the kernel: every request an app can make.
#![no_std]

/// Which edition of this contract an app was built for. Every request says it, so a kernel
/// can serve apps of several editions, and refuses what it doesn't know.
pub const EDITION: u64 = 2;

/// Request numbers. An app puts EDITION << 16 | one of these in RAX, arguments in RDI, RSI,
/// RDX, R10, R8 and R9, and executes `int 0x80`. RAX comes back as the first part of the
/// answer, or as an Error if negative. RDI, RSI and RDX have the other parts, or zero.
pub mod call {
    /// (code) End this container.
    pub const EXIT: u64 = 0;
    /// (console, address, length) Shows the first part and answers with its length.
    pub const WRITE: u64 = 1;
    /// (console, address, length) Waits for at least one key; answers with the count.
    pub const READ: u64 = 2;
    /// (milliseconds) With 0, only lets others have a turn.
    pub const SLEEP: u64 = 3;
    /// (pages) More memory, zeroed; answers with its address.
    pub const GROW: u64 = 4;
    /// (clock, address of 7 bytes): year low, year high, month, day, hour, minute, second
    pub const TIME: u64 = 5;
    /// (launcher, address, length, gifts, count) Start the app named by the first word; the
    /// rest is its argument. `gifts` is the address of a list of Gift: what it gets of ours.
    /// Answers with a slot for the new container, through which it can be asked things.
    pub const LAUNCH: u64 = 6;
    /// (container, 1 not to wait) Waits until it ends, then answers with an Ending and frees
    /// the slot. Without waiting, TimedOut means that it still runs.
    pub const WAIT: u64 = 7;
    /// (container)
    pub const STOP: u64 = 8;
    /// (slot, address of NAME bytes, or 0) Which Kind of thing the slot holds. If it was
    /// given at the start, its name is put at the address.
    pub const DESCRIBE: u64 = 9;
    /// (monitor, index, address, length) A line about the nth running container.
    pub const CONTAINER: u64 = 10;
    /// (launcher, index, address, length) Name, wants and description of the nth app.
    pub const APP: u64 = 11;
    /// (address, length) This container's argument.
    pub const ARGUMENT: u64 = 12;
    /// (power, 0 = off or 1 = restart)
    pub const POWER: u64 = 13;
    /// (monitor, what) 0 and 1: memory in KiB, free and in all. 2: bytes free in the kernel. 3: how many
    /// devices can't reach memory that isn't theirs: 0 = none, 1 = some, 2 = all.
    pub const MEMORY: u64 = 14;
    /// (number) Make a line that leads here. The number comes with every question that is
    /// asked through it, and can't be 0. Answers with its slot.
    pub const LINE: u64 = 15;
    /// (line or container, address, length, room, slot + 1 of a line to lend or 0,
    /// milliseconds or 0) Ask, and wait for the answer, which goes to the same address.
    /// Without a time limit, it waits for as long as the other one lives.
    /// Answers with (length, slot + 1 of a line that came along or 0).
    pub const ASK: u64 = 16;
    /// (address, room, milliseconds or 0) Wait for a question. Answers with (length, the
    /// line's number, who asks, slot + 1 of a line that came along or 0). Number 0 is from
    /// whoever started this container. If nobody asks (0), then nobody holds the line with
    /// this number any more.
    pub const RECEIVE: u64 = 17;
    /// (who asks, address, length, slot + 1 of a line to lend or 0) Answer a question that
    /// was received. If this fails, whoever asked is told, and doesn't wait any longer.
    pub const ANSWER: u64 = 18;
    /// (slot) Give up what the slot holds.
    pub const CLOSE: u64 = 19;
    /// (disk, what, value) For drivers. Taking hold of the device comes first.
    pub const DEVICE: u64 = 20;
    /// (number) Cut a line that leads here, for everyone who has it.
    pub const CUT: u64 = 21;
    /// (console, row, address of cells, count, cursor column, cursor row)
    /// Answers with (columns, rows, display revision). Each successful
    /// nonempty ROW or WRITE advances it once. Count zero only queries.
    /// The shared revision reveals output activity to other screen holders.
    /// A query after a key cannot reserve the display. Another writer may
    /// still draw between that query and the app acting on the key.
    /// Both cursor coordinates set to u64::MAX hide it. See row.
    pub const ROW: u64 = 22;
    /// (USB controller, address, length) For its driver: keys that were pressed, as READ gives them. At most
    /// KEYS at once.
    pub const TYPE: u64 = 23;
    /// (USB controller, how many keyboards) For its driver: it has looked at everything that was plugged in at the start.
    /// The prompt waits for that, though not for long.
    pub const LOOKED: u64 = 24;
}
/// How many keys TYPE takes at once.
pub const KEYS: usize = 64;

/// A little-endian word per cell. Bits 0..23 hold a Unicode scalar, bits
/// 24..31 a palette index. C0, DEL and C1 controls are refused. Coordinates
/// start at zero. A short row is padded with blanks, never wrapped.
pub mod row {
    pub type Cell = u32;
    pub const MAX_COLUMNS: usize = 120;
    pub const PLAIN: u8 = 0;
    pub const DIM: u8 = 1;
    pub const GOOD: u8 = 2;
    pub const BAD: u8 = 3;
    pub const ACCENT: u8 = 4;
    pub const BLANK: Cell = cell(' ', PLAIN);

    pub const fn cell(letter: char, color: u8) -> Cell {
        letter as u32 | ((color as u32) << 24)
    }
    pub const fn code(cell: Cell) -> u32 {
        cell & 0x00ff_ffff
    }
    pub const fn color(cell: Cell) -> u8 {
        (cell >> 24) as u8
    }
}
/// Something that a new app gets from whoever starts it.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Gift {
    pub slot: u64,
    /// For a line: the service that the app knows it as. Zeros fill it up.
    pub name: [u8; NAME],
}
pub const NAME: usize = 16;
/// What DEVICE can do.
pub mod device {
    /// Take hold of the device. Fails if another driver has it.
    pub const OPEN: u64 = 0;
    /// (offset) Read one of the numbers that describe it.
    pub const CONFIG: u64 = 1;
    /// (group) Map a group of its registers. Answers with (address, length).
    pub const REGISTERS: u64 = 2;
    /// (address) Let it use this page of ours; returns the device's address for it.
    pub const SHARE: u64 = 3;
    /// For a USB controller: from now on, it can use the pages that were shared, and nothing that the firmware
    /// gave it. Before that it is still the firmware's, which its driver has to ask to let go. Other devices start with OPEN.
    pub const START: u64 = 4;
}
/// The longest question or answer.
pub const MAX_MESSAGE: usize = 60 << 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i64)]
pub enum Error {
    /// The slot is empty, or holds something that can't do this.
    NotAllowed = -1,
    /// The address isn't this container's memory.
    BadAddress = -2,
    NotFound = -3,
    /// A memory, container or slot limit.
    LimitReached = -4,
    /// Ctrl+C was pressed while waiting.
    Interrupted = -5,
    BadRequest = -6,
    /// The line was cut, or whoever was at the other end has ended.
    Closed = -7,
    /// Another driver has the device.
    Busy = -8,
    /// This computer can't keep a device within bounds.
    Unprotected = -9,
    /// The message is longer than there is room for. An answer like that is lost.
    TooBig = -10,
    /// The time limit passed.
    TimedOut = -11,
    /// The one asked is itself waiting for us.
    Circle = -12,
}
impl Error {
    pub fn from_code(code: i64) -> Error {
        match code {
            -1 => Error::NotAllowed,
            -2 => Error::BadAddress,
            -3 => Error::NotFound,
            -4 => Error::LimitReached,
            -5 => Error::Interrupted,
            -7 => Error::Closed,
            -8 => Error::Busy,
            -9 => Error::Unprotected,
            -10 => Error::TooBig,
            -11 => Error::TimedOut,
            -12 => Error::Circle,
            _ => Error::BadRequest,
        }
    }
}

/// What a slot can hold. These are the only ways out of a container.
/// The values are bits, so a set of wants is a number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u64)]
pub enum Kind {
    /// Show text.
    Screen = 1,
    /// Receive typing. (A console that also has Screen.)
    Keyboard = 2,
    Clock = 4,
    /// Start apps.
    Launcher = 8,
    /// See what is running.
    Monitor = 16,
    Power = 32,
    /// A container this one started.
    Container = 64,
    /// Leads to another container.
    Line = 128,
    /// A disk drive, for its driver.
    Disk = 256,
    /// A USB controller, for its driver. Whoever has it decides what the keyboards on it say, so it can
    /// also type. No app gets one: the kernel starts the driver itself.
    Usb = 512,
}
impl Kind {
    pub const ALL: [(Kind, &'static str); 7] = [
        (Kind::Screen, "show text"),
        (Kind::Keyboard, "read what you type"),
        (Kind::Clock, "know the date and time"),
        (Kind::Launcher, "start other apps"),
        (Kind::Monitor, "see what is running"),
        (Kind::Power, "turn the computer off"),
        (Kind::Disk, "control the disk drive"),
    ];
}
pub const SLOTS: usize = 64;

/// Why a container ended. Encoded as reason << 32 | exit code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ending {
    Exited(u32),
    Stopped,
    ReadOutside,
    WroteOutside,
    RanData,
    Privileged,
    BadInstruction,
    OtherFault,
    /// It aimed its device at memory that isn't its own.
    DeviceOutside,
    /// It was built for another edition of the requests.
    OtherEdition,
}
impl Ending {
    pub fn encode(self) -> u64 {
        match self {
            Ending::Exited(code) => code as u64,
            Ending::Stopped => 1 << 32,
            Ending::ReadOutside => 2 << 32,
            Ending::WroteOutside => 3 << 32,
            Ending::RanData => 4 << 32,
            Ending::Privileged => 5 << 32,
            Ending::BadInstruction => 6 << 32,
            Ending::OtherFault => 7 << 32,
            Ending::DeviceOutside => 8 << 32,
            Ending::OtherEdition => 9 << 32,
        }
    }
    pub fn decode(value: u64) -> Ending {
        match value >> 32 {
            0 => Ending::Exited(value as u32),
            1 => Ending::Stopped,
            2 => Ending::ReadOutside,
            3 => Ending::WroteOutside,
            4 => Ending::RanData,
            5 => Ending::Privileged,
            6 => Ending::BadInstruction,
            8 => Ending::DeviceOutside,
            9 => Ending::OtherEdition,
            _ => Ending::OtherFault,
        }
    }
}

/// Bytes with a meaning on the console.
pub mod text {
    pub const PLAIN: &str = "\x10";
    pub const DIM: &str = "\x11";
    pub const GOOD: &str = "\x12";
    pub const BAD: &str = "\x13";
    pub const ACCENT: &str = "\x14";
    pub const CLEAR: &str = "\x0c";
}
/// Keys that aren't characters, as READ returns them.
pub mod key {
    pub const INTERRUPT: u8 = 3;
    pub const BACKSPACE: u8 = 8;
    pub const TAB: u8 = 9;
    pub const ENTER: u8 = b'\n';
    pub const ESCAPE: u8 = 27;
    pub const UP: u8 = 0x81;
    pub const DOWN: u8 = 0x82;
    pub const LEFT: u8 = 0x83;
    pub const RIGHT: u8 = 0x84;
    pub const DELETE: u8 = 0x85;
    pub const HOME: u8 = 0x86;
    pub const END: u8 = 0x87;
    pub const PAGE_UP: u8 = 0x88;
    pub const PAGE_DOWN: u8 = 0x89;
    /// Whether READ can give this byte.
    pub const fn exists(key: u8) -> bool {
        matches!(key, 1..=ESCAPE | b' '..=b'~' | UP..=PAGE_DOWN)
    }
}
