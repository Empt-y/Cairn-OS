//! Key presses, from the keyboard or the serial port, as the bytes in `abi::key`.
use abi::key;
use alloc::collections::VecDeque;

// Codes 0x02..=0x35, UK layout.
const PLAIN: &[u8; 52] = b"1234567890-=\x00\x00qwertyuiop[]\x00\x00asdfghjkl;'`\x00#zxcvbnm,./";
const SHIFTED: &[u8; 52] = b"!\"\x00$%^&*()_+\x00\x00QWERTYUIOP{}\x00\x00ASDFGHJKL:@\x00\x00~ZXCVBNM<>?";

#[derive(Default)]
pub struct Input { pub keys: VecDeque<u8>, shift: u8, ctrl: bool, caps: bool, extended: bool, skip: u8, escape: u8 }

impl Input {
    /// Collect what was typed. True if it included Ctrl+C.
    pub fn poll(&mut self) -> bool {
        let mut interrupted = false;
        for _ in 0..64 {
            let key = match hal::keyboard_scancode() {
                Some(code) => self.decode(code),
                None => match hal::serial_receive() {
                    Some(byte) => self.from_serial(byte),
                    None => break,
                },
            };
            match key {
                Some(key::INTERRUPT) => {
                    self.keys.clear();
                    interrupted = true;
                }
                Some(k) if self.keys.len() < 256 => self.keys.push_back(k),
                _ => {}
            }
        }
        interrupted
    }

    fn decode(&mut self, code: u8) -> Option<u8> {
        if self.skip > 0 {
            self.skip -= 1;
            return None;
        }
        match code {
            0xE0 => { self.extended = true; return None }
            0xE1 => { self.skip = 2; return None } // Pause
            _ => {}
        }
        let extended = core::mem::take(&mut self.extended);
        let (down, code) = (code & 0x80 == 0, code & 0x7F);
        match code {
            0x2A | 0x36 if extended => return None,
            0x2A => { self.shift = self.shift & 2 | down as u8; return None }
            0x36 => { self.shift = self.shift & 1 | (down as u8) << 1; return None }
            0x1D => { self.ctrl = down; return None }
            _ if !down => return None,
            0x3A => { self.caps = !self.caps; return None }
            _ => {}
        }
        if extended {
            return match code {
                0x48 => Some(key::UP),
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
                    _ if self.ctrl => (PLAIN[i] == b'c').then_some(key::INTERRUPT),
                    c => Some(c),
                }
            }
            _ => None,
        }
    }

    /// Terminals send arrows as ESC [ A to D.
    fn from_serial(&mut self, byte: u8) -> Option<u8> {
        self.escape = match (self.escape, byte) {
            (0, 27) => 1,
            (1, b'[') => 2,
            (2, _) => {
                self.escape = 0;
                return match byte {
                    b'A' => Some(key::UP),
                    b'B' => Some(key::DOWN),
                    b'C' => Some(key::RIGHT),
                    b'D' => Some(key::LEFT),
                    _ => None,
                };
            }
            _ => 0,
        };
        match byte {
            b'\r' | b'\n' => Some(key::ENTER),
            8 | 127 => Some(key::BACKSPACE),
            3 => Some(key::INTERRUPT),
            32..=126 if self.escape == 0 => Some(byte),
            _ => None,
        }
    }
}
