//! Key presses, from the keyboard or the serial port, as the bytes in `abi::key`.
use abi::key;
use alloc::collections::VecDeque;

#[derive(Default)]
pub struct Input { pub keys: VecDeque<u8>, decoder: terminal::Keys }

impl Input {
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
}
