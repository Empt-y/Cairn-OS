//! Says what a file or folder is. It can neither read it nor see what is in it.
#![no_std]
#![no_main]

use rt::{files::{clean, date, size, Kind, Place}, say, text::{BAD, PLAIN}, App};
rt::app!(main);

fn main(mut app: App) {
    let Some(screen) = app.screen else { return };
    let Some(place) = app.line("about").map(Place::from) else { return say!(screen, "I wasn't given anything to look at.") };
    let (about, target) = match place.about() {
        Ok(found) => found,
        Err(trouble) => return say!(screen, "{BAD}I can't look at it: {}.{PLAIN}", trouble.meaning()),
    };
    match about.kind {
        Kind::File => say!(screen, "  A file of {}{}", size(about.size), if about.size >= 1000 { rt::alloc::format!(" ({} bytes)", about.size) } else { "".into() }),
        Kind::Folder => say!(screen, "  A folder"),
        Kind::Link => say!(screen, "  A link, which Cairn doesn't follow. It leads to {}", clean(&target)),
        Kind::Other => say!(screen, "  Something that Cairn has no use for"),
    }
    say!(screen, "  Changed on {}, Greenwich time", date(about.changed));
}
