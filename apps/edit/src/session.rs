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
Press Ctrl+Q to leave.";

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
    let Ok(mut size) = screen.size() else { return "Edit needs a screen." };
    let mut current = match practice() {
        Ok(editor) => editor,
        Err(error) => return reason(error),
    };
    loop {
        let picture = current.picture(size, |y, cells, cursor| screen.row(y, cells, cursor) == Ok(size));
        match picture {
            Ok(()) => {}
            Err(Failure::Text(error)) => return reason(error),
            Err(Failure::Output) => return "Edit stopped. The screen changed or failed.",
        }
        let Ok(key) = keyboard.key() else { return "Edit stopped. Changes were not kept." };
        if current.key(key) {
            return "Practice ended. Nothing was kept.";
        }
        let Ok(next) = screen.size() else { return "Edit needs a screen." };
        size = next;
    }
}
