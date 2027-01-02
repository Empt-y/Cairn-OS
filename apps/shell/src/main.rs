//! The prompt. It is an app in a container like any other; it just holds more.
#![no_std]
#![no_main]

use rt::alloc::{format, string::String, vec, vec::Vec};
use rt::files::{self, clean, is_certain, reason, shown, Finder, Found, Mark, Place, Problem, State, Takes, Trouble, BESIDE};
use rt::{ask, say, text, App, Ask, Available, Ending, Error, Give, Keyboard, Kind, Launcher, Line, Monitor, Power, Running, Screen};
use text::{ACCENT, BAD, DIM, GOOD, PLAIN};
rt::app!(main);

mod path;

struct Shell { app: App, screen: Screen, keyboard: Keyboard, launcher: Launcher, monitor: Monitor, power: Power, background: Vec<Background>, services: Vec<Service>, started: u64, ended: Vec<Handed>, allowed: Vec<String>, told: State,
    /// How saving to the disk stands, as far as is known here. It has to outlive the services
    /// that save. See `finish`.
    mark: Mark }

/// A service that was started because an app wanted it.
struct Service {
    id: u64,
    name: String,
    offers: String,
    running: Running,
    /// It has given somebody a line before.
    ready: bool,
}

/// An app in the background, and what it was handed. `changes` is whether it may change something on the disk.
struct Background { name: String, running: Running, handed: Vec<Handed>, changes: bool }

/// A line that an app was given, to files or to another service. When the app ends, it is
/// taken back, whoever has it by then, together with all that was opened from it.
struct Handed {
    service: u64,
    number: u64,
    /// How often the service was too busy to take it back.
    tried: u32,
}

/// What an app would like that isn't yours to name when you start it. Nobody gets a line to
/// all files, whatever its listing says. `BESIDE` isn't a service, and goes with the file that you name.
fn uses(app: &Available) -> impl Iterator<Item = &String> {
    app.uses.iter().filter(|u| *u != "files" && *u != "tree" && *u != BESIDE)
}
/// Whether it may make new files in the folder of the file that you name.
fn makes(app: &Available) -> bool {
    app.takes == Some(Takes::Change) && app.uses.iter().any(|u| u == BESIDE)
}
/// For when the samples end, which have nothing but memory.
const LOST: &str = " What was saved in the examples is gone then.";
const ALL_FILES: &str = "read everything on your disk, including all your files";
/// Whoever holds the drive itself, and not just a line to its driver, can write to it as well.
const WHOLE_DISK: &str = "read, change and erase everything on your disk, including all your files";
/// Whoever can use the disk can read every file on it, so that has to be said, each time.
fn needs_disk(app: &Available) -> bool {
    app.wants().iter().any(|w| w.0 == Kind::Disk) || app.uses.iter().any(|u| u == "disk")
}
/// What it would like beyond text and typing, in words.
fn wishes(app: &Available) -> Vec<String> {
    let kinds = app.wants().into_iter().filter(|w| !matches!(w.0, Kind::Screen | Kind::Keyboard | Kind::Disk)).map(|w| w.1.into());
    let services = uses(app).filter(|u| *u != "disk").map(|u| format!("use your {u}"));
    let disk = if app.wants().iter().any(|w| w.0 == Kind::Disk) { WHOLE_DISK } else { ALL_FILES };
    kinds.chain(services).chain(needs_disk(app).then(|| disk.into())).collect()
}

fn main(mut app: App) {
    let (Some(screen), Some(keyboard), Some(launcher), Some(monitor), Some(power)) =
        (app.screen.take(), app.keyboard.take(), app.launcher.take(), app.monitor.take(), app.power.take()) else { return };
    let mut shell = Shell { app, screen, keyboard, launcher, monitor, power, background: Vec::new(), services: Vec::new(), started: 0, ended: Vec::new(), allowed: Vec::new(), told: State::Fine, mark: Mark::Clean };
    let mut earlier: Vec<String> = Vec::new();
    loop {
        ask!(screen, "\n{ACCENT}>{PLAIN} ");
        match keyboard.line(&screen, &earlier) {
            Ok(line) => {
                let line = line.trim();
                if !line.is_empty() && earlier.last().is_none_or(|l| l != line) {
                    earlier.push(line.into());
                }
                shell.run(line);
            }
            Err(_) => say!(screen),
        }
    }
}

impl Shell {
    fn run(&mut self, line: &str) {
        let screen = self.screen;
        // Whoever pressed Ctrl+C meanwhile doesn't want this command any more.
        if self.tidy() == Err(Error::Interrupted) {
            return;
        }
        let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
        let (word, rest) = (word.to_ascii_lowercase(), rest.trim());
        match word.as_str() {
            "" => {}
            "help" => {
                for (command, about) in [
                    ("apps", "List the apps you can run"),
                    ("files", "Show your files, and with a name, what is in that folder"),
                    ("status", "Show what is running and how much memory is free"),
                    ("start busy", "Run an app in the background"),
                    ("stop busy", "Stop an app in the background"),
                    ("clear", "Clear the screen"),
                    ("restart, off", "Restart the computer or turn it off"),
                ] {
                    say!(screen, "  {ACCENT}{command:<14}{PLAIN}{about}");
                }
                say!(screen, "\nTo run an app, type its name. Ctrl+C stops it. Up recalls earlier commands.");
            }
            "apps" => {
                for app in self.launcher.apps() {
                    let basic = app.wants().into_iter().filter(|w| matches!(w.0, Kind::Screen | Kind::Keyboard)).map(|w| w.1.into());
                    let mut wants: Vec<String> = basic.chain(app.takes.map(|t| t.meaning().into())).chain(makes(&app).then(|| "make new files in the same folder".into())).chain(wishes(&app)).collect();
                    if app.offers.is_some() {
                        wants.push("work in the background".into());
                    }
                    say!(screen, "  {ACCENT}{:<10}{PLAIN}{}\n            {DIM}May: {}{PLAIN}", app.name, app.about, wants.join(", "));
                }
            }
            "status" => self.status(),
            "clear" => ask!(screen, "{}", text::CLEAR),
            "off" => self.power.off(),
            "restart" => self.power.restart(),
            "stop" => self.stop(rest),
            "start" => self.launch(rest, true),
            _ => self.launch(line, false),
        }
    }

    /// Look which apps in the background have ended, and take back what they were given.
    fn tidy(&mut self) -> Result<(), Error> {
        let (ended, running) = core::mem::take(&mut self.background).into_iter().map(|b| (b.running.ended(), b)).partition::<Vec<_>, _>(|(ending, _)| ending.is_some());
        self.background = running.into_iter().map(|(_, b)| b).collect();
        for (ending, b) in ended {
            if let Some(ending) = ending {
                self.explain(&b.name, ending);
            }
            self.ended.extend(b.handed);
            if b.changes {
                self.note_saves();
            }
        }
        self.take_back()
    }
    /// A service takes questions from here before all others, but the one that it is at can
    /// take long, and nobody should have to wait for that. What it doesn't get to now is asked
    /// again before the next command, with more patience each time. The error is Interrupted.
    fn take_back(&mut self) -> Result<(), Error> {
        let (mut busy, mut stuck, mut result) = (Vec::new(), false, Ok(()));
        self.ended.retain_mut(|handed| {
            if busy.contains(&handed.service) || result.is_err() {
                return true;
            }
            // With the service, its lines are gone too.
            let Some(service) = self.services.iter().find(|s| s.id == handed.service) else { return false };
            let answer = service.running.question(&rt::end(handed.number)).limit(300 << handed.tried.min(2)).send();
            match answer {
                Ok(_) | Err(Error::Closed) => return false,
                Err(Error::Interrupted) => result = Err(Error::Interrupted),
                Err(_) => {
                    busy.push(handed.service);
                    handed.tried += 1;
                    stuck |= handed.tried > 2 && service.offers == "files";
                }
            }
            true
        });
        if stuck {
            say!(self.screen, "{DIM}Your files haven't answered for a while, and each command waits for them a little.{PLAIN} {}", self.start_afresh());
        }
        result
    }

    fn launch(&mut self, line: &str, background: bool) {
        let mut handed = Vec::new();
        if let Some((name, running, changes)) = self.begin(line, background, &mut handed) {
            if background {
                self.background.push(Background { name, running, handed, changes });
                return;
            }
            loop {
                match running.wait() {
                    Ok(ending) => break self.explain(&name, ending),
                    Err(Error::Interrupted) => {
                        let _ = running.stop();
                        say!(self.screen);
                    }
                    Err(_) => break,
                }
            }
            // The app may have had the whole screen, so this couldn't be seen before.
            if changes && self.told == State::Samples {
                say!(self.screen, "{DIM}{}{PLAIN}", State::Samples.meaning());
            }
            if changes {
                self.note_saves();
            }
        }
        self.ended.append(&mut handed);
        let _ = self.take_back();
    }
    /// Start an app. What it was given goes into `handed`, also if it comes to nothing. The last
    /// part is whether it can change something on the disk.
    fn begin(&mut self, line: &str, background: bool, handed: &mut Vec<Handed>) -> Option<(String, Running, bool)> {
        let screen = self.screen;
        let name = line.split(' ').next().unwrap_or("").to_ascii_lowercase();
        let argument = line.get(name.len()..).unwrap_or("").trim();
        let apps = self.launcher.apps();
        let Some(app) = apps.iter().find(|a| a.name == name) else {
            match closest(&name, &apps) {
                Some(guess) => say!(screen, "There is no app or command called {name}. Did you mean {ACCENT}{guess}{PLAIN}?"),
                None => say!(screen, "There is no app or command called {name}. Type {ACCENT}help{PLAIN} or {ACCENT}apps{PLAIN}."),
            }
            return None;
        };
        if app.offers.is_some() {
            return none(say!(screen, "{name} works for other apps. It starts by itself when one needs it."));
        }
        if background && app.wants().iter().any(|w| w.0 == Kind::Keyboard) {
            return none(say!(screen, "{name} needs the keyboard, so it can't run in the background."));
        }
        let mut gifts = vec![self.screen.gift(), self.keyboard.gift()];
        let mut lines = Vec::new();
        // To name a file is to let the app have it, so there is no question about that.
        let mut place = None;
        // An app that changes a file may also do something without one.
        if let Some(takes) = app.takes.filter(|t| *t != Takes::Change || !argument.is_empty()) {
            let given = place.insert(self.hand_over(&name, takes, makes(app), argument, &apps, handed)?);
            gifts.push(given.place.line().named(takes.name()));
            gifts.extend(given.beside.as_ref().map(|beside| beside.line().named(BESIDE)));
        }
        // Text and typing are what running an app means. Ask about anything more.
        let wants = wishes(app);
        if !wants.is_empty() {
            if self.allowed.contains(&name) || self.confirm(&format!("{name} wants to {}. Allow it?", wants.join(", and "))) {
                if !self.allowed.contains(&name) && !needs_disk(app) {
                    self.allowed.push(name.clone());
                }
                gifts.extend(app.wants().iter().filter_map(|w| match w.0 {
                    Kind::Clock => self.app.clock.map(|c| c.gift()),
                    Kind::Disk => self.app.disk.map(|d| d.gift()),
                    Kind::Launcher => Some(self.launcher.gift()),
                    Kind::Monitor => Some(self.monitor.gift()),
                    _ => None,
                }));
                for service in uses(app) {
                    match self.connect(service, b"line", &apps) {
                        Ok((line, back)) => {
                            gifts.push(line.named(service));
                            lines.push(line);
                            handed.extend(back);
                        }
                        Err(Trouble::Interrupted) => return none(say!(screen, "{name} wasn't started.")),
                        Err(trouble) => return none(say!(screen, "{BAD}{name} wasn't started, since your {service} can't be used: {}.{PLAIN}", why(trouble))),
                    }
                }
            }
        }
        let running = match self.launcher.start(&format!("{name} {argument}"), &gifts) {
            Ok(running) => running,
            Err(Error::LimitReached) => return none(say!(screen, "{BAD}There isn't room to start {name}.{PLAIN} Stop something first; {ACCENT}status{PLAIN} shows what is running.")),
            Err(_) => return none(say!(screen, "{BAD}{name} couldn't be started.{PLAIN}")),
        };
        // It has its lines now, and ours can go.
        if background {
            say!(screen, "{GOOD}{name} is running in the background.{PLAIN}");
        }
        let changes = app.takes.is_some_and(Takes::changes) && place.is_some();
        Some((name, running, changes))
    }

    /// A line to a service for one app, and what it takes to get it back. Starts the service
    /// if need be. `question` says which kind of line.
    fn connect(&mut self, wanted: &str, question: &[u8], apps: &[Available]) -> Result<(Line, Option<Handed>), Trouble> {
        for _ in 0..2 {
            if let Some(i) = self.services.iter().position(|s| s.offers == wanted) {
                // It may still be getting its device ready.
                match self.services[i].running.question(question).limit(10_000).send() {
                    Ok(answer) => {
                        let number = answer.message.try_into().ok().map(u64::from_le_bytes);
                        let handed = number.map(|number| Handed { service: self.services[i].id, number, tried: 0 });
                        return Ok((answer.line.ok_or(Trouble::Problem(Problem::TooMany))?, handed));
                    }
                    Err(Error::Closed) => self.has_ended(i),
                    // It is still there, so there is no reason to start it again.
                    Err(error) => return Err(error.into()),
                }
            }
            let app = apps.iter().find(|a| a.offers.as_deref() == Some(wanted)).ok_or(Trouble::Gone)?;
            self.start_service(app, apps)?;
        }
        Err(Trouble::Gone)
    }
    /// A service doesn't answer any more. One that ended without a mistake had its reasons,
    /// and whoever used it was told.
    fn has_ended(&mut self, i: usize) {
        let service = self.services.remove(i);
        let ending = service.running.ended();
        if ending.is_none() {
            let _ = service.running.stop();
            let _ = service.running.wait();
        }
        let files = matches!(service.offers.as_str(), "files" | "tree");
        if !matches!(ending, Some(Ending::Exited(0))) {
            let lost = if service.offers == "notes" { " What it held in memory is gone." } else if files && self.told == State::Samples { " What was saved in the examples is gone." } else { "" };
            say!(self.screen, "{BAD}{} had stopped, so I'm starting it again.{PLAIN}{lost}", service.name);
        }
        if service.offers == "tree" {
            self.note_end(ending);
        }
        // The two count the saves together, so the next desk needs a new reader. See `finish`.
        if service.offers == "files" {
            self.end_service("tree");
        }
    }
    fn start_service(&mut self, app: &Available, apps: &[Available]) -> Result<(), Trouble> {
        // A driver gets its device, whoever has the files a line to the driver that can write, the
        // desk one to whoever has the files, and other services nothing.
        let mut lines = Vec::new();
        // If a save was under way when the last driver ended, nobody knows what it still did.
        if app.offers.as_deref() == Some("disk") && self.mark == Mark::Outstanding {
            self.mark = Mark::Doubt;
        }
        // Nobody else gets one of these, whatever its listing says.
        for need in ["disk", "tree"].into_iter().filter(|n| app.uses.iter().any(|u| u == n) && matches!((*n, app.offers.as_deref()), ("disk", Some("tree")) | ("tree", Some("files")))) {
            let question = if need == "disk" { rt::LINE_TO_WRITE } else { b"line" };
            lines.push((self.connect(need, question, apps)?.0, need));
        }
        let device = self.app.disk.filter(|_| app.wants().iter().any(|w| w.0 == Kind::Disk)).map(|d| d.gift());
        // For the dates of files.
        let clock = self.app.clock.filter(|_| app.wants().iter().any(|w| w.0 == Kind::Clock)).map(|c| c.gift());
        let gifts: Vec<_> = device.into_iter().chain(clock).chain(lines.iter().map(|(line, need)| line.named(need))).collect();
        // The desk numbers its saves by the first. It is never the same, and always rises.
        let running = self.launcher.start(&format!("{} {} {}", app.name, self.started + 1, files::mark_code(self.mark)), &gifts).map_err(|e| if e == Error::LimitReached { Trouble::NoRoom } else { Trouble::Gone })?;
        self.started += 1;
        self.services.push(Service { id: self.started, name: app.name.clone(), offers: app.offers.clone().unwrap_or_default(), running, ready: false });
        Ok(())
    }

    /// Ask whoever has the files whether all that it has written is safe. Without an answer
    /// nothing is known, and then it is false.
    fn note_saves(&mut self) -> bool {
        let Some(service) = self.services.iter().find(|s| s.offers == "tree") else { return false };
        let answer = service.running.question(b"line").limit(300).send().ok().and_then(|a| a.line);
        let Some(answer) = answer.and_then(|line| line.question(files::MARK).limit(300).send().ok()) else { return false };
        // Doubt lasts until Cairn starts again.
        if let Some(mark) = files::mark_of(&answer.message).filter(|_| self.mark != Mark::Doubt) {
            self.mark = mark;
        }
        true
    }
    /// Whoever has the files has ended, and couldn't be asked.
    fn note_end(&mut self, ending: Option<Ending>) {
        self.mark = match ending {
            // It says so itself when it ends because the drive is gone.
            Some(Ending::Exited(files::UNSAVED)) => Mark::Doubt,
            Some(Ending::Exited(0 | 1)) => return,
            _ if self.mark == Mark::Doubt => return,
            _ => Mark::Outstanding,
        };
    }
    /// End a service that may still be at work.
    fn end_service(&mut self, offers: &str) -> Option<Service> {
        let i = self.services.iter().position(|s| s.offers == offers)?;
        let is_noted = offers == "tree" && self.note_saves();
        let service = self.services.remove(i);
        let before = service.running.ended();
        let _ = service.running.stop();
        let _ = service.running.wait();
        if offers == "tree" && !is_noted {
            self.note_end(before);
        }
        Some(service)
    }

    fn explain(&self, name: &str, ending: Ending) {
        let reason = match ending {
            Ending::Exited(0) => return,
            Ending::Exited(_) => return say!(self.screen, "{BAD}{name} ended because of a problem.{PLAIN}"),
            Ending::Stopped => return say!(self.screen, "{name} was stopped."),
            Ending::ReadOutside => "tried to read memory that isn't its own",
            Ending::WroteOutside => "tried to change memory that it may not change",
            Ending::RanData => "tried to run something that isn't a program",
            Ending::Privileged => "tried to control the computer directly",
            Ending::BadInstruction => "used an instruction that isn't allowed",
            Ending::DeviceOutside => "tried to use the disk drive to reach memory that isn't its own",
            Ending::OtherEdition => "was made for another edition of this system",
            Ending::OtherFault => "made an error it couldn't recover from",
        };
        say!(self.screen, "{BAD}{name} was stopped because it {reason}.{PLAIN}\nNothing else was affected.");
    }

    fn confirm(&self, question: &str) -> bool {
        ask!(self.screen, "{question} (y/n) ");
        loop {
            let (yes, word) = match self.keyboard.key() {
                Ok(b'y' | b'Y') => (true, "yes"),
                Ok(b'n' | b'N') | Err(_) => (false, "no"),
                _ => continue,
            };
            say!(self.screen, "{word}");
            return yes;
        }
    }

    fn stop(&mut self, name: &str) {
        if let Some(i) = self.services.iter().position(|s| s.name.eq_ignore_ascii_case(name)) {
            let question = match self.services[i].offers.as_str() {
                "notes" => "notebook keeps your notes in memory, and stopping it loses them. Go ahead?".into(),
                offers => {
                    let files = matches!(offers, "files" | "tree");
                    let lost = if files && self.told == State::Samples { LOST } else { "" };
                    format!("Apps can't use your {} until {} starts again.{lost} Stop it?", if files { "files" } else { offers }, self.services[i].name)
                }
            };
            if self.confirm(&question) {
                let Service { name, offers, .. } = &self.services[i];
                let (name, offers) = (name.clone(), offers.clone());
                // Whoever stops one of these wants to start afresh, and neither is of use without
                // the other. The desk goes first, so that nothing new is saved meanwhile.
                if matches!(offers.as_str(), "files" | "tree") {
                    self.end_service("files");
                    self.end_service("tree");
                } else {
                    self.end_service(&offers);
                }
                say!(self.screen, "{name} was stopped.");
            }
            return;
        }
        match self.background.iter().rposition(|b| b.name.eq_ignore_ascii_case(name)) {
            Some(i) => {
                let Background { name, running, handed, changes } = self.background.remove(i);
                let _ = running.stop();
                let _ = running.wait();
                self.ended.extend(handed);
                let _ = self.take_back();
                if changes {
                    self.note_saves();
                }
                say!(self.screen, "{name} was stopped.");
            }
            None if self.background.is_empty() => say!(self.screen, "Nothing is running in the background."),
            None => {
                let names: Vec<_> = self.background.iter().map(|b| b.name.as_str()).collect();
                say!(self.screen, "Say which to stop: {}.", names.join(", "));
            }
        }
    }

    fn status(&self) {
        say!(self.screen, "  {DIM}{:<12}{:<20}{:>9}{:>14}{PLAIN}", "Container", "Doing", "Memory", "Time used");
        for c in self.monitor.containers() {
            say!(self.screen, "  {:<12}{:<20}{:>6} KB{:>12}.{} s", c.name, c.doing, c.kib, c.ms / 1000, c.ms / 100 % 10);
        }
        let [free, total, heap] = self.monitor.memory();
        say!(self.screen, "\n  {} of {} MB of memory is free.", free / 1024, total / 1024);
        say!(self.screen, "  {DIM}Exactly: {free} KB, and {heap} bytes in the kernel.{PLAIN}");
        say!(self.screen, "  {}", match self.monitor.devices_held() {
            2 => "Devices can't reach memory that isn't theirs.",
            1 => "Only some devices are kept away from memory that isn't theirs, so plug in only what you trust.",
            _ => "This computer doesn't keep devices away from memory, so plug in only what you trust.",
        });
    }
}

/// What went wrong, for the end of a sentence.
fn why(trouble: Trouble) -> String {
    match trouble {
        Trouble::NoRoom => format!("there isn't room. Stop something first; {ACCENT}status{BAD} shows what is running"),
        trouble => trouble.meaning().into(),
    }
}
fn none<T>(_: ()) -> Option<T> {
    None
}

/// The app or command one typing mistake away.
fn closest(name: &str, apps: &[Available]) -> Option<String> {
    let commands = ["help", "apps", "status", "start", "stop", "clear", "restart", "off"];
    commands.into_iter().chain(apps.iter().map(|a| a.name.as_str())).find(|c| files::near(name.as_bytes(), c.as_bytes())).map(String::from)
}
