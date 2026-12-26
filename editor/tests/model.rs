//! Apply only the rows offered by the editor to a simulated screen. Rebuild
//! the expected frame from raw bytes, without Document::window or position.
use abi::{
    key,
    row::{self, Cell, BLANK},
};
use editor::{Editor, REDO, UNDO};
use text::Loader;

fn random(state: &mut u32) -> usize {
    *state = state.wrapping_mul(1664525).wrapping_add(1013904223);
    (*state >> 8) as usize
}

// One independent token per stop. In this fixture the only high bytes are
// precomposed e-acute and a Cyrillic letter, which are letters like any other, a character that the
// font lacks, and single FF. No key inserts another high byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Token {
    Byte(u8),
    Accent,
    Zhe,
    Strange,
    Broken,
    CrLf,
}
use Token::*;

impl Token {
    fn ending(self) -> bool {
        matches!(self, Byte(b'\r' | b'\n') | CrLf)
    }
    fn len(self) -> usize {
        if matches!(self, Accent | Zhe | CrLf) {
            2
        } else if self == Strange {
            3
        } else {
            1
        }
    }
    fn cell(self) -> Cell {
        match self {
            Byte(b'\t') => row::cell('>', 4),
            Byte(b @ 32..=126) => row::cell(b as char, 0),
            Accent => row::cell('é', 0),
            Zhe => row::cell('Ж', 0),
            _ => row::cell('?', 3),
        }
    }
}

#[derive(Clone)]
struct State {
    tokens: Vec<Token>,
    at: usize,
}

impl State {
    fn bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        for &t in &self.tokens {
            match t {
                Byte(b) => bytes.push(b),
                Accent => bytes.extend([0xc3, 0xa9]),
                Zhe => bytes.extend("Ж".bytes()),
                Strange => bytes.extend([0xe6, 0x97, 0xa5]),
                Broken => bytes.push(0xff),
                CrLf => bytes.extend([13, 10]),
            }
        }
        bytes
    }
    fn starts(&self) -> Vec<usize> {
        let mut result = vec![0];
        for (i, t) in self.tokens.iter().enumerate() {
            if t.ending() {
                result.push(i + 1);
            }
        }
        result
    }
    fn position(&self) -> (usize, usize) {
        let starts = self.starts();
        let r = starts.partition_point(|&i| i <= self.at) - 1;
        (r, self.at - starts[r])
    }
}

struct Model {
    state: State,
    changes: Vec<(State, State)>,
    done: usize,
    goal: Option<usize>,
    message: Option<&'static str>,
}

impl Model {
    fn apply(&mut self, k: u8, height: usize) {
        let mut next = self.state.clone();
        let at = next.at;
        let tokens = &mut next.tokens;
        let len = tokens.len();
        let mut edit = false;
        let mut vertical = false;
        let mut message = None;
        match k {
            key::RIGHT => next.at = (at + 1).min(len),
            key::LEFT => next.at = at.saturating_sub(1),
            key::HOME | key::END | key::UP | key::DOWN | key::PAGE_UP | key::PAGE_DOWN => {
                let (r, c) = self.state.position();
                let starts = self.state.starts();
                let lines = starts.len();
                let delta = if k == key::PAGE_UP || k == key::PAGE_DOWN { height - 3 } else { 1 };
                let target = match k {
                    key::UP | key::PAGE_UP => r.saturating_sub(delta),
                    key::DOWN | key::PAGE_DOWN => (r + delta).min(lines - 1),
                    _ => r,
                };
                let start = starts[target];
                let end = if target + 1 == lines { len } else { starts[target + 1] - 1 };
                next.at = match k {
                    key::HOME => start,
                    key::END => end,
                    _ => {
                        vertical = true;
                        (start + *self.goal.get_or_insert(c)).min(end)
                    }
                };
            }
            UNDO if self.done > 0 => {
                self.done -= 1;
                next = self.changes[self.done].0.clone();
            }
            REDO if self.done < self.changes.len() => {
                next = self.changes[self.done].1.clone();
                self.done += 1;
            }
            UNDO | REDO => {
                self.message =
                    Some(if k == UNDO { "Nothing more to undo." } else { "Nothing more to redo." });
                return;
            }
            key::ENTER | key::TAB | 32..=126 => {
                let mut t = Byte(k);
                if k == key::ENTER {
                    t = tokens[at..]
                        .iter()
                        .find(|t| t.ending())
                        .or_else(|| tokens[..at].iter().rev().find(|t| t.ending()))
                        .copied()
                        .unwrap_or(Byte(10));
                    if t == Byte(10) && tokens[..at].last() == Some(&Byte(13)) {
                        t = Byte(13);
                    }
                }
                tokens.insert(at, t);
                next.at += 1;
                edit = true;
            }
            key::BACKSPACE | key::DELETE => {
                let back = k == key::BACKSPACE;
                if (back && at == 0) || (!back && at == len) {
                    self.message = None;
                    return;
                }
                let i = if back { at - 1 } else { at };
                let neighbours = (tokens[..i].last(), tokens.get(i + 1));
                if matches!(tokens[i], Broken | Strange | Byte(0)) {
                    message = Some("Cannot delete protected text.");
                } else if matches!(
                    neighbours,
                    (Some(Byte(13)), Some(Byte(10)))
                        | (Some(Broken), Some(Broken | Accent | Zhe | Strange))
                        | (Some(Accent | Zhe | Strange), Some(Broken))
                ) {
                    message = Some("Edit would join letters or line ends.");
                } else {
                    tokens.remove(i);
                    next.at = i;
                    edit = true;
                }
            }
            _ => return,
        }
        if edit {
            self.changes.truncate(self.done);
            self.changes.push((self.state.clone(), next.clone()));
            self.done += 1;
        }
        if !vertical && message.is_none() {
            self.goal = None;
        }
        self.state = next;
        self.message = message;
    }
}

fn label(buffer: &mut [Cell], s: &str, color: u8) {
    for (out, ch) in buffer.iter_mut().zip(s.chars()) {
        *out = row::cell(ch, color);
    }
}

#[test]
fn changed_rows_match_fresh_picture() {
    let choices = [
        b'~',
        b'z',
        b'}',
        b'?',
        b'>',
        b' ',
        key::ENTER,
        key::TAB,
        key::BACKSPACE,
        key::DELETE,
        key::LEFT,
        key::RIGHT,
        key::UP,
        key::DOWN,
        key::END,
        key::HOME,
        key::PAGE_UP,
        key::PAGE_DOWN,
        UNDO,
        REDO,
        key::ESCAPE,
        key::DELETE,
        0,
        255,
    ];
    for seed in [17, 0x610c, 0xbad5eed, 0xc001cafe] {
        let mut rng = seed;
        let mut tokens = vec![
            Byte(b'a'),
            Byte(b'?'),
            Byte(b'\t'),
            Byte(b'>'),
            Broken,
            Byte(b'x'),
            Byte(0),
            Accent,
            Strange,
            Zhe,
            Accent,
            Byte(b'?'),
            CrLf,
            Byte(b'b'),
            Byte(10),
            Byte(13),
        ];
        tokens.extend([Byte(b'L'); 180]);
        for _ in 0..16 {
            tokens.push(CrLf);
            tokens.extend(b"one\ntwo".iter().copied().map(Byte));
        }
        let mut model =
            Model { state: State { tokens, at: 0 }, changes: Vec::new(), done: 0, goal: None, message: None };
        let mut loader = Loader::new().unwrap();
        loader.push(&model.state.bytes()).unwrap();
        let mut e = Editor::new(loader).unwrap();
        let mut size = (40, 5);
        let mut screen = Vec::new();
        let mut cursor = None;
        let (mut top, mut left) = (0usize, 0usize);
        for step in 0..=3000 {
            if step > 0 {
                let k = choices[random(&mut rng) % choices.len()];
                model.apply(k, size.1);
                assert!(!e.key(k));
            }
            let expected_bytes = model.state.bytes();
            let byte_at: usize = model.state.tokens[..model.state.at].iter().map(|t| t.len()).sum();
            assert_eq!(e.document().cursor(), byte_at, "seed {seed} step {step}");
            assert!(e.document().pieces().flatten().eq(expected_bytes.iter()), "seed {seed} step {step}");
            assert_eq!(e.changed(), model.done != 0);
            let next =
                if step % 37 == 0 { (40 + random(&mut rng) % 81, 4 + random(&mut rng) % 14) } else { size };
            let resize = screen.is_empty() || size != next;
            if resize {
                size = next;
                screen = vec![vec![BLANK; size.0]; size.1];
                cursor = None;
            }
            let (w, h) = size;
            let mut previous = None;
            e.picture(size, |y, row, c| {
                if let Some(last) = previous {
                    assert!(last < y);
                }
                if !resize {
                    assert_ne!(row, screen[y], "unchanged row {y}");
                }
                screen[y].copy_from_slice(row);
                previous = Some(y);
                cursor = c;
                true
            })
            .unwrap();
            let (r, c) = model.state.position();
            let lines: Vec<_> = model.state.tokens.split(|t| t.ending()).collect();
            let height = h - 2;
            top = top.clamp((r + 1).saturating_sub(height), r);
            if c < w {
                left = usize::from(c == w - 1 && lines[r].len() > w);
            } else if c < left + 9 {
                left = c - 9;
            } else if c >= left + w - 1 {
                left = c + 2 - w;
            }
            assert_eq!(cursor, Some((c - left, r - top)), "seed {seed} step {step}");
            if c > 0 {
                let x = c - left;
                assert!(x > 0 && (left == 0 || x >= 9));
                assert_eq!(screen[r - top][x - 1], lines[r][c - 1].cell(), "hidden before cursor");
            }
            let mut expected = vec![vec![BLANK; w]; h];
            for (out, line) in expected.iter_mut().take(height).zip(lines.iter().skip(top)) {
                for (target, t) in out.iter_mut().zip(line.iter().skip(left)) {
                    *target = t.cell();
                }
                if left > 0 && !line.is_empty() {
                    out[0] = row::cell('<', 2);
                }
                if line.len() > left + w {
                    out[w - 1] = row::cell('+', 2);
                }
            }
            match model.message {
                Some(s) => label(&mut expected[h - 2], s, 3),
                None => label(&mut expected[h - 2], "Ctrl+Q leave  Ctrl+Z undo  Ctrl+Y redo", 1),
            }
            let state = if model.done == 0 { "not changed" } else { "changed" };
            label(&mut expected[h - 1], &format!("Line {} Col {}  {state}", r + 1, c + 1), 0);
            for y in 0..h {
                assert_eq!(screen[y], expected[y], "seed {seed} step {step} row {y}");
            }
        }
    }
}
