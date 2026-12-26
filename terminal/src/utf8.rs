//! Letters longer than one byte, put together as their bytes arrive.

/// A piece of output can end within a letter, so its start waits here for the rest.
#[derive(Default)]
pub struct Utf8 {
    bytes: [u8; 4],
    length: usize,
}

impl Utf8 {
    /// Give each letter that is complete now to `each`. Bytes that can't be a letter become
    /// U+FFFD. What follows them counts for itself, so a broken letter can't swallow anything.
    pub fn push(&mut self, byte: u8, mut each: impl FnMut(char)) {
        loop {
            let first = self.length == 0;
            if let Some(place) = self.bytes.get_mut(self.length) {
                *place = byte;
                self.length += 1;
            }
            let error = match core::str::from_utf8(self.bytes.get(..self.length).unwrap_or_default()) {
                Ok(text) => {
                    text.chars().for_each(&mut each);
                    self.length = 0;
                    return;
                }
                Err(error) => error,
            };
            if error.error_len().is_none() {
                return; // so far it is the start of a letter
            }
            self.length = 0;
            each(char::REPLACEMENT_CHARACTER);
            if first {
                return;
            }
        }
    }

    /// Whether a letter has begun and not ended.
    pub fn waiting(&self) -> bool {
        self.length != 0
    }

    /// Forget the start of a letter.
    pub fn clear(&mut self) {
        self.length = 0;
    }
}
