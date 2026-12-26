//! Shows a text. It can read the one file that it was given.
#![no_std]
#![no_main]

use rt::alloc::{string::String, vec::Vec};
use rt::{files::Place, pages::{Pages, COLUMNS}, say, text::{BAD, DIM, PLAIN}, App};
rt::app!(main);

fn main(mut app: App) {
    let Some(screen) = app.screen else { return };
    let Some(file) = app.line("file").map(Place::from) else { return say!(screen, "I wasn't given a file.") };
    let mut pages = Pages::new(screen, app.keyboard);
    let mut line = String::new();
    let (mut at, mut rest, mut replaced) = (0u64, Vec::new(), false);
    let (mut started, mut returned) = (false, false);
    loop {
        let piece = match file.read(at, 16 << 10) {
            Ok(piece) => piece,
            Err(trouble) => {
                if !line.is_empty() {
                    pages.line(&line);
                }
                return say!(screen, "{BAD}I can't read {}: {}.{PLAIN}", if at == 0 { "it" } else { "the rest" }, trouble.meaning());
            }
        };
        if at == 0 && piece.is_empty() {
            return say!(screen, "This file is empty.");
        }
        if at == 0 && piece.iter().take(4096).any(|b| *b == 0) {
            return say!(screen, "This isn't a text, so I can't show it.");
        }
        let end = piece.is_empty();
        at += piece.len() as u64;
        rest.extend(piece);
        // A letter can be longer than a byte, and lie across two pieces.
        while !rest.is_empty() {
            let (good, bad) = match core::str::from_utf8(&rest) {
                Ok(text) => (text.len(), 0),
                Err(e) => (e.valid_up_to(), match e.error_len() {
                    Some(n) => n,
                    None if end => rest.len() - e.valid_up_to(),
                    None => 0,
                }),
            };
            let text = core::str::from_utf8(&rest[..good]).unwrap_or_default();
            for c in text.chars().chain((bad > 0).then_some('\u{fffd}')) {
                // Windows programs put a mark at the start of a text, which isn't part of it.
                if !core::mem::replace(&mut started, true) && c == '\u{feff}' {
                    continue;
                }
                // Lines end in one of these, or on Windows in both.
                let ends = matches!(c, '\n' | '\r');
                if core::mem::replace(&mut returned, c == '\r') && c == '\n' {
                    continue;
                }
                match c {
                    '\n' | '\r' => {}
                    '\t' => line.push_str(&"    "[line.chars().count() % 4..]),
                    _ if font::has(c) => line.push(c),
                    _ => {
                        replaced = true;
                        line.push('?');
                    }
                }
                if ends || line.chars().count() > COLUMNS {
                    // Between words, if there is a good place.
                    let after = |letters| line.char_indices().nth(letters).map_or(line.len(), |(at, _)| at);
                    let end = if ends { line.len() } else { line.rfind(' ').filter(|at| *at > after(COLUMNS / 2)).map_or(after(COLUMNS), |at| at + 1) };
                    let next = line.split_off(end);
                    if !pages.line(line.trim_end()) {
                        return;
                    }
                    line = next;
                }
            }
            rest.drain(..good + bad);
            if bad == 0 {
                break;
            }
        }
        if end {
            break;
        }
    }
    if !line.is_empty() && !pages.line(&line) {
        return;
    }
    if replaced {
        pages.line("");
        pages.line(&rt::alloc::format!("{DIM}Letters that I can't show yet appear as ?. The file itself is fine.{PLAIN}"));
    }
}
