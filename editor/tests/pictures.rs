use abi::{
    key,
    row::{self, Cell, BLANK},
};
use editor::{reason, Editor, QUIT};
use text::{Error, Loader};

fn open(bytes: &[u8]) -> Editor {
    let mut loader = Loader::new().unwrap();
    loader.push(bytes).unwrap();
    Editor::new(loader).unwrap()
}

struct Picture {
    width: usize,
    rows: Vec<Vec<Cell>>,
    cursor: Option<(usize, usize)>,
}

impl Picture {
    fn new(w: usize, h: usize) -> Self {
        Self { width: w, rows: vec![vec![u32::MAX; w]; h], cursor: None }
    }

    fn draw(&mut self, e: &mut Editor) {
        e.picture((self.width, self.rows.len()), |y, line, c| {
            self.rows[y].copy_from_slice(line);
            self.cursor = c;
            true
        })
        .unwrap();
    }

    fn check(&self, labels: &[(usize, &str, u8)], cursor: Option<(usize, usize)>) {
        let mut expected = vec![vec![BLANK; self.width]; self.rows.len()];
        for &(y, s, color) in labels {
            for (out, ch) in expected[y].iter_mut().zip(s.chars()) {
                *out = row::cell(ch, color);
            }
        }
        assert_eq!(self.cursor, cursor);
        for (y, row) in self.rows.iter().enumerate() {
            assert_eq!(row, &expected[y], "row {y}");
        }
    }
}

#[test]
fn interrupted_small_question_is_cancelled() {
    let mut e = open(b"A");
    let mut p = Picture::new(80, 10);
    p.draw(&mut e);
    e.key(b'x');
    let mut small = Picture::new(36, 3);
    small.draw(&mut e);
    assert!(!e.key(QUIT));
    small.draw(&mut e);
    small.check(&[(0, "y/n? Leave without keeping changes?", 3)], None);
    e.interrupted();
    small.draw(&mut e);
    small.check(&[(0, "40x4 needed. Key ignored. Ctrl+Q leaves.", 3)], None);
    assert!(!e.key(b'y'));
}

#[test]
fn exact_quit_and_return_after_refusal() {
    let mut e = open(b"A");
    let mut p = Picture::new(80, 10);
    p.draw(&mut e);
    e.key(b'x');
    p.draw(&mut e);
    let mut small = Picture::new(36, 3);
    small.draw(&mut e);
    small.check(&[(0, "40x4 needed. Ctrl+Q leaves.", 4)], None);
    e.key(QUIT);
    small.draw(&mut e);
    small.check(&[(0, "y/n? Leave without keeping changes?", 3)], None);
    e.key(b'N');
    p.draw(&mut e);
    assert!(!e.key(QUIT));
    p.draw(&mut e);
    for k in [0, b' ', b'x', QUIT, key::ENTER, key::LEFT] {
        assert!(!e.key(k));
        p.draw(&mut e);
        p.check(
            &[(0, "xA", 0), (8, "Leave? Your changes are not kept. y/n", 3), (9, "Line 1 Col 2  changed", 0)],
            None,
        );
    }
    assert!(!e.key(key::ESCAPE));
    p.draw(&mut e);
    p.check(
        &[(0, "xA", 0), (8, "Ctrl+Q leave  Ctrl+Z undo  Ctrl+Y redo", 1), (9, "Line 1 Col 2  changed", 0)],
        Some((1, 0)),
    );
    assert!(!e.key(editor::REDO));
    p.draw(&mut e);
    p.check(&[(0, "xA", 0), (8, "Nothing more to redo.", 3), (9, "Line 1 Col 2  changed", 0)], Some((1, 0)));
    assert!(!e.key(QUIT));
    p.draw(&mut e);
    assert!(!e.key(b'n'));
    p.draw(&mut e);
    p.check(
        &[(0, "xA", 0), (8, "Ctrl+Q leave  Ctrl+Z undo  Ctrl+Y redo", 1), (9, "Line 1 Col 2  changed", 0)],
        Some((1, 0)),
    );
}

#[test]
fn every_reason_fits() {
    use Error::*;
    for (error, expected) in [
        (NoMemory, "Cannot open. Not enough memory."),
        (TooLarge, "Text would exceed the 1 MB limit."),
        (InsertTooLong, "Cannot insert that much at once."),
        (CannotDisplay, "Cannot insert an unseen character."),
        (Protected, "Cannot delete protected text."),
        (WouldJoin, "Edit would join letters or line ends."),
        (InsideUnit, "Cannot move inside a character."),
        (Outside, "Cannot move past the text."),
        (BadWindow, "Cannot draw. Invalid window size."),
        (CounterFull, "Edit refused. Change counter is full."),
    ] {
        assert_eq!(reason(error), expected);
        assert!(expected.len() <= 40 && expected.is_ascii());
    }
}

#[test]
fn eight_earlier_cells_visible_in_both_directions() {
    let mut raw: Vec<_> = (0..184).map(|i| b'a' + (i % 26) as u8).collect();
    raw.extend(b"\nshort\n\n");
    let mut e = open(&raw);
    let mut p = Picture::new(80, 6);
    p.draw(&mut e);
    for k in [key::RIGHT, key::LEFT] {
        for _ in 0..184 {
            assert!(!e.key(k));
            p.draw(&mut e);
            let at = e.document().cursor();
            let (x, y) = p.cursor.unwrap();
            assert_eq!(y, 0);
            if at < 79 {
                assert_eq!(x, at);
            }
            if x < at {
                assert_eq!(p.rows[0][0], row::cell('<', 2));
                assert_eq!(p.rows[1][0], row::cell('<', 2));
                assert_eq!(p.rows[2][0], BLANK);
                assert!(x >= 9);
            }
            for i in 1..=at.min(8) {
                assert_eq!(p.rows[0][x - i], row::cell(raw[at - i] as char, 0));
            }
            if at < 184 {
                assert_eq!(p.rows[0][x], row::cell(raw[at] as char, 0));
            }
            if at - x + 80 < 184 {
                assert_eq!(p.rows[0][79], row::cell('+', 2));
            }
        }
    }
}
