//! Shows what is in a folder. It can see names, sizes and dates, and open nothing.
#![no_std]
#![no_main]

use rt::alloc::{format, string::String, vec::Vec};
use rt::{files::{labels, shown, size, Entry, Kind, Place, Problem}, pages::Pages, say, text::{ACCENT, BAD, DIM, PLAIN}, App};
rt::app!(main);

/// What one container has room for, and how many bytes of names.
const MOST: usize = 5000;
const MOST_BYTES: usize = 1 << 20;

fn main(mut app: App) {
    let Some(screen) = app.screen else { return };
    let Some(folder) = app.line("names").map(Place::from) else { return say!(screen, "I wasn't given a folder.") };
    let mut entries: Vec<Entry> = Vec::new();
    let (mut bytes, mut cut) = (0, false);
    let result = folder.list(true, |entry| {
        bytes += entry.name.len();
        cut = entries.len() == MOST || bytes > MOST_BYTES;
        if !cut {
            entries.push(entry);
        }
        !cut
    });
    if let Err(trouble) = result {
        say!(screen, "{BAD}I can't see all of it: {}.{PLAIN}", trouble.meaning());
    }
    let left_out = result.unwrap_or(0);
    // Those that look the same are numbered in the folder's own order, as the shell does.
    let labels = labels(entries.iter().map(|e| e.name.as_str()));
    let mut all: Vec<(Entry, String)> = entries.into_iter().zip(labels).collect();
    // This keeps the order of those that look the same.
    all.sort_by_cached_key(|(e, _)| (e.kind != Kind::Folder, shown(&e.name).to_ascii_lowercase()));
    let count = |which: &[Kind]| all.iter().filter(|(e, _)| which.contains(&e.kind)).count();
    let some = |n: usize, what: &str| format!("{n} {what}{}", if n == 1 { "" } else { "s" });
    let too_long = |n: u64| format!("{BAD}{n} more {} too long for me to show.{PLAIN}", if n == 1 { "has a name that is" } else { "have names that are" });
    if all.is_empty() {
        if left_out > 0 {
            say!(screen, "{}", too_long(left_out));
        } else if result.is_ok() {
            say!(screen, "This folder is empty.");
        }
        return;
    }
    let mut pages = Pages::new(screen, app.keyboard);
    let mut counts = format!("{}, {}", some(count(&[Kind::Folder]), "folder"), some(count(&[Kind::File]), "file"));
    for (n, what) in [(count(&[Kind::Link]), "link"), (count(&[Kind::Other]), "special thing")] {
        if n > 0 {
            counts = format!("{counts}, {}", some(n, what));
        }
    }
    pages.line(&format!("{DIM}{counts}{}{PLAIN}", if cut { ". There are more, but I can't show them" } else { "" }));
    for (entry, label) in &all {
        let what = match (entry.kind, entry.about) {
            _ if entry.problem == Some(Problem::Damaged) => format!("{BAD}{:>10}{PLAIN}", "damaged"),
            _ if entry.problem == Some(Problem::TooLarge) => format!("{DIM}{:>10}{PLAIN}", "too large"),
            _ if entry.problem.is_some() => format!("{BAD}{:>10}{PLAIN}", "unreadable"),
            (Kind::Folder, _) => format!("{DIM}{:>10}{PLAIN}", "folder"),
            (Kind::Link, _) => format!("{DIM}{:>10}{PLAIN}", "link"),
            (Kind::File, Some(about)) => format!("{:>10}", size(about.size)),
            _ => format!("{DIM}{:>10}{PLAIN}", "special"),
        };
        if !pages.line(&format!("{what}  {}{label}{PLAIN}", if entry.kind == Kind::Folder { ACCENT } else { PLAIN })) {
            return;
        }
    }
    if left_out > 0 && !pages.line(&too_long(left_out)) {
        return;
    }
    let with = |problem| all.iter().filter(|(e, _)| e.problem == Some(problem)).count();
    let (damaged, large) = (with(Problem::Damaged), with(Problem::TooLarge));
    let other = all.iter().filter(|(e, _)| e.problem.is_some()).count() - damaged - large;
    for (n, what) in [(damaged, "can't be read, because the disk is damaged there"), (other, "can't be read at the moment, because the disk drive reported an error"),
                      (large, "can't be used by this version of Cairn, but nothing is wrong there")] {
        if n > 0 && !pages.line(&format!("{BAD}{n} of them {what}.{PLAIN}")) {
            return;
        }
    }
}
