//! Keeps notes, using the notes service.
#![no_std]
#![no_main]

use rt::alloc::{format, string::String};
use rt::{say, text::{ACCENT, PLAIN}, App, Ask, Error, Line};
rt::app!(main);

fn main(mut app: App) {
    let Some(screen) = app.screen else { return };
    let Some(notes) = app.line("notes") else {
        say!(screen, "I wasn't allowed to use your notes, so there is nothing I can do.");
        return;
    };
    let (verb, rest) = app.argument.split_once(' ').unwrap_or((&app.argument, ""));
    let result = match (verb, rest.trim()) {
        ("", _) => {
            let mut n = 0;
            while let Ok(note) = ask(&notes, &format!("get {}", n + 1)) {
                n += 1;
                say!(screen, "  {ACCENT}{n:>3}{PLAIN}  {note}");
            }
            if n == 0 {
                say!(screen, "You have no notes. To add one, type {ACCENT}note{PLAIN} and then what to remember.");
            }
            return;
        }
        ("remove", n) if n.parse::<usize>().is_ok() => ask(&notes, &format!("remove {n}")).map(|note| format!("Removed: {note}")),
        _ => ask(&notes, &format!("add {}", app.argument)).map(|_| "Noted.".into()),
    };
    match result {
        Ok(message) => say!(screen, "{message}"),
        Err(reason) => say!(screen, "That didn't work: {reason}."),
    }
}

fn ask(notes: &Line, request: &str) -> Result<String, String> {
    let answer = notes.ask(request.as_bytes()).map_err(|e| match e {
        Error::Closed => String::from("the notebook has stopped"),
        _ => String::from("the notebook didn't answer"),
    })?;
    let answer = String::from_utf8(answer).map_err(|_| String::from("the answer made no sense"))?;
    match answer.split_once(' ').unwrap_or((&answer, "")) {
        ("ok", text) => Ok(text.into()),
        (_, reason) => Err(reason.into()),
    }
}
