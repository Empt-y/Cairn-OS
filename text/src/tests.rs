extern crate std;

use super::*;
use core::mem::{size_of, size_of_val};

#[test]
fn every_failed_reservation_returns_no_memory() {
    // Capacity overflow exercises the real try_reserve_exact error path.
    for sizes in [
        (usize::MAX, HISTORY_STEPS, HISTORY_BYTES),
        (LIMIT, usize::MAX, HISTORY_BYTES),
        (LIMIT, HISTORY_STEPS, usize::MAX),
    ] {
        assert!(matches!(Loader::reserve(sizes.0, sizes.1, sizes.2), Err(Error::NoMemory)));
    }
}

#[test]
fn counter_exhaustion_is_atomic() {
    let mut doc = Loader::new().unwrap().finish();
    doc.insert(b"A").unwrap();
    doc.edits = u64::MAX - 1;
    doc.insert(b"B").unwrap();
    assert_eq!(doc.undo(), Err(Error::CounterFull));
    assert_eq!(doc.insert(b"C"), Err(Error::CounterFull));
    assert_eq!(doc.backspace(), Err(Error::CounterFull));
    assert_eq!(doc.cursor(), 2);
    assert_eq!(doc.version(), u64::MAX);
    assert_eq!(doc.bytes, b"AB");
}

#[test]
fn peak_storage() {
    // Count actual vector capacities, not lengths. The only reservations are
    // in Loader::new. Charge the caller for a maximum window AND an I/O piece.
    let mut loader = Loader::new().unwrap();
    let reserved = loader.bytes.capacity() + loader.history.allocated();
    let batch = HISTORY_BYTES / HISTORY_STEPS;
    let piece = alloc::vec![b'x'; PIECE];
    let mut left = LIMIT - HISTORY_BYTES;
    while left > 0 {
        let n = left.min(PIECE);
        loader.push(&piece[..n]).unwrap();
        left -= n;
    }
    let mut doc = loader.finish();
    doc.move_cursor(Motion::Finish);
    for _ in 0..HISTORY_STEPS {
        doc.insert(&piece[..batch]).unwrap();
    }
    assert_eq!(doc.len(), LIMIT);
    assert!(doc.undo().unwrap());
    assert!(doc.redo().unwrap());
    let mut cells = alloc::vec![Cell::Blank; WINDOW_CELLS];
    doc.window(0, LIMIT - WINDOW_CELLS, WINDOW_CELLS, 1, &mut cells).unwrap();
    assert_eq!(cells.last(), Some(&Cell::Letter(b'x')));
    assert_eq!(doc.pieces().map(<[u8]>::len).sum::<usize>(), LIMIT);
    assert_eq!(doc.allocated(), reserved);
    let core = reserved + size_of::<Document>().max(size_of::<Loader>());
    let caller =
        cells.capacity() * size_of::<Cell>() + size_of_val(&cells) + piece.capacity() + size_of_val(&piece);
    std::println!("reserved={reserved}, core={core}, window + piece={caller}, total={} bytes", core + caller);
    assert!(core + caller <= 2_500_000);
}

#[test]
fn ascii_distances_match_unit_steps() {
    for bytes in [b"e\xcc\x81Z\nx\r\n".as_slice(), b"a\tb\x00c\rd\n", b"x\xffy", b"abc"] {
        let mut at = 0;
        loop {
            let mut next = at;
            for count in 0..=bytes.len() + 1 {
                assert_eq!(units::advance(bytes, at, count), next);
                if next < bytes.len() && !units::ending(bytes[next]) {
                    assert_eq!(units::distance(bytes, at, next), count);
                    next = units::next(bytes, next);
                }
            }
            assert_eq!(units::advance(bytes, at, usize::MAX), next);
            if at == bytes.len() {
                break;
            }
            at = units::next(bytes, at);
        }
    }
}
