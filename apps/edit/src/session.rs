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

fn session(screen: &Screen, keyboard: &Keyboard) -> &'static str {
    let Ok(initial) = screen.size() else { return "Edit needs a screen." };
    let mut next = Some(initial);
    let mut current = match practice() {
        Ok(editor) => editor,
        Err(error) => return reason(error),
    };
    loop {
        let mut drawn = None;
        for _ in 0..3 {
            let Some((w, h, mut revision)) = next.take().or_else(|| screen.size().ok()) else { continue };
            let picture = current.picture((w, h), |y, cells, cursor| {
                let Some(expected) = revision.checked_add(1) else { return false };
                if screen.row(y, cells, cursor) != Ok((w, h, expected)) {
                    return false;
                }
                revision = expected;
                true
            });
            match picture {
                Ok(()) => {
                    drawn = Some((w, h, revision));
                    break;
                }
                // A refused or interrupted row invalidates the cache. Retry
                // the whole picture with fresh dimensions before reading.
                Err(Failure::Output | Failure::Text(Error::BadWindow)) => continue,
                Err(Failure::Text(error)) => return reason(error),
            }
        }
        if drawn.is_none() {
            return "Screen failed. Changes were not kept.";
        }
        let Ok(key) = keyboard.key() else { return "Edit stopped. Changes were not kept." };
        // Another writer can have covered the text or a pending question
        // while the app was waiting. Never apply this key to unseen text.
        next = screen.size().ok();
        if next != drawn {
            current.interrupted();
            continue;
        }
        if current.key(key) {
            return "Practice ended. Nothing was kept.";
        }
    }
}
