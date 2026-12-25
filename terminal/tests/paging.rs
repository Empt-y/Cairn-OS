//! Run the actual pager with a two-key keyboard. The second key tells us
//! whether the first ended the prompt or was ignored.
use abi::{key, text};
use std::cell::Cell;

struct Screen;
#[derive(Clone, Copy)]
struct Keyboard;

thread_local! {
    static INPUT: Cell<[Option<u8>; 2]> = const { Cell::new([None, None]) };
}

impl Keyboard {
    fn key(&self) -> Result<u8, ()> {
        let [first, next] = INPUT.get();
        INPUT.set([next, None]);
        first.ok_or(())
    }
}

mod output {
    macro_rules! ask {
    ($screen:expr, $($args:tt)*) => { let _ = (&$screen, format_args!($($args)*)); };
}

    macro_rules! say {
    ($screen:expr, $($args:tt)*) => { ask!($screen, $($args)*); };
}
    pub(crate) use {ask, say};
}
use output::{ask, say};

#[rustfmt::skip]
#[path = "../../rt/src/pages.rs"]
mod pages;

fn more(first: Option<u8>, second: u8) -> bool {
    let mut reader = pages::Pages::new(Screen, Some(Keyboard));
    INPUT.set([first, Some(second)]);
    for _ in 0..20 {
        assert!(reader.line("one row"));
    }
    reader.line("next page")
}

#[test]
fn only_page_on_requested_keys() {
    for byte in 0..=255 {
        for next in [b'q', b' '] {
            let advance = match byte {
                b'Q' | b'q' | key::ESCAPE | key::INTERRUPT => false,
                32..=126 | key::ENTER | key::DOWN | key::PAGE_DOWN => true,
                _ => next == b' ',
            };
            assert_eq!(more(Some(byte), next), advance, "first {byte} next {next}");
        }
    }
    assert!(!more(None, b' '));
}
