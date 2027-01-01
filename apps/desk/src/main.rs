//! Lets apps have the files that you name, and nothing else. All that apps say about files comes
//! here, and who may do what is decided here, by `permits`. It has a line to whoever reads the
//! disk, and that one never hears from an app, or which one asked.
#![no_std]
#![no_main]

use rt::{files, App};
rt::app!(main);

fn main(mut app: App) {
    if let Some(tree) = app.line("tree") {
        // The shell counts the services that it starts, and remembers how earlier saves ended.
        let (birth, mark) = app.argument.split_once(' ').unwrap_or_default();
        let mark = mark.parse().ok().and_then(files::mark_from_code).unwrap_or(files::Mark::Doubt);
        files::serve(&tree, birth.parse().unwrap_or(0), mark);
    }
}
