//! A badly behaved client. The tests use it to check that a service copes.
#![no_std]
#![no_main]

use rt::alloc::{format, vec};
use rt::{say, App, Channel, Error};
rt::app!(main);

fn main(mut app: App) {
    let Some(screen) = app.screen else { return };
    if app.channels.is_empty() {
        return;
    }
    let notes = app.channels.remove(0);
    // Its own rubbish goes after your notes, so that it can clear up without touching them.
    let first = (1..).find(|n| !notes.call(format!("get {n}").as_bytes()).is_ok_and(|a| a.starts_with(b"ok"))).unwrap_or(1);
    let mut wrong = 0;
    let mut expect = |ok: bool| if !ok { wrong += 1 };
    // Ask without ever listening for the answers.
    for _ in 0..200 {
        expect(notes.send(b"add spam").is_ok());
    }
    for _ in 0..200 {
        expect(notes.call(format!("remove {first}").as_bytes()) == Ok(b"ok spam".to_vec()));
    }
    // Nonsense, nothing at all, and the longest message.
    expect(notes.call(&[0xFF; 100]).is_ok_and(|a| a.starts_with(b"no")));
    expect(notes.call(b"").is_ok_and(|a| a.starts_with(b"no")));
    expect(notes.call(&vec![b'x'; 4160]).is_ok_and(|a| a.starts_with(b"no")));
    expect(notes.call(&vec![b'x'; 4161]) == Err(Error::BadRequest));
    // Push channels at it that it never asked for.
    if let Ok((a, _b)) = Channel::pair() {
        for _ in 0..100 {
            expect(notes.send_with(b"get 1", &a).is_ok());
        }
        // Nobody else holds the other end, so waiting would be for ever.
        expect(a.send(b"anyone?") == Err(Error::Closed));
    }
    // Use up every slot with channels, and get them all back.
    for _ in 0..3 {
        let mut hoard = vec![];
        while let Ok(pair) = Channel::pair() {
            hoard.push(pair);
        }
        expect(hoard.len() >= 14);
    }
    say!(screen, "{}", if wrong == 0 { "The service coped with everything." } else { "Something went wrong." });
}
