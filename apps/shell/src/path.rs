//! Finds the file or folder that you name, and hands an app a line to it, and to nothing else.
use super::*;
use files::Kind;

/// What is at the end of a path. No place means the top.
struct Target { place: Option<Place>, kind: Kind, target: String }

impl Shell {
    /// None if there is nothing to hand over. Whoever typed it knows why by then.
    pub fn hand_over(&mut self, app: &str, takes: Takes, typed: &str, apps: &[Available], handed: &mut Vec<Handed>) -> Option<Place> {
        let screen = self.screen;
        let whole = matches!(takes, Takes::File | Takes::Folder);
        let what = if takes == Takes::File { "file" } else { "folder" };
        let quoted = typed.strip_prefix('"').and_then(|rest| rest.strip_suffix('"'));
        let path = match parts(quoted.unwrap_or(typed)) {
            Ok(path) => path,
            Err(why) => return none(say!(screen, "{why}")),
        };
        // Naming nothing isn't naming everything.
        if typed.is_empty() && whole {
            say!(screen, "Say which {what}, such as {ACCENT}{app} Photos{}{PLAIN}. {ACCENT}files{PLAIN} shows what there is.", if takes == Takes::File { "/cat.jpg" } else { "" });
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
                let as_it_is = quoted.is_some() && !path.is_empty() && matches!(look(&top, first)?, Found::One(_) | Found::Several(_));
                let path = if as_it_is { parts(typed).unwrap_or_default() } else { path.clone() };
                let found = find(&screen, &top, &path)?;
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
            match (takes, found.kind) {
                (Takes::About, _) | (Takes::File, Kind::File) | (Takes::Folder | Takes::Names, Kind::Folder) => {}
                (_, Kind::Folder) => return none(say!(screen, "{name} is a folder. To see what is in it: {ACCENT}files {name}{PLAIN}")),
                (_, Kind::File) => return none(say!(screen, "{name} is a file, not a folder. To see what it is: {ACCENT}about {name}{PLAIN}")),
                (_, Kind::Link) => return none(say!(screen, "{name} is a link, and Cairn doesn't follow links. It leads to {}", clean(&found.target))),
                (_, Kind::Other) => return none(say!(screen, "{name} is something that Cairn has no use for.")),
            }
            return match found.place.as_ref().unwrap_or(&top).hand(takes.rights()) {
                Ok((place, number)) => {
                    let service = self.services.iter().find(|s| s.offers == "files").map_or(0, |s| s.id);
                    handed.push(Handed { service, number, tried: 0 });
                    Some(place)
                }
                Err(Trouble::Gone) if again => {
                    again = false;
                    continue;
                }
                Err(trouble) => none(say!(screen, "{BAD}I can't open it: {}.{PLAIN}", why(trouble))),
            };
        }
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
    pub fn end_service(&mut self, offers: &str) {
        if let Some(i) = self.services.iter().position(|s| s.offers == offers) {
            let service = self.services.remove(i);
            let _ = service.running.stop();
            let _ = service.running.wait();
        }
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

fn look(folder: &Place, typed: &str) -> Result<Found, Trouble> {
    let mut finder = Finder::new(typed);
    folder.list(false, |entry| {
        finder.look(&entry.name);
        true
    })?;
    Ok(finder.done())
}

/// Follow a path from the top. Whatever goes wrong with a name is said here.
fn find(screen: &Screen, top: &Place, path: &[&str]) -> Result<Option<Target>, Trouble> {
    let mut place: Option<Place> = None;
    let mut kind = Kind::Folder;
    let mut so_far = String::new();
    for typed in path {
        // What to type is always the whole path.
        let up_to = if so_far.is_empty() { String::new() } else { format!("{so_far}/") };
        let before = if so_far.is_empty() { "at the top".into() } else { format!("in {so_far}") };
        match kind {
            Kind::Folder => {}
            Kind::Link => return Ok(none(say!(screen, "{so_far} is a link, and Cairn doesn't follow links."))),
            _ => return Ok(none(say!(screen, "{so_far} isn't a folder, so there is nothing in it."))),
        }
        let folder = place.as_ref().unwrap_or(top);
        let name = match look(folder, typed)? {
            Found::One(name) => name,
            Found::Several(n) => return Ok(none(say!(screen, "{n} things {before} look like {typed}. Say which: {ACCENT}{up_to}{typed}  #1{PLAIN} to {ACCENT}{up_to}{typed}  #{n}{PLAIN}"))),
            Found::None(Some(guess)) => return Ok(none(say!(screen, "There is no {typed} {before}. Did you mean {ACCENT}{up_to}{guess}{PLAIN}?"))),
            // As people know it from elsewhere.
            Found::None(None) if typed.contains('\\') => return Ok(none(say!(screen, "There is no {typed} {before}. Did you mean {ACCENT}{up_to}{}{PLAIN}?", typed.replace('\\', "/")))),
            Found::None(None) if typed.starts_with('\'') => return Ok(none(say!(screen, "There is no {typed} {before}. Names don't need quotes, but these work: {ACCENT}\"{PLAIN}"))),
            Found::None(None) => return Ok(none(say!(screen, "There is no {typed} {before}."))),
        };
        let (next, about) = match folder.open(&name) {
            Err(Trouble::Problem(problem)) => return Ok(none(say!(screen, "{BAD}I can't open {}: {}.{PLAIN}", shown(&name), problem.meaning()))),
            other => other?,
        };
        (place, kind) = (Some(next), about.kind);
        so_far = if so_far.is_empty() { (*typed).into() } else { format!("{so_far}/{typed}") };
    }
    let target = match &place {
        Some(link) if kind == Kind::Link => link.about()?.1,
        _ => String::new(),
    };
    Ok(Some(Target { place, kind, target }))
}
