//! Finds the file or folder that you name, and hands an app a line to it, or to its name, and to nothing else.
use super::*;
use files::{may_make, Kind, LONGEST_SHOWN};

/// What is at the end of a path. No place means the top.
struct Target {
    place: Option<Place>,
    kind: Kind,
    target: String,
    /// Another one may look the same, because part of the folder can't be read.
    unsure: Option<Problem>,
    /// The folder that it is in. None means the top.
    folder: Option<Place>,
    /// Nothing has this name there, but something new can get it.
    new: Option<New>,
    /// What it is called there, which isn't always what was typed.
    name: String,
}
struct New {
    name: String,
    /// Why it may not be what was meant, for the middle of a sentence.
    but: String,
}

/// What an app was given: a line to what was named, and perhaps another for making new files
/// in the same folder.
pub struct Given {
    pub place: Place,
    pub beside: Option<Place>,
}

/// After so many answers about one folder, people get to know what takes so long.
const MANY: u64 = 1000;

impl Shell {
    /// `makes` is whether the app gets a line for new files too. None if there is nothing to hand over. Whoever typed it knows why by then.
    pub fn hand_over(&mut self, app: &str, takes: Takes, makes: bool, typed: &str, apps: &[Available], handed: &mut Vec<Handed>) -> Option<Given> {
        let screen = self.screen;
        let whole = matches!(takes, Takes::File | Takes::Change | Takes::Folder);
        let one = matches!(takes, Takes::File | Takes::Change);
        let what = if one { "file" } else if takes.is_name() && takes != Takes::NewFolder { "file or folder" } else { "folder" };
        let quoted = typed.strip_prefix('"').and_then(|rest| rest.strip_suffix('"'));
        let path = match parts(quoted.unwrap_or(typed)) {
            Ok(path) => path,
            Err(why) => return none(say!(screen, "{why}")),
        };
        if takes == Takes::NewFolder && path.is_empty() {
            return none(say!(screen, "Say what the folder is to be called, such as {ACCENT}{app} Photos/Summer{PLAIN}"));
        }
        if takes.is_name() && path.is_empty() {
            return none(say!(screen, "Say which {what}, such as {ACCENT}{app} Photos/cat.jpg{PLAIN}. {ACCENT}files{PLAIN} shows what there is."));
        }
        // Naming nothing isn't naming everything.
        if typed.is_empty() && whole {
            say!(screen, "Say which {what}, such as {ACCENT}{app} Photos{}{PLAIN}. {ACCENT}files{PLAIN} shows what there is.", if one { "/cat.jpg" } else { "" });
            return none(if takes == Takes::Folder { say!(screen, "For the whole disk: {ACCENT}{app} /{PLAIN}") });
        }
        if path.is_empty() && takes == Takes::Folder && !self.confirm(&format!("{app} wants to {ALL_FILES}. Allow it?")) {
            return None;
        }
        // A service can end at any moment. Then everything starts once more.
        let mut again = true;
        loop {
            let found = self.files(takes, apps).and_then(|top| {
                let Some(top) = top else { return Ok(None) };
                // Quotes aren't needed, since all that was typed is one path, and they can be part
                // of a name. What is shown with them is meant first.
                let first = typed.split('/').next().unwrap_or("");
                let with_them = if quoted.is_some() && !path.is_empty() { Some(look(&screen, &top, first)?) } else { None };
                let as_it_is = with_them.as_ref().is_some_and(|l| matches!(l.found, Found::One(_) | Found::Several(_)));
                let path = if as_it_is { parts(typed).unwrap_or_default() } else { path.clone() };
                let mut found = find(&screen, &top, &path, match takes {
                    Takes::Change => Some("file"),
                    Takes::NewFolder => Some("folder"),
                    _ => None,
                })?;
                // It may be there with them, in the part that can't be read.
                if let (Some(found), Some(l), false) = (&mut found, with_them, as_it_is) {
                    found.unsure = reason(found.unsure, l.lost);
                }
                Ok(Some((top, found)))
            });
            let (top, found) = match found {
                Ok(Some((top, Some(found)))) => (top, found),
                Ok(_) => return None,
                Err(Trouble::Gone) if again => {
                    again = false;
                    continue;
                }
                Err(Trouble::Interrupted) => return none(say!(screen, "I stopped looking. {}", self.start_afresh())),
                Err(Trouble::Slow) => return none(say!(screen, "{BAD}I can't look for it: {}.{PLAIN} {}", why(Trouble::Slow), self.start_afresh())),
                Err(trouble) => return none(say!(screen, "{BAD}I can't look for it: {}.{PLAIN}", why(trouble))),
            };
            let name = typed;
            if takes == Takes::NewFolder && found.new.is_none() {
                return none(say!(screen, "There is something called {name} already. {ACCENT}about {name}{PLAIN} says what it is."));
            }
            if let Some(problem) = found.unsure {
                if !self.confirm(&format!("{BAD}Part of the folder can't be read, so there may be others that look like {name}: {}.{PLAIN} Take the one that I found?", problem.meaning())) {
                    return None;
                }
            }
            if let Some(New { name: new, but }) = found.new.as_ref().filter(|new| !new.but.is_empty()) {
                if !self.confirm(&format!("There is no {name}, {but}. Make a new {} called {ACCENT}{new}{PLAIN}?", if one { "file" } else { "folder" })) {
                    return None;
                }
            }
            match (takes, found.kind) {
                _ if found.new.is_some() => {}
                (Takes::About | Takes::Rename | Takes::Delete, _) | (Takes::File | Takes::Change, Kind::File) | (Takes::Folder | Takes::Names, Kind::Folder) => {}
                (_, Kind::Folder) => return none(say!(screen, "{name} is a folder. To see what is in it: {ACCENT}files {name}{PLAIN}")),
                (_, Kind::File) => return none(say!(screen, "{name} is a file, not a folder. To see what it is: {ACCENT}about {name}{PLAIN}")),
                (_, Kind::Link) => return none(say!(screen, "{name} is a link, and Cairn doesn't follow links. It leads to {}", clean(&found.target))),
                (_, Kind::Other) => return none(say!(screen, "{name} is something that Cairn has no use for.")),
            }
            let folder = found.folder.as_ref().unwrap_or(&top);
            if takes == Takes::Delete && !self.may_delete(name, &found) {
                return None;
            }
            let given = match &found.new {
                // The line is to a name, and not to what has it.
                _ if takes.is_name() => folder.name(found.new.as_ref().map_or(&found.name, |new| &new.name), takes.rights()),
                Some(new) => folder.new_file(&new.name),
                None => found.place.as_ref().unwrap_or(&top).hand(takes.rights()),
            };
            return match given {
                Ok((place, number)) => {
                    let service = self.services.iter().find(|s| s.offers == "files").map_or(0, |s| s.id);
                    handed.push(Handed { service, number, tried: 0 });
                    // Without this one, it can still change the file.
                    let beside = if makes { folder.hand(files::rights::MAKE).ok() } else { None };
                    let beside = beside.map(|(beside, number)| {
                        handed.push(Handed { service, number, tried: 0 });
                        beside
                    });
                    Some(Given { place, beside })
                }
                Err(Trouble::Gone) if again => {
                    again = false;
                    continue;
                }
                Err(trouble) => none(say!(screen, "{BAD}I can't open it: {}.{PLAIN}", why(trouble))),
            };
        }
    }

    /// The question comes from here and not from the app, which could do without it.
    fn may_delete(&self, name: &str, found: &Target) -> bool {
        let screen = self.screen;
        let more = match found.kind {
            Kind::Folder => {
                let part = found.place.as_ref().and_then(|folder| folder.part(0, false).ok());
                if part.as_ref().is_some_and(|part| !part.entries.is_empty() || part.left_out > 0) {
                    say!(screen, "There is something in {name}, and only an empty folder can be deleted. To see what it is: {ACCENT}files {name}{PLAIN}");
                    return false;
                }
                // If it can't all be read, nobody knows. It isn't deleted then, whatever the answer is.
                if part.is_some_and(|part| part.next == 0 && part.lost.is_none()) { " It is an empty folder." } else { " It is a folder." }
            }
            Kind::Link => " It is a link, and what it leads to stays.",
            _ => "",
        };
        self.confirm(&format!("Delete {ACCENT}{name}{PLAIN}?{more} It can't be brought back."))
    }

    /// A line to all files, which stays here. None if there are none, which has been said.
    fn files(&mut self, takes: Takes, apps: &[Available]) -> Result<Option<Place>, Trouble> {
        let (screen, mut starts, mut patience) = (self.screen, 0, 1000);
        loop {
            let Some(i) = self.services.iter().position(|s| s.offers == "files") else {
                let app = apps.iter().find(|a| a.offers.as_deref() == Some("files")).ok_or(Trouble::Gone)?;
                starts += 1;
                if starts > 2 {
                    return Err(Trouble::Gone);
                }
                self.told = State::Fine;
                self.start_service(app, apps)?;
                continue;
            };
            match self.services[i].running.question(b"line").limit(patience).send() {
                Ok(answer) if answer.message.is_empty() => return Err(Trouble::Problem(Problem::TooMany)),
                Ok(answer) => {
                    let state = State::parse(&answer.message);
                    if !state.usable() {
                        say!(screen, "{}", state.meaning());
                        // Look again next time: it may be another disk by then.
                        self.end_service("files");
                        self.end_service("tree");
                        if matches!(state, State::NoDrive(_)) {
                            self.end_service("disk");
                        }
                        return Ok(None);
                    }
                    if takes == Takes::Names || state != self.told {
                        let meaning = state.meaning();
                        if !meaning.is_empty() {
                            say!(screen, "{DIM}{meaning}{PLAIN}");
                        }
                        if state == State::Unread {
                            say!(screen, "{DIM}It may have been for a moment only. To try again: {ACCENT}stop {}{PLAIN}", self.reader());
                        }
                    }
                    self.told = state;
                    self.services[i].ready = true;
                    return answer.line.map(|line| Some(line.into())).ok_or(Trouble::NoRoom);
                }
                Err(Error::TimedOut) => {
                    let what = if self.services[i].ready { "Your files are busy, so this takes a moment" } else { "I'm getting your files ready" };
                    say!(screen, "{DIM}{what}. Ctrl+C stops waiting.{PLAIN}");
                    patience = 0; // as long as it takes
                }
                Err(Error::Interrupted) if self.services[i].ready => return Err(Trouble::Interrupted),
                Err(Error::Interrupted) => {
                    say!(screen, "It goes on in the background. To give up: {ACCENT}stop {}{PLAIN}", self.reader());
                    return Ok(None);
                }
                Err(Error::Closed) => self.has_ended(i),
                // It is still there, and other apps use it.
                Err(error) => return Err(error.into()),
            }
        }
    }
    /// The name of the service that reads the disk. Without it, the desk ends too.
    fn reader(&self) -> &str {
        self.services.iter().find(|s| s.offers == "tree").map_or("desk", |s| &s.name)
    }
    /// The way out if it never answers again: whatever runs that is nearest to the disk.
    pub fn start_afresh(&self) -> String {
        let nearest = ["tree", "files", "disk"].into_iter().find_map(|offers| self.services.iter().find(|s| s.offers == offers));
        nearest.map_or(String::new(), |s| format!("If your files stay stuck: {ACCENT}stop {}{PLAIN}", s.name))
    }
}
/// The names in a path, which always starts at the top.
fn parts(path: &str) -> Result<Vec<&str>, &'static str> {
    let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    if parts.iter().any(|part| matches!(*part, "." | "..")) {
        return Err("Say the whole path from the top, such as Photos/cat.jpg.");
    }
    Ok(parts)
}

struct Looked {
    found: Found,
    /// Part of the folder can't be read, for this reason. So it may be something else.
    lost: Option<Problem>,
    /// So many have names that can't be used, and it may be one of them.
    left_out: u64,
}

fn look(screen: &Screen, folder: &Place, typed: &str) -> Result<Looked, Trouble> {
    let (mut finder, mut lost, mut left_out, mut after) = (Finder::new(typed), None, 0u64, 0);
    for answers in 1u64.. {
        let part = folder.part(after, false)?;
        part.entries.iter().for_each(|entry| finder.look(&entry.name));
        lost = reason(lost, part.lost);
        left_out = left_out.saturating_add(part.left_out as u64);
        after = part.next;
        if after == 0 {
            break;
        }
        if answers == MANY {
            say!(screen, "{DIM}There is very much in that folder, so I'm still looking for {typed}. Ctrl+C stops it.{PLAIN}");
        }
    }
    Ok(Looked { found: finder.done(), lost, left_out })
}

/// Follow a path from the top. Whatever goes wrong with a name is said here. With `or_new`, the last
/// one may be missing, and that is what would be made.
fn find(screen: &Screen, top: &Place, path: &[&str], or_new: Option<&str>) -> Result<Option<Target>, Trouble> {
    let (mut place, mut before_it): (Option<Place>, Option<Place>) = (None, None);
    let mut kind = Kind::Folder;
    let (mut so_far, mut unsure, mut last) = (String::new(), None, String::new());
    for (i, typed) in path.iter().enumerate() {
        // What to type is always the whole path.
        let up_to = if so_far.is_empty() { String::new() } else { format!("{so_far}/") };
        let before = if so_far.is_empty() { "at the top".into() } else { format!("in {so_far}") };
        match kind {
            Kind::Folder => {}
            Kind::Link => return Ok(none(say!(screen, "{so_far} is a link, and Cairn doesn't follow links."))),
            _ => return Ok(none(say!(screen, "{so_far} isn't a folder, so there is nothing in it."))),
        }
        let folder = place.as_ref().unwrap_or(top);
        let Looked { found, lost, left_out } = look(screen, folder, typed)?;
        let or = match left_out {
            0 => String::new(),
            1 => " One thing there has a name that Cairn can't use, so it may be that.".into(),
            n => format!(" {n} things there have names that Cairn can't use, so it may be one of them."),
        };
        let name = match found {
            Found::One(name) => name,
            Found::None(_) if let Some(problem) = lost => return Ok(none(say!(screen, "{BAD}I can't find {typed} {before}, but part of that folder can't be read: {}.{PLAIN}", problem.meaning()))),
            Found::Several(n) => return Ok(none(say!(screen, "{n} things {before} look like {typed}. Say which: {ACCENT}{up_to}{typed}  #1{PLAIN} to {ACCENT}{up_to}{typed}  #{n}{PLAIN}"))),
            // A `\` is taken for a `/` that was meant, below.
            Found::None(guess) if let Some(what) = or_new.filter(|_| i + 1 == path.len() && !typed.contains('\\')) => {
                if !may_make(typed) {
                    return Ok(none(say!(screen, "There is no {typed} {before}, and a new {what} can't have that name. It can have up to {LONGEST_SHOWN} plain letters, digits and signs, but none of {ACCENT}? / \\ \"{PLAIN}{or}")));
                }
                let but = match (guess, left_out) {
                    (Some(guess), _) => format!("but there is {ACCENT}{up_to}{guess}{PLAIN}"),
                    (None, 0) => String::new(),
                    (None, _) => "but something there has a name that Cairn can't use".into(),
                };
                let new = Some(New { name: (*typed).into(), but });
                return Ok(Some(Target { place: None, kind: if what == "file" { Kind::File } else { Kind::Folder }, target: String::new(), unsure: None, folder: place, new, name: String::new() }));
            }
            Found::None(Some(guess)) => return Ok(none(say!(screen, "There is no {typed} {before}. Did you mean {ACCENT}{up_to}{guess}{PLAIN}?{or}"))),
            // As people know it from elsewhere.
            Found::None(None) if typed.contains('\\') => return Ok(none(say!(screen, "There is no {typed} {before}. Did you mean {ACCENT}{up_to}{}{PLAIN}?{or}", typed.replace('\\', "/")))),
            Found::None(None) if typed.starts_with('\'') => return Ok(none(say!(screen, "There is no {typed} {before}. Names don't need quotes, but these work: {ACCENT}\"{PLAIN}{or}"))),
            Found::None(None) => return Ok(none(say!(screen, "There is no {typed} {before}.{or}"))),
        };
        if lost.is_some() && !is_certain(&name, typed) {
            unsure = lost;
        }
        let (next, about) = match folder.open(&name) {
            Err(Trouble::Problem(problem)) => return Ok(none(say!(screen, "{BAD}I can't open {}: {}.{PLAIN}", shown(&name), problem.meaning()))),
            other => other?,
        };
        before_it = place.replace(next);
        last = name;
        kind = about.kind;
        so_far = if so_far.is_empty() { (*typed).into() } else { format!("{so_far}/{typed}") };
    }
    let target = match &place {
        Some(link) if kind == Kind::Link => link.about()?.1,
        _ => String::new(),
    };
    Ok(Some(Target { place, kind, target, unsure, folder: before_it, new: None, name: last }))
}
