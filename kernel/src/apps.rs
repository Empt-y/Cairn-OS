//! The apps that come with the system. Until there is a disk driver, they are
//! built into the kernel's file.
use abi::Kind;

pub struct App { pub name: &'static str, pub about: &'static str, pub wants: &'static [Kind],
                 /// The service it runs for other apps, and those it would like to use, which are also
                 /// the names that it gets its lines by.
                 pub offers: &'static str, pub uses: &'static [&'static str],
                 /// What it takes of your files, which you name when you start it. It is also the
                 /// name that it gets the line by. See `filing::Takes`.
                 /// With "beside" among what it uses, it may also make new files in the same folder.
                 pub takes: &'static str,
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
            takes: "",
            megabytes: 4,
            file: include_bytes!(concat!("../../target/x86_64-unknown-none/release/", $name)),
        }
    };
}
pub const SHELL: App = app!("shell", "The command prompt", [Screen, Keyboard, Clock, Launcher, Monitor, Power]);
/// Not in the list below, since nobody but the kernel can start it.
pub const KEYBOARDS: App = App { megabytes: 8, ..app!("keyboard", "Reads the keyboards on a USB controller", [Screen, Usb]) };
const FAMILY: App = app!("family", "", [Screen]);
/// Each of the three gets a line to one name, and that is good for one thing only.
const NAMING: App = app!("naming", "", [Screen, Keyboard]);
const SNOOP: App = app!("snoop", "Is given a folder, and tries to get at other files", [Screen], "", ["files", "tree", "notes", "stash"]);
/// Who has the files. LCHFS is a project of its own, which build.sh adds if it is told where it is.
#[cfg(feature = "lchfs")]
const FILES: App = App { megabytes: 96, ..app!("library", "Reads and saves files for other apps", [Clock], "tree", ["disk"]) };
#[cfg(not(feature = "lchfs"))]
const FILES: App = App { megabytes: 16, ..app!("samples", "Has a few files to try things with", [], "tree", []) };
pub const APPS: &[App] = &[
    app!("hello", "Says hello and shows what its container holds", [Screen]),
    app!("clock", "Shows the date and time", [Screen, Clock]),
    app!("guess", "A number guessing game", [Screen, Keyboard]),
    App { takes: "names", ..app!("files", "Shows what is in a folder: files Photos", [Screen, Keyboard]) },
    App { takes: "file", ..app!("show", "Shows a text: show Letters/hello.txt", [Screen, Keyboard]) },
    App { takes: "change", ..app!("edit", "Changes a text or makes a new one: edit Letters/hello.txt, or alone to practise", [Screen, Keyboard], "", ["beside"]) },
    App { name: "newfolder", about: "Makes a folder: newfolder Photos/Summer", takes: "newfolder", ..NAMING },
    App { name: "rename", about: "Gives a file or folder another name: rename Photos/cat.jpg", takes: "rename", ..NAMING },
    App { name: "delete", about: "Deletes a file or an empty folder: delete Photos/cat.jpg", takes: "delete", ..NAMING },
    App { takes: "about", ..app!("about", "Says what a file is, how large, and how old", [Screen]) },
    App { takes: "folder", ..app!("check", "Reads everything in a folder, to see that it can be read", [Screen]) },
    FILES,
    app!("desk", "Lets apps have the files that you name, and no others", [], "files", ["tree"]),
    app!("note", "Keeps notes: note buy milk, note, note remove 1", [Screen], "", ["notes"]),
    app!("notebook", "Remembers notes for other apps", [], "notes", []),
    app!("drive", "Shows what is on the disk drive", [Screen], "", ["disk"]),
    app!("disk", "Reads and writes the disk drive for other apps", [Disk], "disk", []),
    app!("busy", "Uses all the processor time it can get", [Screen]),
    app!("breakout", "Tries to escape its container", [Screen], "", ["notes"]),
    app!("rogue", "A disk driver that turns on the system", [Screen, Disk]),
    app!("family", "Runs apps that cheat each other, to check that they can't", [Screen, Launcher]),
    App { name: "cousin", about: "One of those, for family to start", uses: &["left", "right"], ..FAMILY },
    App { takes: "folder", ..SNOOP },
    App { name: "snoop-names", about: "The same with only the names in a folder", takes: "names", uses: &[], ..SNOOP },
    App { name: "snoop-file", about: "The same with only one file", takes: "file", uses: &[], ..SNOOP },
    App { name: "snoop-change", about: "The same with one file that it may change", takes: "change", uses: &["beside"], ..SNOOP },
    App { name: "snoop-newfolder", about: "The same with only the name of a new folder", takes: "newfolder", uses: &[], ..SNOOP },
    App { name: "snoop-rename", about: "The same with only the right to rename something", takes: "rename", uses: &[], ..SNOOP },
    App { name: "snoop-delete", about: "The same with only the right to delete something", takes: "delete", uses: &[], ..SNOOP },
    App { name: "snoop-about", about: "The same with only the size and date of something", takes: "about", uses: &[], ..SNOOP },
    app!("fence", "Keeps what snoop passes on, to check that it is of no use", [], "stash", ["tree"]),
    app!("pest", "Misuses a service, to check that it copes", [Screen], "", ["notes"]),
];
