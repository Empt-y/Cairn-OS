//! A badly behaved client. The tests use it to check that a service copes.
#![no_std]
#![no_main]

use rt::alloc::{format, vec};
use rt::{say, App, Ask, Error, Line, MAX_MESSAGE};
rt::app!(main);

fn main(mut app: App) {
    let Some(screen) = app.screen else { return };
    let Some(notes) = app.line("notes") else { return };
    // Its own rubbish goes after your notes, so that it can clear up without touching them.
    let first = (1..).find(|n| !notes.ask(format!("get {n}").as_bytes()).is_ok_and(|a| a.starts_with(b"ok"))).unwrap_or(1);
    let mut wrong = 0;
    let mut expect = |ok: bool| if !ok { wrong += 1 };
    // Ask without room for the answers.
    for _ in 0..200 {
        expect(notes.question(b"add spam").room(0).send().is_err_and(|e| e == Error::TooBig));
    }
    for _ in 0..200 {
        expect(notes.ask(format!("remove {first}").as_bytes()) == Ok(b"ok spam".to_vec()));
    }
    // Nonsense, nothing at all, and the longest message.
    expect(notes.ask(&[0xFF; 100]).is_ok_and(|a| a.starts_with(b"no")));
    expect(notes.ask(b"").is_ok_and(|a| a.starts_with(b"no")));
    expect(notes.ask(&vec![b'x'; MAX_MESSAGE]).is_ok_and(|a| a.starts_with(b"no")));
    expect(notes.ask(&vec![b'x'; MAX_MESSAGE + 1]) == Err(Error::TooBig));
    // Push lines at it that it never asked for.
    if let Ok(line) = Line::new(1) {
        for _ in 0..200 {
            expect(notes.question(b"get 1").lend(&line).send().is_ok());
        }
    }
    // Use up every slot with lines, and get them all back.
    for _ in 0..3 {
        let mut hoard = vec![];
        while let Ok(line) = Line::new(1) {
            hoard.push(line);
        }
        expect(hoard.len() >= 60);
    }
    say!(screen, "{}", if wrong == 0 { "The service coped with everything." } else { "Something went wrong." });
}
