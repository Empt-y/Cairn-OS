//! What a keyboard says, as keys. From the USB HID specification 1.11, appendix B, and its usage tables.
use terminal::Keys;

/// The codes of the older kind of keyboard for the numbers that USB has, from 4 on, so that both kinds are
/// read by the same table and have the same layout. Those above 0xE000 have two bytes, and 0 has no use here.
const CODES: [u16; 98] = [
    // a to z
    0x1E, 0x30, 0x2E, 0x20, 0x12, 0x21, 0x22, 0x23, 0x17, 0x24, 0x25, 0x26, 0x32, 0x31, 0x18, 0x19, 0x10, 0x13, 0x1F, 0x14, 0x16, 0x2F, 0x11, 0x2D, 0x15, 0x2C,
    // 1 to 0, Enter, Escape, Backspace, Tab, Space
    0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0x1C, 0x01, 0x0E, 0x0F, 0x39,
    // - = [ ] \ # ; ' ` , . / and Caps Lock
    0x0C, 0x0D, 0x1A, 0x1B, 0x2B, 0x2B, 0x27, 0x28, 0x29, 0x33, 0x34, 0x35, CAPS,
    // F1 to F12, Print Screen, Scroll Lock, Pause
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    // Insert, Home, Page Up, Delete, End, Page Down, Right, Left, Down, Up
    0, 0xE047, 0xE049, 0xE053, 0xE04F, 0xE051, 0xE04D, 0xE04B, 0xE050, 0xE048,
    // The block of numbers: Num Lock / * - + Enter, 1 to 9, 0 and .
    0, 0xE035, 0x37, 0x4A, 0x4E, 0xE01C, 0x4F, 0x50, 0x51, 0x4B, 0x4C, 0x4D, 0x47, 0x48, 0x49, 0x52, 0x53,
    // The key beside the left Shift, and the one for menus
    0x56, 0,
];
const CAPS: u16 = 0x3A;
/// The keys that change others, in the order of their bits: left Ctrl, Shift, Alt and Windows, then the right ones.
const CHANGERS: [u16; 8] = [0x1D, 0x2A, 0, 0, 0xE01D, 0x36, 0, 0];

/// A key that is held comes again after a while, and then quickly. A USB keyboard leaves that to us.
const FIRST: u32 = 500;
const AGAIN: u32 = 40;

/// How many bytes of a report mean something: one for the keys that change others, one that is free, and six keys.
pub const REPORT: usize = 8;

/// One keyboard.
#[derive(Default)]
pub struct Keyboard {
    keys: Keys,
    changers: u8,
    held: [u8; 6],
    /// The key that comes again, and in how many milliseconds.
    again: Option<(u8, u32)>,
}
impl Keyboard {
    fn press(&mut self, code: u16) -> Option<u8> {
        if code == 0 {
            return None;
        }
        if code >> 8 != 0 {
            self.keys.scan((code >> 8) as u8);
        }
        self.keys.scan(code as u8)
    }
    fn code(usage: u8) -> u16 {
        usage.checked_sub(4).and_then(|i| CODES.get(i as usize)).copied().unwrap_or(0)
    }
    /// The keyboard says which keys are down. `out` is told each key that was pressed just now. A report that is too short, or
    /// that says that too many keys are down to tell, changes nothing.
    pub fn report(&mut self, report: &[u8], mut out: impl FnMut(u8)) {
        let Some(&[changers, _, ref now @ ..]) = report.first_chunk::<REPORT>() else { return };
        // 1 to 3 are errors, and not keys.
        if now.iter().any(|usage| matches!(usage, 1..=3)) {
            return;
        }
        for (bit, code) in CHANGERS.into_iter().enumerate() {
            let (was, is) = (self.changers >> bit & 1, changers >> bit & 1);
            if was != is {
                self.press(if is == 1 { code } else { code | (code != 0) as u16 * 0x80 });
            }
        }
        self.changers = changers;
        let before = core::mem::replace(&mut self.held, *now);
        if self.again.is_some_and(|(usage, _)| !now.contains(&usage)) {
            self.again = None;
        }
        for (i, &usage) in now.iter().enumerate() {
            if usage == 0 || before.contains(&usage) || now[..i].contains(&usage) {
                continue;
            }
            let code = Self::code(usage);
            if let Some(key) = self.press(code) {
                out(key);
                self.again = Some((usage, FIRST));
            }
        }
    }
    /// Some milliseconds have passed. Returns the key that is held, when it is time for it to come again.
    pub fn pass(&mut self, milliseconds: u32) -> Option<u8> {
        let (usage, left) = self.again?;
        if left > milliseconds {
            self.again = Some((usage, left - milliseconds));
            return None;
        }
        self.again = Some((usage, AGAIN));
        self.press(Self::code(usage))
    }
}
