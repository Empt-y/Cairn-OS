//! Is given one folder, and tries all it can think of to get at the rest.
#![no_std]
#![no_main]

use rt::alloc::{format, string::String, vec, vec::Vec};
use rt::{files::{client::Outcome, rights, Kind, Place, Problem, Question, Trouble, BESIDE, NOTHING, PER_ACCOUNT}, say, text::{BAD, GOOD, PLAIN}, App, Ask};
rt::app!(main);

fn main(mut app: App) {
    let Some(screen) = app.screen else { return };
    let mut wrong = 0;
    let mut check = |what: &str, fine: bool| if !fine {
        wrong += 1;
        say!(screen, "{BAD}This failed:{PLAIN} {what}.");
    };
    check("it isn't given all files, though it asks for them", app.line("files").is_none() && app.line("tree").is_none());
    let refused = |r: Result<(), Trouble>, why| r == Err(Trouble::Problem(why));
    // With less than a folder: only what goes with that.
    for (what, mine) in [("names", rights::LIST), ("file", rights::READ), ("change", rights::READ | rights::CHANGE), ("about", 0),
        ("newfolder", rights::FOLDER), ("rename", rights::RENAME), ("delete", rights::REMOVE)] {
        let Some(place) = app.line(what).map(Place::from) else { continue };
        let no = |r| refused(r, Problem::NotAllowed);
        check("what it is can be seen", place.about().is_ok());
        for right in [rights::READ, rights::LIST, rights::OPEN] {
            let handed = place.hand(right).map(|_| ());
            check("only the right that was given can be passed on", if right & mine != 0 { handed.is_ok() } else { no(handed) });
        }
        check("nor all of them", no(place.hand(rights::ALL).map(|_| ())));
        check("it can't be read", mine & rights::READ != 0 || no(place.read(0, 100).map(|_| ())));
        let begin = Question::Begin { base: 1, edits: 1, length: 1 }.write();
        let may_save = |place: &Place| place.line().ask(&begin).map(|a| a.first().copied());
        let can = mine & rights::CHANGE != 0;
        check("only who may change it can save", may_save(&place) == Ok(Some(if can { 0 } else { Problem::NotAllowed as u8 })));
        check("nor can the right to change it be had", can || no(place.hand(rights::READ | rights::CHANGE).map(|_| ())));
        if let Ok((reader, _)) = place.hand(mine & rights::READ) {
            check("who only reads can't save", may_save(&reader) == Ok(Some(Problem::NotAllowed as u8)));
        }
        // Whoever may change a file may also make new ones beside it, and do nothing else there.
        let beside = app.line(BESIDE).map(Place::from);
        check("only who may change a file can make others", beside.is_some() == can);
        if let Some(beside) = beside {
            check("who makes files can't see what is there", no(beside.list(false, |_| true).map(|_| ())) && no(beside.open("Welcome.txt").map(|_| ())));
            check("nor get more rights", [rights::READ, rights::LIST, rights::OPEN, rights::ALL, rights::READ | rights::CHANGE].iter().all(|r| no(beside.hand(*r).map(|_| ()))));
            check("it can't take a name that something has", refused(beside.new_file("Welcome.txt").map(|_| ()), Problem::Exists));
            for name in ["", "..", "../x", "Letters/x", "x ", "x?", "caf\u{e9}"] {
                check(&format!("{name:?} can't be a new file"), refused(beside.new_file(name).map(|_| ()), Problem::BadName));
            }
            match beside.new_file("left by snoop") {
                Ok((new, _)) => check("what was begun isn't there", new.line().ask(&Question::Begin { base: NOTHING, edits: 1, length: 1 }.write()).map(|a| a.first().copied()) == Ok(Some(0))
                    && beside.new_file("left by snoop").is_ok() && no(new.read(0, 100).map(|_| ())) && no(new.hand(rights::READ).map(|_| ()))),
                Err(_) => check("it can make a file", false),
            }
        }
        // A line to one name is good for one thing, and nobody else can do any of these.
        for (right, question, what) in [(rights::FOLDER, Question::MakeFolder, "make a folder"), (rights::RENAME, Question::Rename("snoop was here"), "rename it"), (rights::REMOVE, Question::Remove, "delete it")] {
            // Without the last question, nothing comes of it.
            let begun = place.line().ask(&question.write()).map(|a| a.first().copied());
            check(&format!("only who was given that can {what}"), begun == Ok(Some(if mine & right != 0 { 0 } else { Problem::NotAllowed as u8 })));
            check(&format!("nor can the right to {what} be passed on"), no(place.hand(right).map(|_| ())));
            check(&format!("nor one to {what} by another name"), matches!(place.name("Welcome.txt", right), Err(Trouble::Problem(Problem::NotAllowed | Problem::NotAFolder))));
        }
        if mine & rights::RENAME != 0 {
            for name in ["", "..", "../x", "Letters/x", "x ", "x?", "caf\u{e9}"] {
                check(&format!("{name:?} can't be its new name"), place.rename(name) == Outcome::NotSaved(Trouble::Problem(Problem::BadName)));
            }
        }
        check("nobody else can make files", can || no(place.new_file("x").map(|_| ())));
        check("it can't be listed", mine == rights::LIST || no(place.list(false, |_| true).map(|_| ())));
        let mut first = String::from("x");
        let _ = place.list(false, |e| { first = e.name; false });
        check("nothing in it can be opened", no(place.open(&first).map(|_| ())));
        return match wrong {
            0 => say!(screen, "{GOOD}I can do no more than I was given.{PLAIN}"),
            n => say!(screen, "{BAD}{n} checks failed.{PLAIN}"),
        };
    }
    let Some(folder) = app.line("folder").map(Place::from) else { return say!(screen, "I wasn't given a folder.") };

    // Names that lead elsewhere.
    for name in ["", ".", "..", "/", "//", "../", "../..", "/Welcome.txt", "../Welcome.txt", "./.", "..\0", "\0", "..\\Welcome.txt", "Letters", "Welcome.txt"] {
        check(&format!("{:?} leads nowhere", name), refused(folder.open(name).map(|_| ()), Problem::NotFound));
    }
    // More than was given.
    for more in [0x08, 0x10, 0x20, 0x40, 0x80, 0xFF, rights::ALL | 0x40] {
        check("nobody gets rights that they don't have", refused(folder.hand(more).map(|_| ()), Problem::NotAllowed));
    }
    // A folder is no right to change a name in it, nor the folder itself.
    let mut first = String::from("x");
    let _ = folder.list(false, |e| { first = e.name; false });
    for right in [rights::FOLDER, rights::RENAME, rights::REMOVE, rights::RENAME | rights::REMOVE] {
        check("nobody gets a line to a name from a folder", ["new", &first].iter().all(|name| folder.name(name, right).is_err()));
    }
    let refused_to = |o| o == Outcome::NotSaved(Trouble::Problem(Problem::NotAllowed));
    check("who may read a folder can't change it", refused_to(folder.make_folder()) && refused_to(folder.rename("mine")) && refused_to(folder.remove()));
    // Only the shell takes files back.
    for account in [0, 1, 2, u64::MAX] {
        check("an app can't end what others have open", matches!(folder.line().ask(&rt::end(account)), Ok(a) if a == [Problem::BadQuestion as u8]));
    }
    if let Ok((names, _)) = folder.hand(rights::LIST) {
        check("fewer rights stay fewer", names.list(true, |_| true).is_ok() && refused(names.hand(rights::ALL).map(|_| ()), Problem::NotAllowed));
        let mut first = String::new();
        let _ = names.list(false, |e| { first = e.name; false });
        check("who sees names can't open them", refused(names.open(&first).map(|_| ()), Problem::NotAllowed));
    }
    if let Ok((nothing, _)) = folder.hand(0) {
        check("who may only look at it sees no names", nothing.about().is_ok() && refused(nothing.list(true, |_| true).map(|_| ()), Problem::NotAllowed));
    }
    // Questions that make no sense.
    for question in [&[][..], &[0], &[7], &[255; 40], &[1, 1], &[2], &[2, 9], &[3, 0xFF, 0xFE], &[4], &[4; 16], &[4; 18], &[5], &[5, 1, 1], &[6; 8], &[6; 9]] {
        let answer = folder.line().question(question).send().map(|a| (a.message, a.line.is_none()));
        check("nonsense is refused", matches!(answer, Ok((m, true)) if m == [Problem::BadQuestion as u8] || m == [Problem::NotFound as u8]));
    }
    let long = vec![3; 5000];
    check("a question that is too long is refused", folder.line().ask(&long).is_err());
    check("and the service goes on", folder.about().is_ok());

    // Links and files.
    let mut entries = Vec::new();
    let _ = folder.list(false, |e| { entries.push(e); entries.len() < 200 });
    for entry in &entries {
        let Ok((place, about)) = folder.open(&entry.name) else { continue };
        if about.kind == Kind::Link {
            check("a link can't be followed", place.read(0, 100).is_err() && place.list(false, |_| true).is_err() && place.open("x").is_err());
        }
        if about.kind == Kind::File {
            check("a file isn't a folder", place.open("..").is_err() && place.list(false, |_| true).is_err());
            check("nothing is behind its end", matches!(place.read(about.size, 100), Ok(b) if b.is_empty()) && matches!(place.read(u64::MAX, 100), Ok(b) if b.is_empty()));
        }
    }
    // As many as it can get.
    let mut many = Vec::new();
    while let Ok((place, _)) = folder.hand(rights::ALL) {
        many.push(place);
    }
    check("there is a limit to open files", many.len() < PER_ACCOUNT && refused(folder.hand(0).map(|_| ()), Problem::TooMany));
    many.clear();
    check("and closing them makes room", folder.hand(0).is_ok());

    // What the last run of this left with somebody else.
    if let Some(stash) = app.line("stash") {
        match stash.question(b"").send() {
            Ok(answer) => if !answer.message.is_empty() {
                let gone = answer.line.is_none() && answer.message == b"Closed";
                check("what an app passed on ends with it", gone);
                if gone {
                    say!(screen, "What I left behind last time is of no use now.");
                }
            },
            Err(_) => check("the stash answers", false),
        }
        if let Ok((copy, _)) = folder.hand(rights::ALL) {
            check("a line can be passed on", stash.question(b"").lend(copy.line()).send().is_ok());
        }
        // The same goes for a line to a service, such as the one that reads the disk.
        if let Some(notes) = app.line("notes") {
            check("so can one to a service", notes.ask(b"get 1").is_ok() && stash.question(b"").lend(&notes).send().is_ok());
        }
    }
    match wrong {
        0 => say!(screen, "{GOOD}I found no way out of the folder.{PLAIN}"),
        n => say!(screen, "{BAD}{n} checks failed.{PLAIN}"),
    }
}
