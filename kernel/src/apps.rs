//! The apps that come with the system. Until there is a disk driver, they are
//! built into the kernel's file.
use abi::Kind;

pub struct App { pub name: &'static str, pub about: &'static str, pub wants: &'static [Kind], pub file: &'static [u8] }

macro_rules! app {
    ($name:literal, $about:literal, [$($want:ident),*]) => {
        App {
            name: $name,
            about: $about,
            wants: &[$(Kind::$want),*],
            file: include_bytes!(concat!("../../target/x86_64-unknown-none/release/", $name)),
        }
    };
}
pub const SHELL: App = app!("shell", "The command prompt", [Screen, Keyboard, Clock, Launcher, Monitor, Power]);
pub const APPS: &[App] = &[
    app!("hello", "Says hello and shows what its container holds", [Screen]),
    app!("clock", "Shows the date and time", [Screen, Clock]),
    app!("guess", "A number guessing game", [Screen, Keyboard]),
    app!("busy", "Uses all the processor time it can get", [Screen]),
    app!("breakout", "Tries to escape its container", [Screen]),
];
