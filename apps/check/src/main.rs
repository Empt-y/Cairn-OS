//! Reads everything in a folder, and shows a checksum for each file.
#![no_std]
#![no_main]

use rt::alloc::{format, string::String, vec::Vec};
use rt::{files::{reason, size, Kind, Place, Trouble}, say, text::{BAD, DIM, GOOD, PLAIN}, App, Screen};
rt::app!(main);

/// On a prepared disk, a folder can be in itself, and a file larger than any disk.
const DEEPEST: usize = 36;
const MOST_FOLDERS: usize = 10_000;
const LARGEST: u64 = 64 << 30;
const LONGEST_PATH: usize = 32 << 10;
/// This takes long enough that people wonder.
const LARGE: u64 = 1 << 30;

struct Check {
    screen: Screen,
    /// Where it is. Only one is kept, since names can be long.
    path: String,
    files: u64,
    folders: usize,
    bad: u64,
    /// Folders with a part that can't be read. Nobody knows what is in there.
    torn: u64,
    /// Folders, files and names that were left out.
    not_entered: u64,
    too_large: u64,
    unusable: u64,
}

fn main(mut app: App) {
    let Some(screen) = app.screen else { return };
    let Some(folder) = app.line("folder").map(Place::from) else { return say!(screen, "I wasn't given a folder.") };
    let mut check = Check { screen, path: String::new(), files: 0, folders: 0, bad: 0, torn: 0, not_entered: 0, too_large: 0, unusable: 0 };
    if let Err(trouble) = check.folder(&folder, 0) {
        return say!(screen, "{BAD}I had to stop: {}.{PLAIN}", trouble.meaning());
    }
    let Check { files, folders, bad, torn, not_entered, too_large, unusable, .. } = check;
    say!(screen, "\nI read {files} file{} in {folders} folder{}.", if files == 1 { "" } else { "s" }, if folders == 1 { "" } else { "s" });
    if torn > 0 {
        say!(screen, "{BAD}Part of {torn} folder{} can't be read, so I don't know what is missing there.{PLAIN}", if torn == 1 { "" } else { "s" });
    }
    if not_entered > 0 {
        say!(screen, "{BAD}There are more folders, or deeper ones, than I go into.{PLAIN}");
    }
    if too_large > 0 {
        say!(screen, "{BAD}{too_large} not read, because of {} size.{PLAIN}", if too_large == 1 { "its" } else { "their" });
    }
    if unusable > 0 {
        say!(screen, "{BAD}{unusable} not read, because Cairn can't use {}.{PLAIN}", if unusable == 1 { "the name" } else { "the names" });
    }
    match (bad, torn + not_entered + too_large + unusable) {
        (0, 0) => say!(screen, "{GOOD}All of it can be read.{PLAIN}"),
        (0, _) => say!(screen, "All that I read is fine."),
        (n, _) => say!(screen, "{BAD}{n} can't be read.{PLAIN} Nothing was changed."),
    }
}

/// Exactly one way to write each name, whatever is in it.
fn exact(name: &str) -> String {
    name.chars().map(|c| if c == '\\' || !(' '..='~').contains(&c) { format!("\\{{{:x}}}", c as u32) } else { c.into() }).collect()
}

impl Check {
    /// Only what makes it useless to go on is an error.
    fn folder(&mut self, folder: &Place, depth: usize) -> Result<(), Trouble> {
        self.folders += 1;
        let (mut after, mut lost, above) = (0, None, self.path.len());
        loop {
            let part = folder.part(after, false);
            let Some(part) = self.note(part)? else { break };
            self.unusable = self.unusable.saturating_add(part.left_out as u64);
            after = part.next;
            lost = reason(lost, part.lost);
            let names: Vec<_> = part.entries.into_iter().map(|e| (e.name, e.kind)).collect();
            for (name, kind) in names {
                self.path.push_str(&exact(&name));
                self.one(folder, &name, kind, depth)?;
                self.path.truncate(above);
            }
            if after == 0 {
                break;
            }
        }
        // Once for each folder, in however many places.
        if let Some(problem) = lost {
            self.torn += 1;
            say!(self.screen, "{BAD}part of this folder can't be read, so something may be missing:{PLAIN} {} {DIM}({}){PLAIN}", self.what(), problem.meaning());
        }
        Ok(())
    }
    /// Where it is, for people.
    fn what(&self) -> &str {
        if self.path.is_empty() { "the folder that you named" } else { &self.path }
    }
    fn one(&mut self, folder: &Place, name: &str, kind: Kind, depth: usize) -> Result<(), Trouble> {
        let screen = self.screen;
        let opened = folder.open(name);
        let Some((place, about)) = self.note(opened)? else { return Ok(()) };
        match kind {
            Kind::Folder => {
                self.path.push('/');
                say!(screen, "{DIM}{:>16} {:>10} {}{PLAIN} {}", "folder", "-", about.changed, self.path);
                if depth == DEEPEST || self.path.len() > LONGEST_PATH || self.folders >= MOST_FOLDERS {
                    self.not_entered += 1;
                } else {
                    self.folder(&place, depth + 1)?;
                }
            }
            Kind::File if about.size > LARGEST => {
                self.too_large += 1;
                say!(screen, "{BAD}{} is too much to read:{PLAIN} {}", size(about.size), self.path);
            }
            Kind::File => {
                if about.size >= LARGE {
                    say!(screen, "{DIM}Reading {} of {}{PLAIN}", size(about.size), self.path);
                }
                let read = sum(&place);
                let Some((sum, length)) = self.note(read)? else { return Ok(()) };
                self.files += 1;
                if length == about.size {
                    say!(screen, "{DIM}{sum:016x} {length:>10} {}{PLAIN} {}", about.changed, self.path);
                } else {
                    self.bad += 1;
                    say!(screen, "{BAD}has another length than it says:{PLAIN} {}", self.path);
                }
            }
            Kind::Link => {
                let target = place.about();
                let Some((about, target)) = self.note(target)? else { return Ok(()) };
                say!(screen, "{DIM}{:>16} {:>10} {}{PLAIN} {} -> {}", "link", "-", about.changed, self.path, exact(&target));
            }
            Kind::Other => say!(screen, "{DIM}{:>16} {:>10} {}{PLAIN} {}", "special", "-", about.changed, self.path),
        }
        Ok(())
    }
    fn note<T>(&mut self, result: Result<T, Trouble>) -> Result<Option<T>, Trouble> {
        match result {
            Ok(value) => Ok(Some(value)),
            Err(Trouble::Problem(problem)) => {
                self.bad += 1;
                say!(self.screen, "{BAD}can't be read:{PLAIN} {} {DIM}({}){PLAIN}", self.what(), problem.meaning());
                Ok(None)
            }
            Err(trouble) => Err(trouble),
        }
    }
}

/// FNV-1a over all of it, which finds mistakes but not forgeries, and the length.
fn sum(file: &Place) -> Result<(u64, u64), Trouble> {
    let (mut sum, mut at) = (0xCBF2_9CE4_8422_2325u64, 0u64);
    loop {
        let piece = file.read(at, usize::MAX)?;
        if piece.is_empty() {
            return Ok((sum, at));
        }
        for b in &piece {
            sum = (sum ^ *b as u64).wrapping_mul(0x100_0000_01B3);
        }
        at += piece.len() as u64;
    }
}
