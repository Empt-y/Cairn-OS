//! A service that remembers notes for other apps, until the computer is turned off.
//!
//! Requests are text: "add TEXT", "get N" and "remove N", counting from 1. The
//! answers are "ok", "ok TEXT", or "no" and a reason.
#![no_std]
#![no_main]

use rt::alloc::{format, string::String, vec::Vec};
use rt::App;
rt::app!(main);

const MOST: usize = 500;

fn main(mut app: App) {
    if app.channels.is_empty() {
        return;
    }
    let mut notes: Vec<String> = Vec::new();
    rt::serve(app.channels.remove(0), |request| answer(&mut notes, request).into_bytes());
}

fn answer(notes: &mut Vec<String>, request: &[u8]) -> String {
    let Ok(request) = core::str::from_utf8(request) else { return "no that isn't text".into() };
    let (verb, rest) = request.split_once(' ').unwrap_or((request, ""));
    let place = rest.parse::<usize>().ok().and_then(|n| n.checked_sub(1)).filter(|n| *n < notes.len());
    match (verb, place) {
        ("add", _) if rest.trim().is_empty() || rest.len() > 1000 => "no a note is 1 to 1000 letters long".into(),
        ("add", _) if notes.len() == MOST => "no the notebook is full".into(),
        ("add", _) => {
            // Notes are shown on the screen later, so keep only what is safe to show.
            notes.push(rest.chars().filter(|c| !c.is_control()).collect());
            "ok".into()
        }
        ("get", Some(n)) => format!("ok {}", notes[n]),
        ("remove", Some(n)) => format!("ok {}", notes.remove(n)),
        ("get" | "remove", None) => "no there is no such note".into(),
        _ => "no unknown request".into(),
    }
}
