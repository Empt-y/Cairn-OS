//! Keeps a line that an app passes on, and gives it to the next one that asks. It is here to
//! check that this is of no use once the first app has ended. Its listing also asks for a line to
//! the one that reads the disk, which the shell must not give it: that would show as one of use.
#![no_std]
#![no_main]

use rt::{alloc::{format, vec, vec::Vec}, files, receive, App, Ask, Event, Line};
rt::app!(main);

fn main(mut app: App) {
    let (mut buffer, mut kept, mut clients) = (vec![0; 64], Vec::from_iter(app.line("tree")), 0);
    loop {
        let _ = match receive(&mut buffer, 0) {
            Ok(Event::Question { number: 0, from, .. }) => {
                clients += 1;
                match Line::new(clients) {
                    Ok(line) => from.answer_with(b"", &line),
                    Err(_) => from.answer(b""),
                }
            }
            Ok(Event::Question { from, line: Some(line), .. }) => {
                kept.push(line);
                from.answer(b"")
            }
            // Is any of it of use here? A line that was cut can't even be passed on.
            Ok(Event::Question { from, .. }) => {
                let tried: Vec<_> = kept.drain(..).map(|line| (line.question(&files::Question::About.write()).send().err(), line)).collect();
                match tried.iter().find(|(error, _)| error.is_none()).or(tried.first()) {
                    Some((None, line)) => from.answer_with(b"it works", line),
                    Some((Some(why), _)) => from.answer(format!("{why:?}").as_bytes()),
                    None => from.answer(b""),
                }
            }
            Ok(Event::Dropped(_)) => Ok(()),
            Err(_) => return,
        };
    }
}
