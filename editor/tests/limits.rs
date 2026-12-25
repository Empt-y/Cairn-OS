use abi::{
    key,
    row::{self, cell},
};
use editor::{Editor, Failure, QUIT, REDO, UNDO};
use std::{hint::black_box, time::Instant};
use text::{Error, Loader, LIMIT};

fn open(raw: &[u8]) -> Editor {
    let mut loader = Loader::new().unwrap();
    for piece in raw.chunks(8191) {
        loader.push(piece).unwrap();
    }
    Editor::new(loader).unwrap()
}

fn draw(e: &mut Editor) {
    e.picture((80, 25), |_, cells, cursor| {
        black_box((cells, cursor));
        true
    })
    .unwrap();
}

#[test]
fn full_line_storage_and_key_time() {
    let mut e = open(&vec![b'x'; LIMIT]);
    let allocated = e.allocated();
    let largest = (row::MAX_COLUMNS, 2 + text::WINDOW_CELLS / row::MAX_COLUMNS);
    let mut rows = 0;
    e.picture(largest, |_, cells, _| {
        rows += 1;
        assert_eq!(cells.len(), largest.0);
        true
    })
    .unwrap();
    assert_eq!(rows, largest.1);
    assert!(!e.key(key::END));
    draw(&mut e);
    assert_eq!(e.document().cursor(), LIMIT);
    assert!(!e.key(b'a'));
    let mut message = String::new();
    e.picture((80, 25), |y, cells, _| {
        if y == 23 {
            message = cells.iter().map(|&c| row::code(c) as u8 as char).collect();
        }
        true
    })
    .unwrap();
    assert!(message.starts_with("Text would exceed"));
    assert!(!e.changed());
    let mut times = Vec::new();
    for _ in 0..8 {
        for k in [key::BACKSPACE, b'x'] {
            let start = Instant::now();
            assert!(!e.key(k));
            draw(&mut e);
            times.push(start.elapsed());
        }
    }
    times.sort();
    println!(
        "16 EOF backspace/insert + picture, 80x25, median {:?}, max {:?}, debug assertions {}",
        times[8],
        times[15],
        cfg!(debug_assertions)
    );
    assert_eq!(e.document().len(), LIMIT);
    assert_eq!(e.allocated(), allocated);
    println!(
        "maximum view {largest:?}, text heap {}, editor heap total {allocated}, stack object {}",
        e.document().allocated(),
        size_of::<Editor>()
    );
    assert!(allocated + size_of::<Editor>() <= 2_500_000);
}

#[test]
fn full_multiline_and_broken_documents() {
    let bytes = b"ab\r\n".repeat(LIMIT / 4);
    let mut lines = open(&bytes);
    draw(&mut lines);
    assert!(!lines.key(key::PAGE_DOWN));
    assert_eq!(lines.document().cursor(), 22 * 4);
    draw(&mut lines);
    assert!(!lines.key(key::PAGE_UP));
    assert_eq!(lines.document().cursor(), 0);
    drop(lines);
    let mut broken = open(&vec![0xff; LIMIT]);
    let mut first = None;
    broken
        .picture((40, 4), |y, r, _| {
            if y == 0 {
                first = Some(r[0]);
            }
            true
        })
        .unwrap();
    assert_eq!(first, Some(cell('?', row::BAD)));
    assert!(!broken.key(key::DELETE));
    assert!(!broken.changed());
    draw(&mut broken);
    assert!(!broken.key(key::RIGHT));
    assert_eq!(broken.document().cursor(), LIMIT);
    assert!(!broken.key(key::BACKSPACE));
    assert!(broken.document().pieces().flatten().all(|&b| b == 0xff));
}

#[test]
fn every_size_and_failed_picture() {
    let mut e = open(b"abc");
    for width in 1..=120 {
        for height in 1..=67 {
            let mut count = 0;
            e.picture((width, height), |y, r, c| {
                assert_eq!(y, count);
                count += 1;
                assert_eq!(r.len(), width);
                assert_eq!(c, if width >= 40 && height >= 4 { Some((0, 0)) } else { None });
                true
            })
            .unwrap();
            assert_eq!(count, height);
            e.picture((width, height), |_, _, _| panic!("resent unchanged row")).unwrap();
            if width < 40 || height < 4 {
                assert!(!e.key(b'k'));
                assert!(!e.changed());
                assert!(e.key(QUIT));
            }
        }
    }
    for size in [(0, 20), (80, 0), (121, 12), (80, usize::MAX)] {
        assert_eq!(e.picture(size, |_, _, _| panic!()), Err(Failure::Text(Error::BadWindow)));
    }
    assert_eq!(e.picture((80, 10), |y, _, _| y != 3), Err(Failure::Output));
    assert!(!e.key(b'!'));
    assert!(!e.changed());
    let mut rows = 0;
    e.picture((80, 10), |_, _, _| {
        rows += 1;
        true
    })
    .unwrap();
    assert_eq!(rows, 10);
}

#[test]
fn undo_every_step_and_confirm_quit() {
    let mut e = open(b"");
    draw(&mut e);
    for i in 1..=512 {
        assert!(!e.key(b'a'));
        draw(&mut e);
        assert!(e.changed());
        assert_eq!(e.document().len(), i);
    }
    for i in (0..512).rev() {
        assert!(!e.key(UNDO));
        draw(&mut e);
        assert_eq!(e.document().len(), i);
        assert_eq!(e.changed(), i != 0);
    }
    assert!(!e.key(REDO));
    draw(&mut e);
    for cancel in [b'n', b'Y', key::ESCAPE, QUIT, b'x'] {
        assert!(!e.key(QUIT));
        draw(&mut e);
        assert!(!e.key(cancel));
        assert_eq!(e.document().len(), 1);
        draw(&mut e);
    }
    e.picture((1, 1), |_, _, _| true).unwrap();
    assert!(!e.key(QUIT));
    e.picture((1, 1), |_, _, c| {
        assert_eq!(c, None);
        true
    })
    .unwrap();
    assert!(e.key(b'y'));
}

#[test]
fn protected_line_key_time() {
    let runs = if cfg!(debug_assertions) { 2 } else { 16 };
    for raw in [b"\xc3\xa9".repeat(LIMIT / 2), vec![0xff; LIMIT]] {
        let mut e = open(&raw);
        draw(&mut e);
        assert!(!e.key(key::END));
        draw(&mut e);
        let mut refused = Vec::new();
        for _ in 0..runs {
            let start = Instant::now();
            assert!(!e.key(key::BACKSPACE));
            draw(&mut e);
            refused.push(start.elapsed());
        }
        assert_eq!(e.document().cursor(), LIMIT);
        assert_eq!(e.document().edits(), 0);
        refused.sort();
        drop(e);
        // Keep the same total length with an editable two-byte tail.
        let mut mixed = raw;
        mixed[LIMIT - 2..].copy_from_slice(b"xx");
        let mut e = open(&mixed);
        draw(&mut e);
        assert!(!e.key(key::END));
        draw(&mut e);
        let mut times = Vec::new();
        for _ in 0..runs / 2 {
            for k in [key::BACKSPACE, b'x'] {
                let start = Instant::now();
                assert!(!e.key(k));
                draw(&mut e);
                times.push(start.elapsed());
            }
        }
        times.sort();
        assert_eq!(e.document().edits(), runs as u64);
        assert!(e.document().pieces().flatten().eq(mixed.iter()));
        println!("lead {:02x} {runs} EOF keys + picture, 80x25, refusal median {:?} max {:?}, edited tail median {:?} max {:?}",
            mixed[0],refused[runs/2],refused[runs-1],times[runs/2],times[runs-1]);
    }
}

#[test]
fn navigation_and_corrections() {
    let mut e = open(b"abc\r\nx\nabcdef");
    draw(&mut e);
    for (k, at) in [
        (key::END, 3),
        (key::DOWN, 6),
        (key::DOWN, 10),
        (key::UP, 6),
        (key::UP, 3),
        (key::HOME, 0),
        (key::RIGHT, 1),
        (key::RIGHT, 2),
        (key::LEFT, 1),
        (key::ESCAPE, 1),
        (key::DELETE, 1),
        (b'B', 2),
        (key::TAB, 3),
        (key::ENTER, 4),
        (key::BACKSPACE, 3),
        (UNDO, 4),
        (REDO, 3),
    ] {
        assert!(!e.key(k));
        draw(&mut e);
        assert_eq!(e.document().cursor(), at, "key {k}");
    }
    assert!(e.document().pieces().flatten().eq(b"aB\tc\r\nx\nabcdef".iter()));
}
