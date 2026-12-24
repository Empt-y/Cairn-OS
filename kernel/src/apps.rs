//! The apps that come with the system. Until there is a disk driver, they are
//! built into the kernel's file.
use abi::Kind;

pub struct App { pub name: &'static str, pub about: &'static str, pub wants: &'static [Kind],
                 /// The service it runs for other apps, and those it would like to use, which are also
                 /// the names that it gets its lines by.
                 pub offers: &'static str, pub uses: &'static [&'static str],
                 /// The most memory it can have.
                 pub megabytes: usize, pub file: &'static [u8] }

macro_rules! app {
    ($name:literal, $about:literal, [$($want:ident),*]) => { app!($name, $about, [$($want),*], "", []) };
    ($name:literal, $about:literal, [$($want:ident),*], $offers:literal, [$($uses:literal),*]) => {
        App {
            name: $name,
            about: $about,
            wants: &[$(Kind::$want),*],
            offers: $offers,
            uses: &[$($uses),*],
            megabytes: 4,
            file: include_bytes!(concat!("../../target/x86_64-unknown-none/release/", $name)),
        }
    };
}
pub const SHELL: App = app!("shell", "The command prompt", [Screen, Keyboard, Clock, Launcher, Monitor, Power]);
const FAMILY: App = app!("family", "", [Screen]);
pub const APPS: &[App] = &[
    app!("hello", "Says hello and shows what its container holds", [Screen]),
    app!("clock", "Shows the date and time", [Screen, Clock]),
    app!("guess", "A number guessing game", [Screen, Keyboard]),
    app!("note", "Keeps notes: note buy milk, note, note remove 1", [Screen], "", ["notes"]),
    app!("notebook", "Remembers notes for other apps", [], "notes", []),
    app!("drive", "Shows what is on the disk drive", [Screen], "", ["disk"]),
    app!("disk", "Reads the disk drive for other apps", [Disk], "disk", []),
    app!("busy", "Uses all the processor time it can get", [Screen]),
    app!("breakout", "Tries to escape its container", [Screen], "", ["notes"]),
    app!("rogue", "A disk driver that turns on the system", [Screen, Disk]),
    app!("family", "Runs apps that cheat each other, to check that they can't", [Screen, Launcher]),
    App { name: "cousin", about: "One of those, for family to start", uses: &["left", "right"], ..FAMILY },
    app!("pest", "Misuses a service, to check that it copes", [Screen], "", ["notes"]),
];
