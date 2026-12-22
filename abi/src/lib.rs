//! The contract between apps and the kernel: every request an app can make.
#![no_std]

/// Request numbers. An app puts one in RAX, arguments in RDI, RSI, RDX, R10,
/// and executes `int 0x80`. The answer comes back in RAX; negative is an Error.
pub mod call {
    /// (code) End this container.
    pub const EXIT: u64 = 0;
    /// (console, address, length)
    pub const WRITE: u64 = 1;
    /// (console, address, length) Waits for at least one key; returns the count.
    pub const READ: u64 = 2;
    /// (milliseconds)
    pub const SLEEP: u64 = 3;
    /// (pages) More memory, zeroed; returns its address.
    pub const GROW: u64 = 4;
    /// (clock, address of 7 bytes): year low, year high, month, day, hour, minute, second
    pub const TIME: u64 = 5;
    /// (launcher, address, length, slots) Start the app named by the first word;
    /// the rest is its argument. `slots` has a bit for each of the caller's own
    /// slots to share. Returns a slot for the new container.
    pub const LAUNCH: u64 = 6;
    /// (container) Waits until it ends, then returns an Ending and frees the slot.
    pub const WAIT: u64 = 7;
    /// (container)
    pub const STOP: u64 = 8;
    /// (slot) Which Kind of thing the slot holds.
    pub const DESCRIBE: u64 = 9;
    /// (monitor, index, address, length) A line about the nth running container.
    pub const CONTAINER: u64 = 10;
    /// (launcher, index, address, length) Name, wants and description of the nth app.
    pub const APP: u64 = 11;
    /// (address, length) This container's argument.
    pub const ARGUMENT: u64 = 12;
    /// (power, 0 = off or 1 = restart)
    pub const POWER: u64 = 13;
    /// (monitor, 0 = free or 1 = total) Memory in KiB.
    pub const MEMORY: u64 = 14;
    /// () Make a channel. Returns the slots of its two ends: first | second << 8.
    pub const CHANNEL: u64 = 15;
    /// (channel, address, length, options) Waits until the other end takes it.
    /// Options: 0, or 1 + a slot whose channel to pass along, plus NOW.
    pub const SEND: u64 = 16;
    /// (slots, address, room) Wait for a message on any of the channels whose
    /// bits are set. Returns a Received.
    pub const RECEIVE: u64 = 17;
    /// (channel, address, length, room) Send, then wait for the answer in the same
    /// place. As one step, so that whoever answers never has to wait.
    pub const CALL: u64 = 18;
    /// (slot) Give up what the slot holds.
    pub const CLOSE: u64 = 19;
    /// (disk, what, value) For drivers. Taking hold of the device comes first.
    pub const DEVICE: u64 = 20;
}
/// What DEVICE can do.
pub mod device {
    /// Take hold of the device. Fails if another driver has it.
    pub const OPEN: u64 = 0;
    /// (offset) Read one of the numbers that describe it.
    pub const CONFIG: u64 = 1;
    /// (group) Map a group of its registers; returns size << 48 | address - USER_START,
    /// with the size in pages.
    pub const REGISTERS: u64 = 2;
    /// (address) Let it use this page of ours; returns the device's address for it.
    pub const SHARE: u64 = 3;
}
/// Where containers' memory begins.
pub const USER_START: u64 = 0x4000_0000_0000;
/// For SEND: fail with Busy if the other end isn't waiting right now.
pub const NOW: u64 = 1 << 8;
/// The longest message: a page, and some room to say what it is.
pub const MAX_MESSAGE: usize = 4096 + 64;

/// What RECEIVE and CALL answer with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Received {
    /// The slot of the channel that it came through.
    pub from: usize,
    pub length: usize,
    /// The slot of a channel that came with it.
    pub channel: Option<usize>,
    /// Not a message: nobody is left at the other end.
    pub closed: bool,
}
impl Received {
    pub fn encode(self) -> u64 {
        self.length as u64 | (self.from as u64) << 16 | (self.channel.map_or(0, |c| c as u64 + 1)) << 24
            | (self.closed as u64) << 32
    }
    pub fn decode(value: u64) -> Received {
        Received {
            from: (value >> 16 & 0xFF) as usize,
            length: (value & 0xFFFF) as usize,
            channel: (value >> 24 & 0xFF).checked_sub(1).map(|c| c as usize),
            closed: value >> 32 & 1 == 1,
        }
    }
}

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
    /// Nobody is left at the channel's other end.
    Closed = -7,
    /// The other end isn't waiting for a message.
    Busy = -8,
    /// This computer can't keep a device within bounds.
    Unprotected = -9,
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
    /// One end of a channel to another container.
    Channel = 128,
    /// A disk drive, for its driver.
    Disk = 256,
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
pub const SLOTS: usize = 32;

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
    pub const ENTER: u8 = b'\n';
    pub const ESCAPE: u8 = 27;
    pub const UP: u8 = 0x81;
    pub const DOWN: u8 = 0x82;
    pub const LEFT: u8 = 0x83;
    pub const RIGHT: u8 = 0x84;
}
