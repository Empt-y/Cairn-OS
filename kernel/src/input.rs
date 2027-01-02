//! Key presses, from the older kind of keyboard, the serial port or a driver, as the bytes in `abi::key`.
use abi::key;
use alloc::collections::VecDeque;

#[derive(Default)]
pub struct Input { pub keys: VecDeque<u8>, decoder: terminal::Keys }

impl Input {
    /// A key was pressed. True if it was Ctrl+C, which also makes the keys before it go.
    pub fn add(&mut self, key: u8) -> bool {
        if key == key::INTERRUPT {
            self.keys.clear();
            return true;
        }
        if self.keys.len() < 256 {
            self.keys.push_back(key);
        }
        false
    }
    /// Collect what was typed. True if it included Ctrl+C.
    pub fn poll(&mut self) -> bool {
        let mut interrupted = false;
        for _ in 0..64 {
            let key = match hal::keyboard_scancode() {
                Some(code) => self.decoder.scan(code),
                None => match hal::serial_receive() {
                    Some(byte) => self.decoder.serial(byte),
                    None => break,
                },
            };
            interrupted |= key.is_some_and(|key| self.add(key));
        }
        interrupted
    }
}
