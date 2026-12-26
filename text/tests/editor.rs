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
    let mut cells = [Letter('X'); 13];
    doc.window(2, 0, 6, 2, &mut cells).unwrap();
    assert_eq!(cells[..6], [Blank; 6]);
    assert_eq!(
        cells[6..],
        [Letter('?'), Protected, Protected, Tab, Letter('1'), Letter('2'), Letter('X')]
    );
    doc.window(0, 1, 3, 2, &mut cells).unwrap();
    assert_eq!(cells[..6], [Letter('b'), Letter('c'), Letter('d'), Blank, Blank, Blank]);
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
    assert_eq!(cells, [Cell::Letter('x'), Cell::Letter('z'), Cell::Blank]);
    doc.undo().unwrap();
    doc.undo().unwrap();
    assert_eq!(contents(&doc), raw);
    let mut empty = open(b"");
    assert_eq!(empty.insert(&vec![b'a'; PIECE + 1]), Err(Error::InsertTooLong));
    assert!(empty.is_empty());
}

#[test]
fn punctuation_leaves_printable_neighbours_editable() {
    for (ch, letter) in "’–…€“Яά".chars().map(|c| (c, true)).chain("Ɔ漢あア한🔒".chars().map(|c| (c, false))) {
        let raw = format!("n{ch}t");
        let mut doc = open(raw.as_bytes());
        let mut cells = [Cell::Blank; 3];
        doc.window(0, 0, 3, 1, &mut cells).unwrap();
        let middle = if letter { Cell::Letter(ch) } else { Cell::Protected };
        assert_eq!(cells, [Cell::Letter('n'), middle, Cell::Letter('t')], "{ch}");
        doc.seek(1).unwrap();
        assert!(doc.backspace().unwrap());
        assert_eq!(doc.delete(), if letter { Ok(true) } else { Err(Error::Protected) });
        if letter {
            assert_eq!(contents(&doc), b"t");
            assert!(doc.undo().unwrap());
        }
        doc.insert(b" ").unwrap();
        assert_eq!(contents(&doc), format!(" {ch}t").as_bytes());
    }
}

#[test]
fn known_edges() {
    // A complete non-ASCII scalar locks the preceding letter unless known.
    for (lo, hi) in [
        (0x80, 0x02ff),
        (0x0370, 0x0482),
        (0x048a, 0x052f),
        (0x1e00, 0x1fff),
        (0x2010, 0x2027),
        (0x2030, 0x205e),
        (0x20a0, 0x20cf),
        (0x2100, 0x2bff),
        (0x3041, 0x3096),
        (0x30a1, 0x30fa),
        (0x4e00, 0x9fff),
        (0xac00, 0xd7a3),
        (0x1f300, 0x1f3fa),
        (0x1f400, 0x1faff),
    ] {
        for (value, separate) in [(lo - 1, lo == 0x80), (lo, true), (hi, true), (hi + 1, false)] {
            let ch = char::from_u32(value).unwrap();
            let mut doc = open(format!("a{ch}").as_bytes());
            assert_eq!(doc.seek(1).is_ok(), separate, "U+{value:04X}");
            // DEL is a standalone ASCII control. All other outside values
            // above are unknown non-ASCII scalars, protected on both sides.
            let mut pair = open(format!("{ch}é").as_bytes());
            assert_eq!(pair.seek(ch.len_utf8()).is_ok(), separate, "U+{value:04X}");
        }
    }
}

#[test]
fn combining_and_malformed_prefixes() {
    let cases: &[(&[u8], bool)] = &[
        (b"\xcc\x80", true),
        (b"\xcd\xaf", true),
        (b"\xe2\x83\x9d", true),
        (b"\xef\xb8\x8f", true),
        (b"\xf3\xa0\x84\x80", true),
        (b"\xe0\xa0\x80", true),
        (b"\xf0\x90\x80\x80", true),
        (b"\xe0\x9f\xbf", false),
        (b"\xf0\x8f\xbf\xbf", false),
        (b"\xed\xbf\xbf", false),
        (b"\xe2\x80\xae", true), // U+202E
        (b"\xe2\x81\xa0", true), // U+2060
        (b"\xe3\x82\x99", true), // U+3099
        (b"\xcb\xbf", false),
        (b"\xcc!", false),
        (b"\xe2\x83", false),
        (b"\xff", false),
        (b"\xe0\x80\x80", false),
        (b"\xed\xa0\x80", false),
        (b"\xf0\x80\x80\x80", false),
        (b"\xf4\x90\x80\x80", false),
        (b"\xf5\x80\x80\x80", false),
    ];
    for &(bytes, locks) in cases {
        let raw = [b"a".as_slice(), bytes, b"b"].concat();
        let mut doc = open(&raw);
        assert_eq!(doc.seek(1), if locks { Err(Error::InsideUnit) } else { Ok(()) }, "{bytes:x?}");
        doc.move_cursor(Start);
        assert_eq!(doc.delete(), if locks { Err(Error::Protected) } else { Ok(true) });
        if !locks {
            doc.undo().unwrap();
        }
        doc.seek(1 + bytes.len()).unwrap();
        assert!(doc.delete().unwrap());
        assert_eq!(contents(&doc), &raw[..raw.len() - 1]);
        let mut leading = open(bytes);
        assert_eq!(leading.insert(b"x"), if locks { Err(Error::WouldJoin) } else { Ok(()) });
    }
}

#[test]
fn separators_do_not_absorb_marks() {
    for sep in [b"\n".as_slice(), b"\r", b"\r\n", b"\t"] {
        for back in [false, true] {
            for prefix in [b"a".as_slice(), b""] {
                let raw = [prefix, sep, b"\xcc\x81b"].concat();
                let mut doc = open(&raw);
                doc.seek(prefix.len()).unwrap();
                if back {
                    doc.move_cursor(Right);
                    assert_eq!(doc.cursor(), prefix.len() + sep.len());
                }
                let result = if back { doc.backspace() } else { doc.delete() };
                if prefix.is_empty() {
                    assert_eq!(result, Ok(true));
                    assert_eq!(contents(&doc), b"\xcc\x81b");
                    assert!(doc.undo().unwrap());
                } else {
                    assert_eq!(result, Err(Error::WouldJoin));
                    assert_eq!(doc.edits(), 0);
                }
                assert_eq!(contents(&doc), raw);
            }
        }
    }
}

#[test]
fn one_byte_left_rejects_whole_batch_and_keeps_redo() {
    let prefix = vec![b'x'; LIMIT - 1];
    let mut loader = Loader::new().unwrap();
    loader.push(&prefix).unwrap();
    assert_eq!(loader.push(b"AB"), Err(Error::TooLarge));
    loader.push(b"Z").unwrap();
    let mut doc = loader.finish();
    let mut expected = prefix.clone();
    expected.push(b'Z');
    assert_eq!(contents(&doc), expected);
    doc.move_cursor(Finish);
    assert!(doc.backspace().unwrap());
    doc.insert(b"A").unwrap();
    assert!(doc.undo().unwrap());
    let before = (doc.edits(), doc.version(), doc.cursor());
    assert_eq!(doc.insert(b"BC"), Err(Error::TooLarge));
    assert_eq!((doc.edits(), doc.version(), doc.cursor()), before);
    assert_eq!(contents(&doc), prefix);
    assert!(doc.redo().unwrap());
    expected[LIMIT - 1] = b'A';
    assert_eq!(contents(&doc), expected);
    assert!(doc.undo().unwrap());
    doc.insert(b"B").unwrap();
    expected[LIMIT - 1] = b'B';
    assert_eq!(contents(&doc), expected);
}

#[test]
fn every_single_byte() {
    for byte in 0..=255u8 {
        let mut doc = open(&[byte]);
        let expected = match byte {
            32..=126 => Cell::Letter(byte as char),
            9 => Cell::Tab,
            10 | 13 => Cell::Blank,
            _ => Cell::Protected,
        };
        let mut cells = [Cell::Letter('\0')];
        doc.window(0, 0, 1, 1, &mut cells).unwrap();
        assert_eq!(cells[0], expected, "{byte}");
        if expected == Cell::Protected {
            assert_eq!(doc.delete(), Err(Error::Protected));
            assert_eq!(doc.insert(&[byte]), Err(Error::CannotDisplay));
            assert_eq!(doc.edits(), 0);
        } else {
            assert!(doc.delete().unwrap());
            assert!(doc.is_empty());
            doc.insert(&[byte]).unwrap();
        }
        assert_eq!(contents(&doc), [byte]);
    }
}

#[test]
fn only_separate_two_known_scalars() {
    // An extra continuation or a lone lead makes the suffix incomplete.
    for left in [b"\xc3\xa9\x80".as_slice(), b"\xc3", b"\xff", b"\x80\x80\x80\x80"] {
        let raw = [left, b"x\xc3\xa9"].concat();
        let mut doc = open(&raw);
        doc.seek(left.len()).unwrap();
        assert_eq!(doc.delete(), Err(Error::WouldJoin));
        assert_eq!(contents(&doc), raw);
    }
    let cases: &[(&str, &[usize])] = &[
        ("\u{1f469}\u{200d}\u{1f4bb}", &[0, 11]),
        ("\u{1100}\u{ac00}", &[0, 6]),
        ("\u{0600}é", &[0, 4]),
        ("\u{1f1ec}\u{1f1e7}", &[0, 8]),
        ("\u{1f44d}\u{1f3fd}", &[0, 8]),
        ("été", &[0, 2, 3, 5]),
        ("мир", &[0, 2, 4, 6]),
        ("e\u{301}é", &[0, 5]),
        ("🔒🔒", &[0, 4, 8]),
        ("é€Я🔒", &[0, 2, 5, 7, 11]),
    ];
    for &(s, stops) in cases {
        let mut doc = open(s.as_bytes());
        for at in 0..=doc.len() {
            let expected = if stops.contains(&at) { Ok(()) } else { Err(Error::InsideUnit) };
            assert_eq!(doc.seek(at), expected, "{s:?} at {at}");
        }
        for &at in stops.iter().rev().skip(1) {
            doc.move_cursor(Left);
            assert_eq!(doc.cursor(), at);
        }
        for &at in &stops[1..] {
            doc.move_cursor(Right);
            assert_eq!(doc.cursor(), at);
        }
    }
    let mut doc = open("été".as_bytes());
    doc.seek(2).unwrap();
    assert!(doc.delete().unwrap());
    assert_eq!(contents(&doc), "éé".as_bytes());
    let mut cells = [Cell::Blank; 2];
    doc.window(0, 0, 2, 1, &mut cells).unwrap();
    assert_eq!(cells, [Cell::Letter('é'); 2]);
    assert!(doc.undo().unwrap());
    assert_eq!(contents(&doc), "été".as_bytes());
}

#[test]
fn enter_at_every_stop_of_mixed_lines() {
    let raw = b"abc\r\nXYZ\rb\nc\n\r\nend";
    // Expected terminator on each line, including the unterminated last one.
    for (line, (start, end, ending)) in [
        (0, 3, b"\r\n".as_slice()),
        (5, 8, b"\r"),
        (9, 10, b"\n"),
        (11, 12, b"\n"),
        (13, 13, b"\r\n"),
        (15, 18, b"\r\n"),
    ]
    .into_iter()
    .enumerate()
    {
        for at in start..=end {
            let mut doc = open(raw);
            doc.seek(at).unwrap();
            let inserted = if at == 9 { b"\r".as_slice() } else { ending };
            doc.newline().unwrap();
            assert_eq!(contents(&doc), [&raw[..at], inserted, &raw[at..]].concat());
            assert_eq!(doc.position(), (line + 1, 0));
            doc.move_cursor(Finish);
            assert_eq!(doc.position().0, 6);
            assert!(doc.undo().unwrap());
            assert_eq!(doc.cursor(), at);
            assert_eq!(contents(&doc), raw);
            assert!(!doc.undo().unwrap());
            assert!(doc.redo().unwrap());
            assert_eq!(doc.position(), (line + 1, 0));
        }
    }
    let mut empty = open(b"");
    empty.newline().unwrap();
    assert_eq!(contents(&empty), b"\n");
}

#[test]
fn each_letter_of_the_font_is_one_that_can_be_edited() {
    for (letter, _) in font::all().filter(|(c, _)| !c.is_ascii()) {
        let raw = format!("a{letter}{letter}b");
        let mut doc = open(raw.as_bytes());
        let mut cells = [Cell::Blank; 4];
        doc.window(0, 0, 4, 1, &mut cells).unwrap();
        assert_eq!(cells, [Cell::Letter('a'), Cell::Letter(letter), Cell::Letter(letter), Cell::Letter('b')]);
        doc.move_cursor(Right);
        doc.move_cursor(Right);
        assert!(doc.backspace().unwrap());
        assert_eq!(contents(&doc), format!("a{letter}b").as_bytes());
        assert!(doc.undo().unwrap());
        assert_eq!(contents(&doc), raw.as_bytes());
        // With a mark on it that the font can't draw, it is hidden and stays.
        let raw = format!("{letter}\u{301}");
        let mut doc = open(raw.as_bytes());
        doc.window(0, 0, 2, 1, &mut cells).unwrap();
        assert_eq!(cells[..2], [Cell::Protected, Cell::Blank], "{letter}");
        assert_eq!(doc.delete(), Err(Error::Protected));
    }
    // Taking the letter out must not give its mark, or half a letter, to the one before.
    for raw in ["x é\u{301}".as_bytes(), b"\xc3 \xa9"] {
        let mut doc = open(raw);
        doc.seek(1).unwrap();
        if raw[0] == b'x' {
            assert!(doc.delete().unwrap());
        } else {
            assert_eq!(doc.delete(), Err(Error::WouldJoin));
        }
    }
}
