//! Makes a folder, renames or deletes. It gets a line to one name in one folder, which is good for one
//! of these only, and can see nothing of what is there. It is three apps in the list, one for each.
#![no_std]
#![no_main]

use rt::alloc::{format, string::String};
use rt::files::{clean, client::Outcome, may_make, Place, Problem, Reason, Row, Takes, Trouble, LONGEST_SHOWN};
use rt::{ask, say, text::{ACCENT, BAD, GOOD, PLAIN}, App, Keyboard, Screen};
rt::app!(main);

fn main(mut app: App) {
    let Some(screen) = app.screen else { return };
    let mut line = |takes: Takes| app.line(takes.name()).map(Place::from);
    let (folder, old, doomed) = (line(Takes::NewFolder), line(Takes::Rename), line(Takes::Delete));
    let name = clean(app.argument.trim_matches('"'));
    if let Some(place) = folder {
        match result(place.make_folder()) {
            Ok(()) => say!(screen, "{GOOD}The folder {name} is there now.{PLAIN}"),
            Err(why) => say!(screen, "{BAD}{}{PLAIN}", why.sentence("The folder wasn't made")),
        }
    } else if let Some(place) = old {
        match app.keyboard {
            Some(keyboard) => rename(&screen, &keyboard, &place, &name),
            None => say!(screen, "I need the keyboard for that."),
        }
    } else if let Some(place) = doomed {
        match result(place.remove()) {
            Ok(()) => say!(screen, "{GOOD}{name} is deleted.{PLAIN}"),
            Err(why) => say!(screen, "{BAD}{}{PLAIN}", why.sentence("It wasn't deleted")),
        }
    } else {
        say!(screen, "I wasn't given anything to work on.");
    }
}

/// Ask for a name until one can be had. Enter alone gives up.
fn rename(screen: &Screen, keyboard: &Keyboard, place: &Place, name: &str) {
    let old = name.trim_end_matches('/').rsplit('/').next().unwrap_or(name);
    say!(screen, "{old} gets another name, in the same folder. Up shows the old one, and Enter alone changes nothing.");
    loop {
        ask!(screen, "New name: {ACCENT}");
        let typed = keyboard.line(screen, &[String::from(old)]);
        ask!(screen, "{PLAIN}");
        let Ok(typed) = typed else { return };
        let to = typed.trim();
        if to.is_empty() || to == old {
            return say!(screen, "Nothing was changed.");
        }
        if to.contains('/') {
            say!(screen, "I can't move things to another folder, so a name can't have a {ACCENT}/{PLAIN} in it.");
            continue;
        }
        if !may_make(to) {
            say!(screen, "It can't have that name. A name can have up to {LONGEST_SHOWN} plain letters, digits and signs, but none of {ACCENT}? / \\ \"{PLAIN}");
            continue;
        }
        match result(place.rename(to)) {
            Ok(()) => return say!(screen, "{GOOD}It is called {to} now.{PLAIN}"),
            Err(NotDone::Taken) => say!(screen, "Something there is called {to} already, and I don't replace anything."),
            Err(why) => return say!(screen, "{BAD}{}{PLAIN}", why.sentence("It still has its old name")),
        }
    }
}

enum NotDone {
    Taken,
    /// Nothing has changed, for this reason.
    Because(&'static str),
    /// Nobody can say whether it was done.
    Unsure,
}
impl NotDone {
    fn sentence(self, otherwise: &str) -> String {
        match self {
            NotDone::Taken => format!("{otherwise}: {}.", Problem::Exists.meaning()),
            NotDone::Because(why) => format!("{otherwise}: {why}."),
            NotDone::Unsure => "It is not certain that this was done. Look again after Cairn has started again.".into(),
        }
    }
}
/// Only an answer that it is done counts as that.
fn result(outcome: Outcome<Trouble>) -> Result<(), NotDone> {
    Err(match outcome {
        Outcome::Told(Row::Saved(_)) => return Ok(()),
        Outcome::NotSaved(Trouble::Problem(Problem::Exists)) => NotDone::Taken,
        Outcome::NotSaved(trouble) => NotDone::Because(trouble.meaning()),
        Outcome::Told(Row::NotSaved(Reason::NoSpace)) => NotDone::Because(Problem::NoRoom.meaning()),
        Outcome::Told(Row::NotSaved(Reason::Changed)) => NotDone::Because("something else was changed there meanwhile"),
        Outcome::Told(Row::NotSaved(_)) => NotDone::Because("it didn't get that far. You can try again"),
        Outcome::Told(_) | Outcome::Unknown(_) => NotDone::Unsure,
    })
}
