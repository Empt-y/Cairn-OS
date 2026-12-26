use abi::{
    row::{self, cell, BLANK},
    Error,
};
use terminal::Grid;

#[test]
fn check_before_reading_app_memory() {
    use terminal::Row;
    let m = u64::MAX;
    let size = (120, 25);
    assert_eq!(Row::request(size, [m, m, m, 0, m, 3]), Ok(None));
    assert_eq!(
        Row::request(size, [1, 24, 0, 120, 119, 24]),
        Ok(Some(Row { y: 24, count: 120, cursor: Some((119, 24)) }))
    );
    assert_eq!(Row::request(size, [1, 0, 0, 1, m, m]), Ok(Some(Row { y: 0, count: 1, cursor: None })));
    for (y, n, x, line) in [
        (25, 1, 0, 0),
        (0, 121, 0, 0),
        (m, 1, 0, 0),
        (0, m, 0, 0),
        (0, 1, m, 0),
        (0, 1, 0, m),
        (0, 1, 120, 0),
        (0, 1, 0, 25),
    ] {
        assert_eq!(Row::request(size, [1, y, 0, n, x, line]), Err(Error::BadRequest));
    }
    assert_eq!(Row::request((10, 2), [1, 0, 0, 11, m, m]), Err(Error::BadRequest));
    assert_eq!(Row::request((200, 2), [1, 0, 0, 121, m, m]), Err(Error::BadRequest));
}

// The old console's put, including its separate column and row, as an oracle.
mod old {
    const BLANK: (u8, u8) = (b' ', 0);
    pub struct Screen {
        pub cells: Vec<(u8, u8)>,
        pub cols: usize,
        pub rows: usize,
    }
    pub struct Console {
        pub screen: Screen,
        pub row: usize,
        pub col: usize,
        pub color: u8,
    }
    impl Console {
        pub fn put(&mut self, byte: u8) {
            let s = &mut self.screen;
            match byte {
                b'\n' => {
                    self.col = 0;
                    self.row += 1;
                }
                8 if self.col > 0 => {
                    self.col -= 1;
                    s.cells[self.row * s.cols + self.col] = BLANK;
                }
                8 if self.row > 0 => {
                    self.row -= 1;
                    self.col = s.cols - 1;
                    s.cells[self.row * s.cols + self.col] = BLANK;
                }
                12 => {
                    s.cells.fill(BLANK);
                    (self.row, self.col) = (0, 0);
                }
                0x10..=0x14 => self.color = byte - 0x10,
                32..=126 => {
                    s.cells[self.row * s.cols + self.col] = (byte, self.color);
                    self.col += 1;
                    if self.col == s.cols {
                        self.col = 0;
                        self.row += 1;
                    }
                }
                _ => {}
            }
            if self.row == s.rows {
                s.cells.copy_within(s.cols.., 0);
                let last = s.cells.len() - s.cols;
                s.cells[last..].fill(BLANK);
                self.row -= 1;
            }
        }
    }
}

#[test]
fn stream_matches_old_console() {
    for (cols, rows) in [(1, 1), (1, 3), (3, 1), (7, 4), (120, 6)] {
        let mut grid = Grid::new(cols, rows).unwrap();
        let screen = old::Screen { cols, rows, cells: vec![(32, 0); cols * rows] };
        let mut prior = old::Console { screen, row: 0, col: 0, color: 0 };
        let mut rng = 0x1934_65a2u32;
        for i in 0..10_000 {
            rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
            let byte = match i % 5 {
                0 => [8, 10, 12, 16, 17, 18, 19, 20][(rng >> 24) as usize % 8],
                1 => b'a',
                _ => (rng >> 16) as u8 % 128, // the old one knew nothing beyond
            };
            prior.put(byte);
            grid.put(byte as char);
            assert_eq!(grid.cursor(), Some(prior.row * cols + prior.col));
            for (actual, &(ch, color)) in grid.cells().iter().zip(&prior.screen.cells) {
                assert_eq!(*actual, cell(ch as char, color), "{cols}x{rows}, step {i}");
            }
        }
    }
}

#[test]
fn rows_and_cursor_at_edges() {
    for (w, h) in [(1, 1), (1, 5), (6, 1), (8, 5), (120, 3)] {
        let mut grid = Grid::new(w, h).unwrap();
        assert_eq!(grid.size(), (w, h));
        let full = vec![cell('z', row::GOOD); w];
        let mut expected = vec![BLANK; w * h];
        for y in 0..h {
            grid.row(y, &full, None).unwrap();
            expected[y * w..(y + 1) * w].copy_from_slice(&full);
            assert_eq!(grid.cells(), expected);
            assert_eq!(grid.cursor(), None);
        }
        for y in (0..h).rev() {
            for pos in [(0, 0), (w - 1, h - 1), (0, h - 1), (w - 1, 0)] {
                let one = cell('x', row::BAD);
                grid.row(y, &[one], Some(pos)).unwrap();
                expected[y * w..(y + 1) * w].fill(BLANK);
                expected[y * w] = one;
                assert_eq!(grid.cursor(), Some(pos.1 * w + pos.0));
                assert_eq!(grid.cells(), expected);
                grid.row(usize::MAX, &[], None).unwrap();
                assert_eq!(grid.cursor(), Some(pos.1 * w + pos.0));
                assert_eq!(grid.cells(), expected);
            }
        }
    }
}

#[test]
fn refused_rows_are_atomic() {
    for (w, h) in [(0, 1), (1, 0), (121, 1), (2, usize::MAX)] {
        assert!(Grid::new(w, h).is_err());
    }
    let mut g = Grid::new(3, 2).unwrap();
    g.put('a');
    let before = g.cells().to_vec();
    for (y, n, cursor) in [
        (2, 1, None),
        (usize::MAX, 1, None),
        (0, 4, None),
        (0, 1, Some((3, 0))),
        (1, 1, Some((0, 2))),
        (0, 1, Some((usize::MAX, usize::MAX))),
    ] {
        assert_eq!(g.row(y, &[BLANK; 4][..n], cursor), Err(Error::BadRequest));
        assert_eq!(g.cells(), before);
        assert_eq!(g.cursor(), Some(1));
    }
    for bad in [0, 8, 10, 12, 31, 127, 128, 159, 0xd800, 0xdfff, 0x110000, 0xffffff, 0x05000041, u32::MAX] {
        assert_eq!(g.row(0, &[BLANK, bad], None), Err(Error::BadRequest), "{bad:x}");
        assert_eq!(g.cells(), before);
        assert_eq!(g.cursor(), Some(1));
    }
    g.row(0, &[], None).unwrap();
    g.put('b');
    assert_eq!(g.cells()[..2], [cell('a', 0), cell('b', 0)]);
}

#[test]
fn wide_cells_round_trip() {
    let mut g = Grid::new(4, 2).unwrap();
    for ch in [' ', '~', '\u{a0}', 'ÿ', '€', '\u{d7ff}', '\u{e000}', '🔒', '\u{10ffff}'] {
        for color in 0..=4 {
            let c = cell(ch, color);
            assert_eq!(c, (color as u32) << 24 | ch as u32);
            assert_eq!((row::code(c), row::color(c)), (ch as u32, color));
            g.row(1, &[c], None).unwrap();
            assert_eq!(g.cells()[4], c);
        }
    }
}

#[test]
fn stream_after_rows_starts_clean_once() {
    for cursor in [None, Some((2, 1))] {
        let mut g = Grid::new(3, 2).unwrap();
        g.put('\x13');
        g.put('!');
        g.row(1, &[cell('X', 2); 3], cursor).unwrap();
        g.put('>');
        g.put(' ');
        assert_eq!(g.cells(), &[cell('>', 0), BLANK, BLANK, BLANK, BLANK, BLANK]);
        assert_eq!(g.cursor(), Some(2));
        g.row(0, &[BLANK], None).unwrap();
        g.put('\x14');
        g.put('y');
        assert_eq!(g.cells()[0], cell('y', 4));
    }
}
