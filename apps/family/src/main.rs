//! Starts copies of itself ("cousins") that cheat each other and it, to check that they
//! can't. Unlike `breakout`, nothing here breaks a rule of Rust: it is what any app could do.
#![no_std]
#![no_main]

use rt::alloc::{vec, vec::Vec};
use rt::{exit, receive, say, sleep, App, Ask, Asker, Ending, Error, Event, Launcher, Line, Running, MAX_MESSAGE};
rt::app!(main);

fn main(app: App) {
    let Some(launcher) = app.launcher else { return cousin(app) };
    let Some(screen) = app.screen else { return };
    if app.argument == "crowd" {
        // As many as there is room for, and all of them busy.
        let crowd: Vec<_> = (0..64).map_while(|_| launcher.start("cousin spin", &[]).ok()).collect();
        loop {
            sleep(crowd.len() as u64 * 1000 + 1000);
        }
    }
    let checks: [(&str, fn(&Launcher) -> Option<()>); 16] = [
        ("an answer that is too big reaches nobody, and nobody waits for it", too_big),
        ("another holder of a line can't take or fake an answer", thief),
        ("lines keep their names", names),
        ("a cut line is cut for all, and others go on", cut),
        ("a line that nobody holds is noticed", dropped),
        ("the longest wait is ours to choose", late),
        ("who asks an app that ends is told", dies),
        ("two apps can't wait for each other", circle),
        ("a line can come with an answer", lent),
        ("a service has its own limit on lines", many),
        ("a long message arrives whole", long),
        ("an app gets no line that it didn't list", unlisted),
        ("two lines can't look the same", twins),
        ("an app that waits for another to end can't be asked by it", nag),
        ("whoever started a service doesn't have to wait behind its clients", first),
        ("only a line that was made for it can write to the disk", writer),
    ];
    let mut wrong = 0;
    for (what, check) in &checks {
        if check(&launcher).is_none() {
            wrong += 1;
            say!(screen, "This failed: {what}.");
        }
    }
    say!(screen, "{} of {} cheats were caught.", checks.len() - wrong, checks.len());
}

fn check(ok: bool) -> Option<()> {
    ok.then_some(())
}
/// Wait for a question, but not for ever.
fn next(buffer: &mut [u8]) -> Option<(u64, Asker, usize)> {
    match receive(buffer, 3000).ok()? {
        Event::Question { number, from, length, .. } => Some((number, from, length)),
        Event::Dropped(_) => next(buffer),
    }
}
fn ended_well(cousin: Running) -> Option<()> {
    check(cousin.wait() == Ok(Ending::Exited(0)))
}

/// What the cousins do. They say how it went by how they end.
fn cousin(mut app: App) {
    let (left, right) = (app.line("left"), app.line("right"));
    let mut buffer = vec![0; MAX_MESSAGE];
    let ok = match (app.argument.as_str(), left, right) {
        ("small", Some(left), None) => left.question(b"?").room(10).send().is_err_and(|e| e == Error::TooBig),
        ("secret", Some(left), None) => left.ask(b"secret") == Ok(b"yours".to_vec()),
        ("thief", Some(_left), None) => {
            let fakes = (0..256).flat_map(|place| (0..40).map(move |n| n << 8 | place));
            receive(&mut buffer, 100).is_err_and(|e| e == Error::TimedOut) && fakes.into_iter().all(|a| Asker(a).answer(b"mine") == Err(Error::NotFound))
        }
        ("names", Some(left), Some(right)) => left.ask(b"left").is_ok() && right.ask(b"right").is_ok(),
        ("cut", Some(left), Some(right)) => {
            right.ask(b"ready").is_ok() && left.ask(b"?") == Err(Error::Closed) && right.ask(b"still there").is_ok()
        }
        ("wait in cut", Some(left), None) => left.ask(b"?") == Err(Error::Closed),
        ("hold", Some(_left), None) => true,
        ("impatient", Some(left), None) => left.question(b"?").limit(50).send().is_err_and(|e| e == Error::TimedOut),
        ("die", None, None) => receive(&mut buffer, 0).is_err(), // ends without an answer
        ("circle", Some(left), None) => match next(&mut buffer) {
            Some((0, from, _)) => left.ask(b"?") == Err(Error::Circle) && from.answer(b"circle").is_ok(),
            _ => false,
        },
        ("lend", None, None) => match (next(&mut buffer), Line::new(5)) {
            (Some((0, from, _)), Ok(line)) if from.answer_with(b"here", &line).is_ok() => match next(&mut buffer) {
                Some((5, from, _)) => from.answer(b"five").is_ok(),
                _ => false,
            },
            _ => false,
        },
        ("echo", None, None) => match next(&mut buffer) {
            Some((0, from, length)) => from.answer(&buffer[..length]).is_ok(),
            _ => false,
        },
        ("one", Some(_left), None) => app.lines.is_empty(),
        ("nag", Some(left), None) => left.ask(b"?") == Err(Error::Circle),
        // A service that takes 100 ms for each question, except from whoever started it.
        ("slow", None, None) => {
            let mut line = Line::new(1).ok();
            loop {
                match receive(&mut buffer, 0) {
                    Ok(Event::Question { number: 0, from, .. }) => {
                        let _ = match line.take() {
                            Some(line) => from.answer_with(b"", &line),
                            None => from.answer(b""),
                        };
                    }
                    Ok(Event::Question { from, .. }) => {
                        sleep(100);
                        let _ = from.answer(b"");
                    }
                    _ => {}
                }
            }
        }
        ("keen", Some(left), None) => loop {
            let _ = left.ask(b"?");
        },
        ("spin", None, None) => loop {
            core::hint::spin_loop()
        },
        ("nothing", None, None) => app.lines.is_empty(),
        _ => false,
    };
    exit(!ok as u32)
}

fn too_big(l: &Launcher) -> Option<()> {
    let line = Line::new(1).ok()?;
    let cousin = l.start("cousin small", &[line.named("left")]).ok()?;
    let (_, from, _) = next(&mut [0; 10])?;
    check(from.answer(&[1; 11]) == Err(Error::TooBig) && from.answer(b"short") == Err(Error::NotFound))?;
    // A question that is too big for whoever is asked.
    ended_well(cousin)?;
    let cousin = l.start("cousin wait in cut", &[line.named("left")]).ok()?;
    check(receive(&mut [], 200).is_err_and(|e| e == Error::TimedOut))?;
    check(cousin.wait() == Ok(Ending::Exited(1)))
}
fn thief(l: &Launcher) -> Option<()> {
    let line = Line::new(1).ok()?;
    let victim = l.start("cousin secret", &[line.named("left")]).ok()?;
    let mut buffer = [0; 10];
    let (number, from, length) = next(&mut buffer)?;
    check(number == 1 && &buffer[..length] == b"secret")?;
    let thief = l.start("cousin thief", &[line.named("left")]).ok()?;
    ended_well(thief)?;
    from.answer(b"yours").ok()?;
    ended_well(victim)
}
fn names(l: &Launcher) -> Option<()> {
    let (right, left) = (Line::new(2).ok()?, Line::new(1).ok()?);
    let cousin = l.start("cousin names", &[right.named("right"), left.named("left")]).ok()?;
    for expected in [(1, &b"left"[..]), (2, b"right")] {
        let mut buffer = [0; 10];
        let (number, from, length) = next(&mut buffer)?;
        check((number, &buffer[..length]) == expected)?;
        from.answer(b"").ok()?;
    }
    ended_well(cousin)
}
fn cut(l: &Launcher) -> Option<()> {
    let (left, right) = (Line::new(1).ok()?, Line::new(2).ok()?);
    let waiting = l.start("cousin wait in cut", &[left.named("left")]).ok()?;
    let cousins = [0; 2].map(|_| l.start("cousin cut", &[left.named("left"), right.named("right")]));
    sleep(200);
    Line::cut(1).ok()?;
    ended_well(waiting)?;
    check(left.ask(b"?") == Err(Error::Closed) && Line::cut(1).is_err())?;
    for _ in 0..4 {
        let (number, from, _) = next(&mut [0; 20])?;
        check(number == 2)?;
        from.answer(b"").ok()?;
    }
    cousins.into_iter().try_for_each(|c| ended_well(c.ok()?))
}
fn dropped(l: &Launcher) -> Option<()> {
    let line = Line::new(9).ok()?;
    let cousin = l.start("cousin hold", &[line.named("left")]).ok()?;
    drop(line);
    // Lines of the checks before this one come first.
    check((0..9).any(|_| matches!(receive(&mut [], 3000), Ok(Event::Dropped(9)))))?;
    ended_well(cousin)
}
fn late(l: &Launcher) -> Option<()> {
    let line = Line::new(1).ok()?;
    let cousin = l.start("cousin impatient", &[line.named("left")]).ok()?;
    let (_, from, _) = next(&mut [0; 10])?;
    ended_well(cousin)?;
    // Another app may be where the first was by now.
    let next_one = l.start("cousin secret", &[line.named("left")]).ok()?;
    let (_, second, _) = next(&mut [0; 10])?;
    check(from.answer(b"late") == Err(Error::NotFound))?;
    second.answer(b"yours").ok()?;
    ended_well(next_one)
}
fn dies(l: &Launcher) -> Option<()> {
    let cousin = l.start("cousin die", &[]).ok()?;
    check(cousin.ask(b"?") == Err(Error::Closed) && cousin.ask(b"?") == Err(Error::Closed))?;
    check(cousin.wait() == Ok(Ending::Exited(1)))
}
fn circle(l: &Launcher) -> Option<()> {
    let line = Line::new(1).ok()?;
    check(line.ask(b"?") == Err(Error::Circle))?;
    let cousin = l.start("cousin circle", &[line.named("left")]).ok()?;
    check(cousin.ask(b"?") == Ok(b"circle".to_vec()))?;
    ended_well(cousin)
}
fn lent(l: &Launcher) -> Option<()> {
    let cousin = l.start("cousin lend", &[]).ok()?;
    let line = cousin.question(b"?").send().ok()?.line?;
    check(line.ask(b"?") == Ok(b"five".to_vec()))?;
    ended_well(cousin)
}
fn many(_: &Launcher) -> Option<()> {
    let made = (1..=300).take_while(|n| Line::new(*n).is_ok()).count();
    let mut told = 0;
    while let Ok(Event::Dropped(_)) = receive(&mut [], 10) {
        told += 1;
    }
    check(made == 256 && told == 256)
}
fn long(l: &Launcher) -> Option<()> {
    let message: Vec<u8> = (0..MAX_MESSAGE).map(|i| (i % 251) as u8).collect();
    let cousin = l.start("cousin echo", &[]).ok()?;
    check(cousin.question(&message).room(MAX_MESSAGE).send().ok()?.message == message)?;
    ended_well(cousin)
}
fn unlisted(l: &Launcher) -> Option<()> {
    let line = Line::new(1).ok()?;
    ended_well(l.start("cousin nothing", &[line.named("up"), line.named("")]).ok()?)
}
fn twins(l: &Launcher) -> Option<()> {
    let line = Line::new(1).ok()?;
    ended_well(l.start("cousin one", &[line.named("left"), line.named("left\0a"), line.named("left\0b")]).ok()?)
}
fn nag(l: &Launcher) -> Option<()> {
    let line = Line::new(1).ok()?;
    let cousin = l.start("cousin nag", &[line.named("left")]).ok()?;
    match cousin.wait() {
        // It asked before we waited, so waiting is what is refused.
        Err(Error::Circle) => cousin.stop().ok(),
        ending => check(ending == Ok(Ending::Exited(0))),
    }
}
fn first(l: &Launcher) -> Option<()> {
    let service = l.start("cousin slow", &[]).ok()?;
    let line = service.question(b"line").send().ok()?.line?;
    let clients: Vec<_> = (0..6).filter_map(|_| l.start("cousin keen", &[line.named("left")]).ok()).collect();
    sleep(300);
    // Behind all the others, it would take 600 ms.
    let quick = (0..5).all(|_| service.question(b"?").limit(300).send().is_ok());
    for cousin in clients.iter().chain([&service]) {
        cousin.stop().ok()?;
        cousin.wait().ok()?;
    }
    check(quick && clients.len() == 6)
}
/// The disk service without a drive. What a line may do is decided before that matters.
fn writer(l: &Launcher) -> Option<()> {
    let service = l.start("disk", &[]).ok()?;
    let write = [&b"writ"[..], &[0; 8 + 4096]].concat();
    let refused = |answer: Result<Vec<u8>, Error>| check(answer.ok()? == b"\x01this line can only read");
    for asked in [&b"line"[..], b"", b"line to writ", b"line to write ", b"LINE TO WRITE", b"writ", b"flus"] {
        let line = service.question(asked).send().ok()?.line?;
        refused(line.ask(&write))?;
        refused(line.ask(b"flus"))?;
        // Asking for more through the line itself is of no use.
        refused(line.ask(rt::LINE_TO_WRITE))?;
        refused(line.ask(b"flus"))?;
    }
    let line = service.question(rt::LINE_TO_WRITE).send().ok()?.line?;
    // It gets as far as the drive that isn't there, and then the service ends.
    check(line.ask(&write).ok()?.first() == Some(&2))?;
    check(service.wait() == Ok(Ending::Exited(0)))
}
