//! The prompt. It is an app in a container like any other; it just holds more.
#![no_std]
#![no_main]

use rt::alloc::{format, string::String, vec, vec::Vec};
use rt::{ask, say, text, App, Ask, Available, Ending, Error, Give, Keyboard, Kind, Launcher, Line, Monitor, Power, Running, Screen};
use text::{ACCENT, BAD, DIM, GOOD, PLAIN};
rt::app!(main);

struct Shell { app: App, screen: Screen, keyboard: Keyboard, launcher: Launcher, monitor: Monitor, power: Power, background: Vec<(String, Running)>, services: Vec<Service>, allowed: Vec<String> }

/// A service that was started because an app wanted it.
struct Service { name: String, offers: String, running: Running }

fn main(mut app: App) {
    let (Some(screen), Some(keyboard), Some(launcher), Some(monitor), Some(power)) =
        (app.screen.take(), app.keyboard.take(), app.launcher.take(), app.monitor.take(), app.power.take()) else { return };
    let mut shell = Shell { app, screen, keyboard, launcher, monitor, power, background: Vec::new(), services: Vec::new(), allowed: Vec::new() };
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
        let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
        let (word, rest) = (word.to_ascii_lowercase(), rest.trim());
        match word.as_str() {
            "" => {}
            "help" => {
                for (command, about) in [
                    ("apps", "List the apps you can run"),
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
                    let mut wants: Vec<String> = app.wants().iter().map(|w| w.1.into()).collect();
                    wants.extend(app.uses.iter().map(|u| format!("use your {u}")));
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

    fn launch(&mut self, line: &str, background: bool) {
        let screen = self.screen;
        let name = line.split(' ').next().unwrap_or("").to_ascii_lowercase();
        let argument = line.get(name.len()..).unwrap_or("").trim();
        let apps = self.launcher.apps();
        let Some(app) = apps.iter().find(|a| a.name == name) else {
            match closest(&name, &apps) {
                Some(guess) => say!(screen, "There is no app or command called {name}. Did you mean {ACCENT}{guess}{PLAIN}?"),
                None => say!(screen, "There is no app or command called {name}. Type {ACCENT}help{PLAIN} or {ACCENT}apps{PLAIN}."),
            }
            return;
        };
        if app.offers.is_some() {
            return say!(screen, "{name} works for other apps. It starts by itself when one needs it.");
        }
        if background && app.wants().iter().any(|w| w.0 == Kind::Keyboard) {
            say!(screen, "{name} needs the keyboard, so it can't run in the background.");
            return;
        }
        // Text and typing are what running an app means. Ask about anything more.
        let extra: Vec<_> = app.wants().into_iter().filter(|w| !matches!(w.0, Kind::Screen | Kind::Keyboard)).collect();
        let mut gifts = vec![self.screen.gift(), self.keyboard.gift()];
        let mut lines = Vec::new();
        if !extra.is_empty() || !app.uses.is_empty() {
            let mut wants: Vec<String> = extra.iter().map(|w| w.1.into()).collect();
            wants.extend(app.uses.iter().map(|u| format!("use your {u}")));
            if self.allowed.contains(&name) || self.confirm(&format!("{name} wants to {}. Allow it?", wants.join(", and "))) {
                if !self.allowed.contains(&name) {
                    self.allowed.push(name.clone());
                }
                gifts.extend(extra.iter().filter_map(|w| match w.0 {
                    Kind::Clock => self.app.clock.map(|c| c.gift()),
                    Kind::Disk => self.app.disk.map(|d| d.gift()),
                    Kind::Launcher => Some(self.launcher.gift()),
                    Kind::Monitor => Some(self.monitor.gift()),
                    _ => None,
                }));
                for service in &app.uses {
                    match self.connect(service, &apps) {
                        Some(line) => {
                            gifts.push(line.named(service));
                            lines.push(line);
                        }
                        None => return say!(screen, "{BAD}Your {service} can't be reached, so {name} wasn't started.{PLAIN}"),
                    }
                }
            }
        }
        let running = match self.launcher.start(&format!("{name} {argument}"), &gifts) {
            Ok(running) => running,
            Err(Error::LimitReached) => return say!(screen, "{BAD}There isn't room to start {name}.{PLAIN} Stop something first; {ACCENT}status{PLAIN} shows what is running."),
            Err(_) => return say!(screen, "{BAD}{name} couldn't be started.{PLAIN}"),
        };
        drop(lines); // the app has them now
        if background {
            say!(screen, "{GOOD}{name} is running in the background.{PLAIN}");
            self.background.push((name, running));
            return;
        }
        loop {
            match running.wait() {
                Ok(ending) => return self.explain(&name, ending),
                Err(Error::Interrupted) => {
                    let _ = running.stop();
                    say!(screen);
                }
                Err(_) => return,
            }
        }
    }

    /// A line to a service for one app. Starts the service if need be.
    fn connect(&mut self, wanted: &str, apps: &[Available]) -> Option<Line> {
        for _ in 0..2 {
            if let Some(i) = self.services.iter().position(|s| s.offers == wanted) {
                // It may still be getting its device ready.
                match self.services[i].running.question(b"line").limit(10_000).send() {
                    Ok(answer) => return answer.line,
                    Err(Error::Closed) => {
                        let ended = self.services.remove(i);
                        let _ = ended.running.wait();
                        say!(self.screen, "{BAD}{} had stopped, so I'm starting it again.{PLAIN} What it held in memory is gone.", ended.name);
                    }
                    Err(_) => return None,
                }
            }
            let app = apps.iter().find(|a| a.offers.as_deref() == Some(wanted))?;
            // A driver gets its device, and other services nothing.
            let disk = self.app.disk.filter(|_| app.wants().iter().any(|w| w.0 == Kind::Disk)).map(|d| d.gift());
            let running = self.launcher.start(&app.name, disk.as_slice()).ok()?;
            self.services.push(Service { name: app.name.clone(), offers: wanted.into(), running });
        }
        None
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
                offers => format!("Apps can't use your {offers} until {} starts again. Stop it?", self.services[i].name),
            };
            if self.confirm(&question) {
                let service = self.services.remove(i);
                let _ = service.running.stop();
                let _ = service.running.wait();
                say!(self.screen, "{} was stopped.", service.name);
            }
            return;
        }
        match self.background.iter().rposition(|(n, _)| n.eq_ignore_ascii_case(name)) {
            Some(i) => {
                let (name, running) = self.background.remove(i);
                let _ = running.stop();
                let _ = running.wait();
                say!(self.screen, "{name} was stopped.");
            }
            None if self.background.is_empty() => say!(self.screen, "Nothing is running in the background."),
            None => {
                let names: Vec<_> = self.background.iter().map(|b| b.0.as_str()).collect();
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
    }
}

/// The app or command one typing mistake away.
fn closest(name: &str, apps: &[Available]) -> Option<String> {
    let commands = ["help", "apps", "status", "start", "stop", "clear", "restart", "off"];
    commands.into_iter().chain(apps.iter().map(|a| a.name.as_str())).find(|c| near(name.as_bytes(), c.as_bytes())).map(String::from)
}
/// Same but for one letter added, missing or changed, or two swapped.
fn near(a: &[u8], b: &[u8]) -> bool {
    let start = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let (a, b) = (&a[start..], &b[start..]);
    if start == 0 && a.len().min(b.len()) < 3 {
        return false;
    }
    match (a, b) {
        ([_, a @ ..], [_, b @ ..]) if a == b => true,
        ([_, a @ ..], _) if a == b => true,
        (_, [_, b @ ..]) if a == b => true,
        ([a0, a1, a @ ..], [b0, b1, b @ ..]) => a0 == b1 && a1 == b0 && a == b,
        _ => false,
    }
}
