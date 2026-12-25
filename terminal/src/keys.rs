//! Set 1 scan codes and lab serial input use independent state.
use abi::key;

// Codes 0x02..=0x35, UK layout.
const PLAIN: &[u8; 52] = b"1234567890-=\x00\x00qwertyuiop[]\x00\x00asdfghjkl;'`\x00#zxcvbnm,./";
const SHIFTED: &[u8; 52] = b"!\"\x00$%^&*()_+\x00\x00QWERTYUIOP{}\x00\x00ASDFGHJKL:@\x00\x00~ZXCVBNM<>?";

#[derive(Default)]
pub struct Keys {
    shift: u8,
    ctrl: u8,
    caps: bool,
    extended: bool,
    skip: u8,
    serial: Escape,
}

#[derive(Default)]
enum Escape {
    #[default]
    Plain,
    Esc,
    Bracket,
    Digit(u8),
    Discard,
}

impl Keys {
    pub fn scan(&mut self, code: u8) -> Option<u8> {
        if self.skip > 0 {
            self.skip -= 1;
            return None;
        }
        match code {
            0xE0 => {
                self.extended = true;
                return None;
            }
            0xE1 => {
                self.extended = false;
                self.skip = 2;
                return None;
            } // Pause
            _ => {}
        }
        let extended = core::mem::take(&mut self.extended);
        let (down, code) = (code & 0x80 == 0, code & 0x7F);
        match code {
            0x2A | 0x36 if extended => return None,
            0x2A => {
                self.shift = self.shift & 2 | down as u8;
                return None;
            }
            0x36 => {
                self.shift = self.shift & 1 | (down as u8) << 1;
                return None;
            }
            0x1D => {
                let bit = if extended { 2 } else { 1 };
                if down {
                    self.ctrl |= bit
                } else {
                    self.ctrl &= !bit
                }
                return None;
            }
            _ if !down => return None,
            0x3A if !extended => {
                self.caps = !self.caps;
                return None;
            }
            _ => {}
        }
        if extended {
            return match code {
                0x47 => Some(key::HOME),
                0x48 => Some(key::UP),
                0x49 => Some(key::PAGE_UP),
                0x4f => Some(key::END),
                0x51 => Some(key::PAGE_DOWN),
                0x53 => Some(key::DELETE),
                0x50 => Some(key::DOWN),
                0x4B => Some(key::LEFT),
                0x4D => Some(key::RIGHT),
                0x1C => Some(key::ENTER),
                0x35 => Some(b'/'),
                _ => None,
            };
        }
        let shift = self.shift != 0;
        match code {
            0x01 => Some(key::ESCAPE),
            0x0E => Some(key::BACKSPACE),
            0x0F => Some(key::TAB),
            0x1C => Some(key::ENTER),
            0x39 => Some(b' '),
            0x37 => Some(b'*'),
            0x56 => Some(if shift { b'|' } else { b'\\' }),
            0x47..=0x53 => Some(b"789-456+1230."[code as usize - 0x47]),
            0x02..=0x35 => {
                let i = code as usize - 2;
                let upper = shift != (self.caps && PLAIN[i].is_ascii_lowercase());
                match if upper { SHIFTED[i] } else { PLAIN[i] } {
                    0 => None,
                    _ if self.ctrl != 0 => match PLAIN[i] {
                        b'h' | b'i' | b'j' | b'm' => None,
                        c @ b'a'..=b'z' => Some(c - b'a' + 1),
                        _ => None,
                    },
                    c => Some(c),
                }
            }
            _ => None,
        }
    }

    /// One byte at a time. Unsupported parameters consume through their final
    /// byte, so no part of a numeric escape is typed into the document.
    pub fn serial(&mut self, byte: u8) -> Option<u8> {
        use Escape::*;
        let state = core::mem::take(&mut self.serial);
        match byte {
            27 => {
                self.serial = Esc;
                return None;
            }
            8 | 127 => return Some(key::BACKSPACE),
            9 => return Some(key::TAB),
            10 | 13 => return Some(key::ENTER),
            1..=26 => return Some(byte),
            32..=126 => {}
            _ => return None,
        }
        match (state, byte) {
            (Esc, b'[') => self.serial = Bracket,
            (Plain | Esc, _) => return Some(byte),
            (Bracket, b'A') => return Some(key::UP),
            (Bracket, b'B') => return Some(key::DOWN),
            (Bracket, b'C') => return Some(key::RIGHT),
            (Bracket, b'D') => return Some(key::LEFT),
            (Bracket, b'H') => return Some(key::HOME),
            (Bracket, b'F') => return Some(key::END),
            (Bracket, b'0'..=b'9') => self.serial = Digit(byte),
            (Digit(n), b'~') => {
                return match n {
                    b'1' | b'7' => Some(key::HOME),
                    b'4' | b'8' => Some(key::END),
                    b'3' => Some(key::DELETE),
                    b'5' => Some(key::PAGE_UP),
                    b'6' => Some(key::PAGE_DOWN),
                    _ => None,
                }
            }
            (_, 0x20..=0x3f) => self.serial = Discard,
            _ => {}
        }
        None
    }
}
