use editor::{reason, Editor, Failure};
use rt::{App, Keyboard, Screen};
use text::{Error, Loader};

const SAMPLE: &[u8] = b"This is a practice text.\r\n\
Nothing you change here is kept.\n\
Try correcting the spelling of teh.\r\
A tab:\tand a typed >.\r\n\
A coloured ? protects hidden text.\n\
A word: caf\xc3\xa9. A real question mark: ?\n\
Joined emoji: \xf0\x9f\x91\xa9\xe2\x80\x8d\xf0\x9f\x92\xbb. A broken byte: \xff.\n\
Follow this line with End, then Home. \
The cursor stays in view even when the line continues far beyond the right edge of the screen. \
Use the arrow keys to move back one letter at a time, or Home to return to the beginning.\r\n\
Press Ctrl+Q to leave.\n\
Ctrl+C stops at once without asking.";

fn practice() -> Result<Editor, Error> {
    let mut loader = Loader::new()?;
    for piece in SAMPLE.chunks(64) {
        loader.push(piece)?;
    }
    Editor::new(loader)
}

pub fn run(app: App) {
    let Some(screen) = app.screen else { return };
    let message = if !app.argument.is_empty() {
        "Edit cannot open files yet."
    } else if let Some(keyboard) = app.keyboard {
        session(&screen, &keyboard)
    } else {
        "Edit needs a keyboard."
    };
    // The first ordinary write clears the previous picture.
    rt::show(&screen, message);
    rt::show(&screen, "\n");
}

type View = (usize, usize, u64);

// Ok(None) means a working screen changed during the picture. The next
// attempt must start over, but another writer must never end the session.
fn draw(current: &mut Editor, screen: &Screen, view: Option<View>) -> Result<Option<View>, Failure> {
    let (w, h, mut revision) = view.ok_or(Failure::Output)?;
    let mut changed = false;
    let result = current.picture((w, h), |y, cells, cursor| {
        let Some(expected) = revision.checked_add(1) else { return false };
        let Ok(actual) = screen.row(y, cells, cursor) else { return false };
        changed = actual != (w, h, expected);
        revision = expected;
        !changed
    });
    match result {
        Ok(()) => Ok(Some((w, h, revision))),
        Err(Failure::Output) if changed => Ok(None),
        Err(error) => Err(error),
    }
}

fn session(screen: &Screen, keyboard: &Keyboard) -> &'static str {
    let Ok(initial) = screen.size() else { return "Edit needs a screen." };
    let mut next = Some(initial);
    let mut current = match practice() {
        Ok(editor) => editor,
        Err(error) => return reason(error),
    };
    let mut refusals = 0;
    loop {
        let mut drawn = None;
        for _ in 0..3 {
            let view = next.take().or_else(|| screen.size().ok());
            match draw(&mut current, screen, view) {
                Ok(frame) => {
                    refusals = 0;
                    drawn = frame;
                    if drawn.is_some() {
                        break;
                    }
                }
                Err(Failure::Output | Failure::Text(Error::BadWindow)) => {
                    refusals += 1;
                    if refusals == 3 {
                        return "Screen failed. Changes were not kept.";
                    }
                }
                Err(Failure::Text(error)) => return reason(error),
            }
        }
        // After three spoiled attempts wait for and discard one key. This
        // bounds work per key even when another app writes continuously.
        let Ok(key) = keyboard.key() else { return "Edit stopped. Changes were not kept." };
        // Another writer can have covered the text or a pending question
        // while the app was waiting. Never apply this key to unseen text.
        next = screen.size().ok();
        if drawn.is_none() || next != drawn {
            current.interrupted();
            continue;
        }
        if current.key(key) {
            return "Practice ended. Nothing was kept.";
        }
    }
}
