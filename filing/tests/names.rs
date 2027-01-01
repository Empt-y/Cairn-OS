use filing::*;

fn find(typed: &str, names: &[&str]) -> Found {
    let mut finder = Finder::new(typed);
    names.iter().for_each(|n| finder.look(n));
    finder.done()
}
fn one(name: &str) -> Found { Found::One(name.into()) }

#[test]
fn nothing_shown_can_mislead() {
    for (name, looks) in [("a b.txt", "a b.txt"), ("\x0c\x13> ", "???"), (" a", "?a"), ("a ", "a?"), ("a  b", "a ?b"), ("caf\u{e9}", "caf?"), ("a/b", "a?b"),
                          ("cat\u{200b}.jpg", "cat?.jpg"), ("\u{202e}gpj", "?gpj"), ("a\nb", "a?b"), ("", ""), (" ", "?")] {
        assert_eq!(shown(name).trim_end_matches(' '), looks.replace("???", if name.starts_with('\x0c') { "??>?" } else { "???" }), "{name:?}");
    }
    let long = "word ".repeat(51);
    assert_eq!(shown(&long).len(), LONGEST_SHOWN);
    assert!(shown(&long).ends_with("..."));
    assert_eq!(clean("../a  b/c "), "../a ?b/c?");
    assert_eq!(clean(&format!("x{}> stop", " ".repeat(3000))).len(), 200);
}

#[test]
fn what_is_shown_can_be_typed() {
    let names = ["Photos", "a", "a ", "a #2", "b", "caf\u{e9}", "caf\u{ea}", "caf?", &"x".repeat(100), &format!("{}y", "x".repeat(99)), "z"];
    let labels = labels(names.iter().copied());
    for (name, label) in names.iter().zip(&labels) {
        assert_eq!(find(label, &names), one(name), "{label}");
    }
    assert_eq!(labels[5..8], ["caf?  #1", "caf?  #2", "caf?  #3"]);
    // The exact name is no shortcut past others that look the same.
    assert_eq!(find("caf?", &names), Found::Several(3));
    assert_eq!(find("caf? #4", &names), Found::None(None));
    assert_eq!(find("Photos #1", &names), Found::None(None));
    assert_eq!(find("caf? #2", &names), one("caf\u{ea}")); // one space will do
    // Somebody named files after the numbers of others.
    let odd = ["K\u{e4}se", "K\u{e8}se", "K?se #1", "K?se #2", "K\u{e9}se #2", "K?se ?1"];
    for (name, label) in odd.iter().zip(filing::labels(odd.iter().copied())) { assert_eq!(find(&label, &odd), one(name), "{label}") }
    // A long name is shown cut, but whoever knows all of it can type it.
    let (long, other) = ("a long name that somebody gave to a letter to their insurance in 2026", "a long name that somebody gave to a letter to their insurance in 2025");
    assert_eq!(find(long, &[other, long]), one(long));
    assert_eq!(find(&shown(long), &[other, long]), Found::Several(2));
    assert_eq!(find("\u{e9}", &["\u{e9}"]), Found::None(None));
    assert_eq!(find("? #2", &["\u{e9}", "\u{ea}", "? #2"]), one("? #2"));
}

/// Where part of a folder can't be read, others may be missing that look the same.
#[test]
fn only_some_names_are_certain() {
    let whole = "x".repeat(LONGEST_SHOWN + 9);
    let cut = shown(&whole);
    let (whole, cut) = (whole.as_str(), cut.as_str());
    for (name, typed, is) in [
        ("cat.jpg", "cat.jpg", true), ("a #2", "a #2", true), (whole, whole, true), ("a...", "a...", true),
        ("caf\u{e9}", "caf?", false), ("caf\u{e9}", "caf?  #2", false), ("caf?", "caf?", false), ("a ", "a?", false), (whole, cut, false),
        // It is the name of another file, but a longer one would look like this too.
        (cut, cut, false),
    ] {
        assert_eq!(is_certain(name, typed), is, "{name:?} {typed:?}");
    }
}

#[test]
fn mistakes_get_a_suggestion() {
    let names = ["Photos", "letter.txt", "IMG_0001.JPG"];
    for (typed, meant) in [("photos", 0), ("Photso", 0), ("PHOTOS", 0), ("leter.txt", 1), ("img_0001.jpg", 2)] {
        assert_eq!(find(typed, &names), Found::None(Some(names[meant].into())));
    }
    assert_eq!(find("something", &names), Found::None(None));
}

#[test]
fn dates() {
    for (seconds, text) in [(0, "1 January 1970, 00:00"), (951_782_399, "28 February 2000, 23:59"), (951_782_400, "29 February 2000, 00:00"),
                            (1_798_120_980, "24 December 2026, 14:03"), (-1, "31 December 1969, 23:59"), (4_107_542_400, "1 March 2100, 00:00"), (-62_135_596_800, "1 January 1, 00:00")] {
        assert_eq!(date(seconds), text);
    }
    for seconds in [i64::MIN, i64::MAX, 1 << 60] { assert_eq!(date(seconds), "a date that makes no sense") }
}

#[test]
fn sizes() {
    for (bytes, text) in [(0, "0 bytes"), (1, "1 byte"), (999, "999 bytes"), (1000, "0.9 KB"), (1024, "1.0 KB"), (1536, "1.5 KB"), (10 << 10, "10 KB"), (999 << 10, "999 KB"), (1000 << 10, "0.9 MB"),
                          (5 << 30, "5.0 GB"), (u64::MAX, "15 EB")] {
        assert_eq!(size(bytes), text);
    }
}

#[test]
fn states_arrive_as_they_were_sent() {
    for state in [State::Fine, State::Samples, State::Damaged, State::MayBeOld, State::NoDrive("why".into()), State::OtherDisk, State::Empty, State::OtherVersion, State::Unreadable, State::TooLarge, State::Unread] {
        assert_eq!(State::parse(&state.write()), state);
        assert_eq!(state.meaning().is_empty(), state == State::Fine);
    }
    assert!(!State::parse(b"").usable() && !State::parse(b"\x63").usable());
    assert_eq!(State::parse(b"\x04\x0c\x13").meaning(), "I can't get at your files: ??.");
}

/// The clock's time becomes what `date` shows, for every day in 400 years and a bit.
#[test]
fn the_time_is_counted_right() {
    let (mut expected, mut days) = (0, 0);
    for year in 1970..2380u16 {
        for month in 1..=12 {
            for day in 1..=32 {
                let Some(at) = seconds(year, month, day, 23, 59, 58) else { continue };
                assert_eq!(at, expected + 86_398, "{year} {month} {day}");
                assert!(date(at).starts_with(&format!("{day} ")) && date(at).ends_with(&format!(" {year}, 23:59")));
                (expected, days) = (expected + 86_400, days + 1);
            }
        }
    }
    assert_eq!(days, 410 * 365 + 99);
    for (year, month, day, hour, minute, second) in [(1969, 12, 31, 0, 0, 0), (2027, 0, 1, 0, 0, 0), (2027, 13, 1, 0, 0, 0), (2027, 1, 0, 0, 0, 0), (2027, 2, 29, 0, 0, 0), (2100, 2, 29, 0, 0, 0), (2027, 1, 1, 24, 0, 0), (2027, 1, 1, 0, 60, 0), (2027, 1, 1, 0, 0, 60)] {
        assert_eq!(seconds(year, month, day, hour, minute, second), None);
    }
}
