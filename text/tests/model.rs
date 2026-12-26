//! Independent, slow model. Rescan from byte zero, storing every cursor stop
//! explicitly. Keep whole snapshots in the tests instead of inverse edits.
use std::collections::VecDeque;
use text::{Error, Loader, Motion, HISTORY_STEPS};
use Motion::*;

#[derive(Clone, Debug, PartialEq, Eq)]
struct State {
    text: Vec<u8>,
    at: usize,
    id: u64,
}

#[derive(Clone, Copy)]
struct Stop {
    at: usize,
    row: usize,
    col: usize,
    locked: bool,
}

// The only non-ASCII units in the generated alphabet are isolated FF,
// NUL and e + acute. The generator never inserts any of these.
fn stops(bytes: &[u8]) -> Vec<Stop> {
    let mut stops = Vec::new();
    let (mut at, mut row, mut col) = (0, 0, 0);
    while at < bytes.len() {
        let b = bytes[at];
        let accent = bytes[at..].starts_with(b"e\xcc\x81");
        let locked = accent || b == 0xff || b == 0;
        stops.push(Stop { at, row, col, locked });
        if b == b'\n' || b == b'\r' {
            at += if bytes[at..].starts_with(b"\r\n") { 2 } else { 1 };
            row += 1;
            col = 0;
        } else {
            at += if accent { 3 } else { 1 };
            col += 1;
        }
    }
    stops.push(Stop { at, row, col, locked: false });
    stops
}

fn random(seed: &mut u64) -> usize {
    *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
    (*seed >> 32) as usize
}

#[test]
fn random_edits_match_snapshots() {
    for seed in [1, 0x12345678, 0x51a7c0de, 0xcafe_babe] {
        run(seed);
    }
}

fn run(seed: u64) {
    let mut rng = seed;
    let mut state = State { text: b"left\r\n\xff\tmiddle\0e\xcc\x81\nend\r".to_vec(), at: 0, id: 0 };
    let mut loader = Loader::new().unwrap();
    for piece in state.text.chunks(2) {
        loader.push(piece).unwrap();
    }
    let mut doc = loader.finish();
    let mut history: VecDeque<(State, State)> = VecDeque::new();
    let (mut done, mut edits, mut goal) = (0, 0, None);
    let motions = [Left, Right, Up, Down, Home, End, Start, Finish];
    let batches: &[&[u8]] = &[b"x", b"?", b" ", b"Z", b"ab", b"\t", b"\n", b"\r", b"\r\n", b"a\nb"];
    for n in 0..30_000 {
        let all = stops(&state.text);
        let i = all.iter().position(|s| s.at == state.at).unwrap();
        let stop = all[i];
        assert_eq!(doc.position(), (stop.row, stop.col), "seed {seed} step {n}");
        let mut op = random(&mut rng) % 22;
        // Keep snapshot memory small and exercise many middle edits.
        if state.text.len() > 120 && (12..=16).contains(&op) {
            op = 17;
        }
        match op {
            0..=7 => {
                let motion = motions[op];
                let target = match motion {
                    Up | Down => {
                        let col = *goal.get_or_insert(stop.col);
                        let row = if motion == Up { stop.row.checked_sub(1) } else { Some(stop.row + 1) };
                        all.iter().rev().find(|s| Some(s.row) == row && s.col <= col).unwrap_or(&stop).at
                    }
                    _ => {
                        goal = None;
                        match motion {
                            Left => all[i.saturating_sub(1)].at,
                            Right => all[(i + 1).min(all.len() - 1)].at,
                            Home => all.iter().find(|s| s.row == stop.row).unwrap().at,
                            End => all.iter().rev().find(|s| s.row == stop.row).unwrap().at,
                            Start => 0,
                            Finish => state.text.len(),
                            _ => unreachable!(),
                        }
                    }
                };
                doc.move_cursor(motion);
                state.at = target;
            }
            8..=9 => {
                let redo = op == 9;
                let possible = if redo { done < history.len() } else { done > 0 };
                assert_eq!(if redo { doc.redo() } else { doc.undo() }, Ok(possible));
                if possible {
                    if redo {
                        state = history[done].1.clone();
                        done += 1;
                    } else {
                        done -= 1;
                        state = history[done].0.clone();
                    }
                    edits += 1;
                    goal = None;
                }
            }
            10..=11 => {
                state.at = all[random(&mut rng) % all.len()].at;
                doc.seek(state.at).unwrap();
                goal = None;
            }
            _ => {
                let old = state.clone();
                let expected;
                let actual;
                if op <= 16 {
                    let data = batches[random(&mut rng) % batches.len()];
                    actual = doc.insert(data).map(|()| true);
                    if (state.text[..state.at].ends_with(b"\r") && data.starts_with(b"\n"))
                        || (data.ends_with(b"\r") && state.text[state.at..].starts_with(b"\n"))
                    {
                        expected = Err(Error::WouldJoin);
                    } else {
                        state.text.splice(state.at..state.at, data.iter().copied());
                        state.at += data.len();
                        expected = Ok(true);
                    }
                } else {
                    let backwards = op % 2 == 1;
                    actual = if backwards { doc.backspace() } else { doc.delete() };
                    if (backwards && i == 0) || (!backwards && i + 1 == all.len()) {
                        expected = Ok(false);
                    } else {
                        let j = if backwards { i - 1 } else { i };
                        let (from, to) = (all[j].at, all[j + 1].at);
                        if all[j].locked {
                            expected = Err(Error::Protected);
                        } else if state.text[..from].ends_with(b"\r") && state.text[to..].starts_with(b"\n") {
                            expected = Err(Error::WouldJoin);
                        } else {
                            state.text.drain(from..to);
                            state.at = from;
                            expected = Ok(true);
                        }
                    }
                }
                assert_eq!(actual, expected, "seed {seed} step {n}");
                if expected == Ok(true) {
                    edits += 1;
                    state.id = edits;
                    goal = None;
                    history.truncate(done);
                    if history.len() == HISTORY_STEPS {
                        history.pop_front();
                    }
                    history.push_back((old, state.clone()));
                    done = history.len();
                }
            }
        }
        assert_eq!(
            (doc.cursor(), doc.version(), doc.edits()),
            (state.at, state.id, edits),
            "seed {seed} step {n}"
        );
        assert!(doc.pieces().flatten().eq(state.text.iter()), "seed {seed} step {n}");
    }
}

// Record actual boundaries before a splice. Predict the new ones using only
// the splice length. No Unicode classification is shared with the editor.
fn boundaries(doc: &mut text::Document) -> Vec<usize> {
    doc.move_cursor(Start);
    let mut result = vec![0];
    while doc.cursor() < doc.len() {
        let before = doc.cursor();
        doc.move_cursor(Right);
        assert!(doc.cursor() > before);
        result.push(doc.cursor());
    }
    result
}

#[test]
fn edits_preserve_other_stops() {
    let tokens: &[&[u8]] = &[
        b"t",
        b" ",
        b"\t",
        b"\0",
        b"\r",
        b"\n",
        b"\r\n",
        b"\xc3",
        b"\xa9",
        b"\xff",
        b"\xe2\x83",
        b"\x80",
        "é".as_bytes(),
        "’".as_bytes(),
        "мир".as_bytes(),
        "\u{301}".as_bytes(),
        "\u{200d}".as_bytes(),
        "👩‍💻".as_bytes(),
        "👍🏽".as_bytes(),
    ];
    for seed in [71, 9321, 0xcea5e, 0xf00d] {
        let mut rng = seed;
        let mut accepted = 0;
        for case in 0..100 {
            let mut bytes = Vec::new();
            for _ in 0..20 {
                bytes.extend_from_slice(tokens[random(&mut rng) % tokens.len()]);
            }
            let mut loader = Loader::new().unwrap();
            loader.push(&bytes).unwrap();
            let mut doc = loader.finish();
            let mut stops = boundaries(&mut doc);
            for step in 0..80 {
                let i = random(&mut rng) % stops.len();
                let at = stops[i];
                doc.seek(at).unwrap();
                let edits = doc.edits();
                let insertions: &[&[u8]] = &[b"x", b"\t", b"\n", b"\r", b"\r\n"];
                let op = random(&mut rng) % 10;
                let changed = if op < insertions.len() {
                    let data = insertions[op];
                    match doc.insert(data) {
                        Ok(()) => {
                            bytes.splice(at..at, data.iter().copied());
                            for stop in &mut stops[i + 1..] {
                                *stop += data.len();
                            }
                            stops.insert(i + 1, at + data.len());
                            assert_eq!(doc.cursor(), at + data.len());
                            true
                        }
                        Err(Error::WouldJoin) => false,
                        other => panic!("unexpected insert {other:?}"),
                    }
                } else {
                    let back = op % 2 == 0;
                    match if back { doc.backspace() } else { doc.delete() } {
                        Ok(true) => {
                            let j = if back { i - 1 } else { i };
                            let start = stops[j];
                            let end = stops.remove(j + 1);
                            let unit = &bytes[start..end];
                            assert!(
                                matches!(unit, [b'\r', b'\n'] | [b'\t' | b'\n' | b'\r' | 32..=126])
                                    || ["é", "À", "’", "м", "и", "р"].iter().any(|l| l.as_bytes() == unit),
                                "{unit:x?}"
                            );
                            bytes.drain(start..end);
                            for stop in &mut stops[j + 1..] {
                                *stop -= end - start;
                            }
                            assert_eq!(doc.cursor(), start);
                            true
                        }
                        Err(Error::Protected | Error::WouldJoin) | Ok(false) => false,
                        other => panic!("unexpected deletion {other:?}"),
                    }
                };
                if changed {
                    accepted += 1;
                } else {
                    assert_eq!(doc.cursor(), at);
                }
                assert_eq!(doc.edits(), edits + u64::from(changed));
                assert!(doc.pieces().flatten().eq(bytes.iter()));
                assert_eq!(boundaries(&mut doc), stops, "seed {seed} case {case} step {step}");
            }
        }
        assert!(accepted > 2000, "seed {seed} accepted only {accepted} changes");
    }
}
