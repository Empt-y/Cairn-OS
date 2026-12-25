use text::{
    Cell, Document, Error, Loader, Motion::*, HISTORY_BYTES, HISTORY_STEPS, LIMIT, PIECE, WINDOW_CELLS,
};

#[test]
fn entirely_protected_document() {
    let raw = vec![0xff; LIMIT];
    let mut doc = open(&raw);
    let mut cells = [Cell::Blank; 2];
    doc.window(0, 0, 2, 1, &mut cells).unwrap();
    assert_eq!(cells, [Cell::Protected, Cell::Blank]);
    assert_eq!(doc.seek(LIMIT - 1), Err(Error::InsideUnit));
    assert_eq!(doc.delete(), Err(Error::Protected));
    doc.move_cursor(Right);
    assert_eq!(doc.cursor(), LIMIT);
    assert_eq!(doc.backspace(), Err(Error::Protected));
    doc.move_cursor(Left);
    assert_eq!(doc.cursor(), 0);
    assert!(doc.pieces().flatten().eq(raw.iter()));
}

fn open(bytes: &[u8]) -> Document {
    let mut loader = Loader::new().unwrap();
    loader.push(bytes).unwrap();
    loader.finish()
}

fn contents(doc: &Document) -> Vec<u8> {
    doc.pieces().flatten().copied().collect()
}

#[test]
fn t06_split_everywhere() {
    // Include an actual '?' as well as characters displayed with a marker.
    let raw = b"?\0\r\n\xffA\nbe\xcc\x81\xcc\x82!\r\t\xf0\x9f\x98\x80\nlast";
    for split in 0..=raw.len() {
        let mut reader = Loader::new().unwrap();
        reader.push(&raw[..split]).unwrap();
        reader.push(&[]).unwrap();
        reader.push(&raw[split..]).unwrap();
        let mut doc = reader.finish();
        doc.move_cursor(Finish);
        doc.move_cursor(Home);
        doc.insert(b"new ").unwrap();
        let mut expected = raw.to_vec();
        expected.splice(raw.len() - 4..raw.len() - 4, *b"new ");
        assert_eq!(contents(&doc), expected);
        assert!(doc.undo().unwrap());
        assert_eq!(contents(&doc), raw);
        assert!(doc.redo().unwrap());
        assert_eq!(contents(&doc), expected);
    }
}

#[test]
fn opaque_units_and_their_neighbours() {
    let mut doc = open(b"x\xffy\0e\xcc\x81!\xc3\xa9");
    doc.move_cursor(Right);
    assert_eq!(doc.cursor(), 1);
    doc.backspace().unwrap();
    doc.insert(b"X").unwrap();
    assert_eq!(doc.delete(), Err(Error::Protected));
    doc.move_cursor(Right);
    assert_eq!(doc.backspace(), Err(Error::Protected));
    doc.delete().unwrap();
    doc.insert(b"Y").unwrap();
    assert_eq!(doc.delete(), Err(Error::Protected)); // NUL
    doc.move_cursor(Right);
    assert_eq!(doc.cursor(), 4);
    assert_eq!(doc.delete(), Err(Error::Protected)); // base plus accent
    assert_eq!(doc.seek(5), Err(Error::InsideUnit));
    assert_eq!(doc.seek(6), Err(Error::InsideUnit));
    assert_eq!(doc.cursor(), 4);
    doc.move_cursor(Right);
    assert_eq!(doc.cursor(), 7);
    assert_eq!(doc.backspace(), Err(Error::Protected));
    assert_eq!(doc.seek(9), Err(Error::InsideUnit));
    assert_eq!(doc.insert(b"\0"), Err(Error::CannotDisplay));
    assert_eq!(doc.insert("é".as_bytes()), Err(Error::CannotDisplay));
    assert_eq!(contents(&doc), b"X\xffY\0e\xcc\x81!\xc3\xa9");
    assert_eq!(doc.edits(), 4);

    // Deleting this separator would turn two malformed bytes into valid text.
    let mut split = open(b"\xc3X\xa9");
    split.move_cursor(Right);
    assert_eq!(split.delete(), Err(Error::WouldJoin));
    assert_eq!(contents(&split), b"\xc3X\xa9");
    let mut leading = open(b"\xcc\x81");
    assert_eq!(leading.insert(b"a"), Err(Error::WouldJoin));
}

#[test]
fn crlf_is_one_step_and_never_forms_by_accident() {
    let mut doc = open(b"\r\n\rX\n");
    assert_eq!(doc.seek(1), Err(Error::InsideUnit));
    assert_eq!(doc.seek(usize::MAX), Err(Error::Outside));
    doc.move_cursor(Right);
    assert_eq!(doc.cursor(), 2);
    doc.move_cursor(Left);
    assert_eq!(doc.cursor(), 0);
    doc.delete().unwrap();
    assert_eq!(contents(&doc), b"\rX\n");
    doc.move_cursor(Right);
    assert_eq!(doc.insert(b"\n"), Err(Error::WouldJoin));
    assert_eq!(doc.delete(), Err(Error::WouldJoin));
    doc.move_cursor(Right);
    assert_eq!(doc.backspace(), Err(Error::WouldJoin));
    assert_eq!(doc.insert(b"\r"), Err(Error::WouldJoin));
    assert_eq!(doc.cursor(), 2);
    doc.undo().unwrap();
    assert_eq!(contents(&doc), b"\r\n\rX\n");
    doc.move_cursor(Right);
    doc.backspace().unwrap();
    assert_eq!(contents(&doc), b"\rX\n");
    doc.undo().unwrap();
    assert_eq!(doc.cursor(), 2);
    doc.insert(b"\r\n").unwrap();
    assert_eq!(contents(&doc), b"\r\n\r\n\rX\n");
}

#[test]
fn navigation_and_window() {
    use Cell::*;
    let mut doc = open(b"abcdef\r\nx\n\r?\0e\xcc\x81\t12\r");
    doc.move_cursor(End);
    assert_eq!(doc.position(), (0, 6));
    for location in [(1, 1), (2, 0), (3, 6), (4, 0), (4, 0)] {
        doc.move_cursor(Down);
        assert_eq!(doc.position(), location);
    }
    doc.move_cursor(Up);
    assert_eq!(doc.position(), (3, 6));
    doc.move_cursor(Home);
    doc.move_cursor(Right);
    doc.move_cursor(Up);
    doc.move_cursor(Up);
    doc.move_cursor(Up);
    assert_eq!(doc.position(), (0, 1));
    doc.move_cursor(Up);
    assert_eq!(doc.position(), (0, 1));
    let mut cells = [Letter(b'X'); 13];
    doc.window(2, 0, 6, 2, &mut cells).unwrap();
    assert_eq!(cells[..6], [Blank; 6]);
    assert_eq!(
        cells[6..],
        [Letter(b'?'), Protected, Protected, Tab, Letter(b'1'), Letter(b'2'), Letter(b'X')]
    );
    doc.window(0, 1, 3, 2, &mut cells).unwrap();
    assert_eq!(cells[..6], [Letter(b'b'), Letter(b'c'), Letter(b'd'), Blank, Blank, Blank]);
    doc.window(3, 2, 2, 1, &mut cells).unwrap();
    assert_eq!(cells[..2], [Protected, Tab]);
    doc.window(usize::MAX, usize::MAX, 2, 1, &mut cells).unwrap();
    assert_eq!(cells[..2], [Blank; 2]);
    let original = cells;
    doc.window(0, 0, 0, usize::MAX, &mut cells).unwrap();
    for (w, h) in [(7, 2), (usize::MAX, 2), (1, WINDOW_CELLS + 1)] {
        assert_eq!(doc.window(0, 0, w, h, &mut cells), Err(Error::BadWindow));
    }
    assert_eq!(cells, original);
}

#[test]
fn revisions_survive_undo_and_branch() {
    let mut doc = open(b"");
    assert!(!doc.delete().unwrap());
    assert!(!doc.backspace().unwrap());
    assert!(!doc.undo().unwrap());
    assert!(!doc.redo().unwrap());
    doc.insert(b"").unwrap();
    assert_eq!((doc.version(), doc.edits()), (0, 0));
    doc.insert(b"word").unwrap();
    let saved = doc.version();
    doc.move_cursor(Start);
    doc.delete().unwrap();
    let abandoned = doc.version();
    doc.move_cursor(Finish);
    assert!(doc.undo().unwrap());
    assert_eq!((doc.cursor(), doc.version()), (0, saved));
    assert_eq!(doc.insert(b"\x1b"), Err(Error::CannotDisplay));
    assert!(doc.redo().unwrap());
    assert_eq!(doc.version(), abandoned);
    assert_eq!(contents(&doc), b"ord");
    doc.undo().unwrap();
    doc.insert(b"s").unwrap();
    assert_ne!(doc.version(), abandoned);
    assert!(!doc.redo().unwrap());
    assert_eq!(doc.edits(), 6);
    assert_eq!(contents(&doc), b"sword");
}

#[test]
fn both_history_limits_and_wrapped_payload() {
    let mut doc = open(b"");
    for _ in 0..HISTORY_STEPS + 7 {
        doc.insert(b"a").unwrap();
    }
    for _ in 0..HISTORY_STEPS {
        assert!(doc.undo().unwrap());
    }
    assert!(!doc.undo().unwrap());
    assert_eq!(doc.len(), 7);
    for _ in 0..HISTORY_STEPS {
        assert!(doc.redo().unwrap());
    }
    assert_eq!(doc.len(), HISTORY_STEPS + 7);
    // A non-divisor of the byte capacity makes individual records straddle the seam.
    let size = PIECE - 1;
    let count = HISTORY_BYTES / size;
    let mut doc = open(b"");
    for n in 0..12 {
        doc.insert(&vec![b'A' + n; size]).unwrap();
    }
    for _ in 0..count {
        assert!(doc.undo().unwrap());
    }
    assert!(!doc.undo().unwrap());
    assert_eq!(doc.len(), (12 - count) * size);
    for _ in 0..count {
        assert!(doc.redo().unwrap());
    }
    assert!(!doc.redo().unwrap());
    for (n, chunk) in contents(&doc).chunks(size).enumerate() {
        assert!(chunk.iter().all(|b| *b == b'A' + n as u8));
    }
    doc.undo().unwrap();
    doc.insert(b"branch").unwrap();
    assert!(!doc.redo().unwrap());
    assert!(contents(&doc).ends_with(b"branch"));
}

#[test]
fn full_document_long_line_and_piece_limits() {
    let mut raw = vec![b'x'; LIMIT];
    raw[PIECE - 1..PIECE + 1].copy_from_slice(b"\r\n");
    let mut loader = Loader::new().unwrap();
    assert_eq!(loader.push(&vec![b'!'; LIMIT + 1]), Err(Error::TooLarge));
    for slice in raw.chunks(8191) {
        loader.push(slice).unwrap();
    }
    assert_eq!(loader.push(b"!"), Err(Error::TooLarge));
    let mut doc = loader.finish();
    assert_eq!(doc.len(), 1_048_576);
    assert_eq!(doc.insert(b"y"), Err(Error::TooLarge));
    assert_eq!(doc.edits(), 0);
    let mut offset = 0;
    for slice in doc.pieces() {
        assert!(slice.len() <= 56 * 1024);
        assert_eq!(slice, &raw[offset..offset + slice.len()]);
        offset += slice.len();
    }
    assert_eq!(offset, LIMIT);
    doc.move_cursor(Finish);
    assert_eq!(doc.position(), (1, LIMIT - PIECE - 1));
    doc.move_cursor(Up);
    assert_eq!(doc.cursor(), PIECE - 1);
    doc.move_cursor(Down);
    assert_eq!(doc.cursor(), LIMIT);
    doc.backspace().unwrap();
    doc.insert(b"z").unwrap();
    let mut cells = [Cell::Blank; 3];
    doc.window(1, LIMIT - PIECE - 3, 3, 1, &mut cells).unwrap();
    assert_eq!(cells, [Cell::Letter(b'x'), Cell::Letter(b'z'), Cell::Blank]);
    doc.undo().unwrap();
    doc.undo().unwrap();
    assert_eq!(contents(&doc), raw);
    let mut empty = open(b"");
    assert_eq!(empty.insert(&vec![b'a'; PIECE + 1]), Err(Error::InsertTooLong));
    assert!(empty.is_empty());
}
