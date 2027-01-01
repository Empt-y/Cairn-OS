use editor::{reason, Editor, Failure, LONGEST_NAME};
use rt::{
    files::{client::Outcome, may_make, Place, Problem, Reason, Row, Trouble, BESIDE, LONGEST_SHOWN, NOTHING},
    App, Keyboard, Screen,
};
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

/// The file that is open, and the version that the text is based on. That is `NOTHING` for one that
/// isn't there yet.
struct File {
    place: Place,
    version: u64,
    saved: bool,
    /// For new files in the same folder.
    beside: Option<Place>,
}
const _: () = assert!(LONGEST_NAME == LONGEST_SHOWN);

fn open(place: Place, beside: Option<Place>) -> Result<(Editor, File), &'static str> {
    let mut loader = Loader::new().map_err(reason)?;
    let mut result = Ok(());
    let version = place
        .load(|piece| {
            if result.is_ok() {
                result = loader.push(piece);
            }
        })
        .map_err(Trouble::meaning)?;
    result.map_err(reason)?;
    let editor = if version == NOTHING { Editor::for_new_file(loader) } else { Editor::for_file(loader) };
    Ok((editor.map_err(reason)?, File { place, version, saved: false, beside }))
}

/// Save the text over the file that it came from.
fn save(current: &mut Editor, file: &mut File) {
    match send(current, &file.place, file.version) {
        Ok(version) => {
            (file.version, file.saved) = (version, true);
            current.saved();
        }
        Err(notice) => current.tell(notice),
    }
}

/// Save the text under another name, which nothing may have yet, and go on with that file. If it
/// fails, all is as it was.
fn save_as(current: &mut Editor, file: &mut File) {
    let Some(name) = current.take_name() else { return };
    let place = match &file.beside {
        _ if !may_make(name) => Err("A new file can't have that name."),
        None => Err("No new file can be made here now."),
        Some(beside) => beside.new_file(name).map_err(|trouble| match trouble {
            Trouble::Problem(Problem::Exists) => "Not saved. That name is taken.",
            Trouble::Problem(Problem::Doubt) => "Not saved. An earlier save went wrong.",
            Trouble::Problem(Problem::Unsound) => "Not saved. Part of the disk is damaged.",
            Trouble::Gone => "Not saved. Your files have stopped.",
            _ => "Not saved. Ctrl+N tries again.",
        }),
    };
    match place.and_then(|(place, _)| Ok((send(current, &place, NOTHING)?, place))) {
        Ok((version, place)) => {
            (file.place, file.version, file.saved) = (place, version, true);
            current.saved_as();
        }
        Err(notice) => current.tell(notice),
    }
}

/// Save the text over this version, and say which one it is then, or what went wrong. Only an
/// answer that it is saved counts as that.
fn send(current: &Editor, place: &Place, version: u64) -> Result<u64, &'static str> {
    let doc = current.document();
    Err(match place.save(version, doc.edits(), doc.len(), doc.pieces()) {
        Outcome::Told(Row::Saved(version)) => return Ok(version),
        Outcome::Told(Row::NotSaved(Reason::Changed)) | Outcome::NotSaved(Trouble::Problem(Problem::Changed | Problem::Exists)) if version == NOTHING => {
            "Not saved. That name is taken."
        }
        Outcome::Told(Row::NotSaved(Reason::Changed)) | Outcome::NotSaved(Trouble::Problem(Problem::Changed)) => {
            "Not saved: it was changed. Try Ctrl+N."
        }
        Outcome::Told(Row::NotSaved(Reason::NoSpace)) | Outcome::NotSaved(Trouble::Problem(Problem::NoRoom)) => {
            "Not saved. There is not enough room."
        }
        Outcome::NotSaved(Trouble::Problem(Problem::Doubt)) => "Not saved. An earlier save went wrong.",
        Outcome::NotSaved(Trouble::Gone) => "Not saved. Your files have stopped.",
        Outcome::Told(Row::NotSaved(_)) | Outcome::NotSaved(_) => "Not saved. Ctrl+S tries again.",
        Outcome::Unknown(Trouble::Gone) => "Your files stopped. It may not be saved.",
        Outcome::Told(_) | Outcome::Unknown(_) => "It is not certain that this was saved.",
    })
}

pub fn run(mut app: App) {
    let Some(screen) = app.screen.take() else { return };
    let Some(keyboard) = app.keyboard.take() else { return rt::show(&screen, "Edit needs a keyboard.\n") };
    let place = app.line("change").map(Place::from);
    let beside = app.line(BESIDE).map(Place::from);
    let message = match place {
        None if app.argument.is_empty() => match practice() {
            Ok(text) => session(&screen, &keyboard, text, None),
            Err(error) => reason(error),
        },
        None => "Edit was not given a file.",
        Some(place) => match open(place, beside) {
            Ok((text, file)) => session(&screen, &keyboard, text, Some(file)),
            Err(why) => {
                rt::show(&screen, "I can't open it: ");
                rt::show(&screen, why);
                return rt::show(&screen, ".\n");
            }
        },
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

fn session(screen: &Screen, keyboard: &Keyboard, mut current: Editor, mut file: Option<File>) -> &'static str {
    let Ok(initial) = screen.size() else { return "Edit needs a screen." };
    let mut next = Some(initial);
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
                        return if file.is_some() {
                            "Screen failed. Unsaved changes are lost."
                        } else {
                            "Screen failed. Changes were not kept."
                        };
                    }
                }
                Err(Failure::Text(error)) => return reason(error),
            }
        }
        // After three spoiled attempts wait for and discard one key. This
        // bounds work per key even when another app writes continuously.
        let Ok(key) = keyboard.key() else {
            return if file.is_some() {
                "Edit stopped. Unsaved changes are lost."
            } else {
                "Edit stopped. Changes were not kept."
            };
        };
        // Another writer can have covered the text or a pending question
        // while the app was waiting. Never apply this key to unseen text.
        next = screen.size().ok();
        if drawn.is_none() || next != drawn {
            current.interrupted();
            continue;
        }
        if current.key(key) {
            return match file {
                None => "Practice ended. Nothing was kept.",
                Some(file) if file.version == NOTHING => "Nothing was saved, so there is no new file.",
                Some(_) if current.changed() => "Your last changes were not saved.",
                Some(file) if file.saved => "Your changes are saved.",
                Some(_) => "Nothing was changed.",
            };
        }
        if let Some(file) = file.as_mut().filter(|_| current.take_save()) {
            save(&mut current, file);
        }
        if let Some(file) = file.as_mut() {
            save_as(&mut current, file);
        }
    }
}
