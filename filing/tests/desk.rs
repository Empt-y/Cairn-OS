//! The rules, tried with a small tree and with random questions.
use filing::*;
use filing::rights::*;
use std::collections::BTreeMap;

struct Sample { nodes: Vec<Node>, spent: usize }
enum Node { Folder(BTreeMap<String, u64>), File(Vec<u8>), Link(&'static str), Damaged }
impl Tree for Sample {
    fn top(&self) -> u64 { 0 }
    fn about(&mut self, id: u64) -> Result<About, Problem> {
        self.spent += 1;
        let (kind, size) = match &self.nodes[id as usize] {
            Node::Folder(e) => (Kind::Folder, e.len()),
            Node::File(d) => (Kind::File, d.len()),
            Node::Link(_) => (Kind::Link, 0),
            Node::Damaged => return Err(Problem::Damaged),
        };
        Ok(About { kind, size: size as u64, changed: id as i64 })
    }
    fn target(&mut self, id: u64) -> Result<String, Problem> {
        if let Node::Link(to) = self.nodes[id as usize] { Ok(to.into()) } else { Err(Problem::Damaged) }
    }
    fn list(&mut self, id: u64, after: u64, each: &mut dyn FnMut(u64, Seen) -> bool) -> Result<(), Problem> {
        let Node::Folder(e) = &self.nodes[id as usize] else { panic!("the desk let a list of something else through") };
        // There are gaps between the places.
        for (place, (name, id)) in (10..).step_by(10).zip(e).skip_while(|(place, _)| *place <= after) {
            let kind = match self.nodes[*id as usize] { Node::Folder(_) => Kind::Folder, Node::Link(_) => Kind::Link, _ => Kind::File };
            if !each(place, Seen::Entry(name, kind)) { break }
        }
        Ok(())
    }
    fn find(&mut self, id: u64, name: &str) -> Result<u64, Problem> {
        let Node::Folder(e) = &self.nodes[id as usize] else { panic!("the desk looked for a name in something else") };
        e.get(name).copied().ok_or(Problem::NotFound)
    }
    fn read(&mut self, id: u64, offset: u64, out: &mut [u8]) -> Result<usize, Problem> {
        let Node::File(d) = &self.nodes[id as usize] else { panic!("the desk let something else be read") };
        let rest = &d[(offset as usize).min(d.len())..];
        let n = rest.len().min(out.len()).min(1000);
        out[..n].copy_from_slice(&rest[..n]);
        Ok(n)
    }
    fn begin(&mut self) { self.spent = 0 }
    fn spent(&self) -> bool { self.spent >= 10 }
}
/// 0 top, 1 Photos, 2 Photos/cat, 3 Secret, 4 Secret/plan, 5 link, 6 damaged, 7 to 206 in Many
fn sample() -> Sample {
    let folder = |e: &[(&str, u64)]| Node::Folder(e.iter().map(|(n, i)| (n.to_string(), *i)).collect());
    let mut nodes = vec![
        folder(&[("Photos", 1), ("Secret", 3), ("Many", 7)]),
        // A prepared disk can have names that no disk should.
        folder(&[("cat", 2), ("link", 5), ("broken", 6), ("..", 0), ("up/down", 3), (".", 1)]),
        Node::File(vec![7; 2500]), folder(&[("plan", 4)]), Node::File(b"secret".to_vec()), Node::Link("../Secret/plan"), Node::Damaged,
    ];
    let many: Vec<(String, u64)> = (0..200).map(|i| (format!("{i:03}{}", "x".repeat(250)), 8 + i)).collect();
    nodes.push(folder(&many.iter().map(|(n, i)| (n.as_str(), *i)).collect::<Vec<_>>()));
    nodes.extend((0..200).map(|i| Node::File(vec![1; i])));
    Sample { nodes, spent: 0 }
}
/// A service whose lines are only numbers.
struct Service { desk: Desk, tree: Sample, next: u64 }
impl Service {
    fn new() -> (Self, u64) {
        Service::with(sample())
    }
    fn with(tree: Sample) -> (Self, u64) {
        let mut s = Service { desk: Desk::new(), tree, next: 0 };
        s.next = s.desk.top(s.tree.top()).unwrap();
        let line = s.next;
        (s, line)
    }
    fn say(&mut self, line: u64, q: &[u8]) -> Reply {
        let tree = &mut self.tree;
        let reply = self.desk.ask(&mut |q| tree::answer(tree, q), line, q);
        if let Reply::Line(_, new) = &reply { self.next = *new }
        reply
    }
    fn ask(&mut self, line: u64, q: Question) -> Result<(Vec<u8>, u64), Problem> {
        let q2 = q.write();
        assert_eq!(Question::parse(&q2), Some(q));
        match self.say(line, &q2) {
            Reply::Say(a) => Answer::split(&a).map(|a| (a.to_vec(), 0)),
            Reply::Line(a, line) => Ok((Answer::split(&a).unwrap().to_vec(), line)),
        }
    }
    fn end(&mut self, account: u64) -> usize {
        let lines = self.desk.end(account);
        assert!(lines.iter().all(|l| self.say(*l, &[1]) == Reply::Say(vec![Problem::NotAllowed as u8])));
        lines.len()
    }
    fn open(&mut self, line: u64, name: &str) -> Result<u64, Problem> { self.ask(line, Question::Open(name)).map(|a| a.1) }
    fn hand(&mut self, line: u64, rights: u8) -> Result<(u64, u64), Problem> {
        self.ask(line, Question::Hand { rights }).map(|(a, l)| (l, u64::from_le_bytes(a.try_into().unwrap())))
    }
    fn read(&mut self, line: u64) -> Result<Vec<u8>, Problem> { self.ask(line, Question::Read { offset: 0, length: usize::MAX }).map(|a| a.0) }
    fn names(&mut self, line: u64) -> Result<Vec<Entry>, Problem> {
        let (mut all, mut after) = (Vec::new(), 0);
        loop {
            let l = Listing::parse(&self.ask(line, Question::List { after, sizes: true })?.0).unwrap();
            all.extend(l.entries);
            if l.next == 0 { return Ok(all) }
            after = l.next;
        }
    }
}

#[test]
fn a_line_does_what_its_rights_say() {
    let (mut s, top) = Service::new();
    let photos = s.open(top, "Photos").unwrap();
    let cat = s.open(photos, "cat").unwrap();
    for (takes, folder, file) in [(Takes::Folder, (true, true), true), (Takes::Names, (true, false), false), (Takes::About, (false, false), false), (Takes::File, (false, false), true)] {
        let (f, _) = s.hand(photos, takes.rights()).unwrap();
        assert!(s.ask(f, Question::About).is_ok());
        assert_eq!(s.names(f).is_ok(), folder.0, "{takes:?}");
        assert_eq!(s.open(f, "cat").is_ok(), folder.1, "{takes:?}");
        let (c, _) = s.hand(cat, takes.rights()).unwrap();
        assert_eq!(s.read(c).is_ok(), file, "{takes:?}");
        assert!(s.names(c).is_err());
        // Nobody gets more rights by asking for another line, nor any that don't exist yet.
        for r in 0..=255u8 {
            assert_eq!(s.hand(c, r).is_ok(), r & !takes.rights() == 0);
            if r & !takes.rights() == 0 { let last = s.next; s.desk.dropped(last) }
        }
    }
    // What is opened in a folder has the folder's rights, and not all.
    let (f, _) = s.hand(photos, LIST | OPEN).unwrap();
    let c = s.open(f, "cat").unwrap();
    assert!(s.ask(c, Question::About).is_ok());
    assert_eq!((s.read(c), s.hand(c, READ)), (Err(Problem::NotAllowed), Err(Problem::NotAllowed)));
}

/// An old number never means something new, whatever was closed or ended meanwhile.
#[test]
fn no_number_comes_twice() {
    let (mut s, top) = Service::new();
    let (mut lines, mut accounts) = (vec![top], vec![0]);
    for round in 0..200 {
        let (f, account) = s.hand(top, ALL).unwrap();
        assert!(f > *lines.last().unwrap() && account > *accounts.last().unwrap());
        let photos = s.open(f, "Photos").unwrap();
        lines.extend([f, photos]);
        accounts.push(account);
        if round % 2 == 0 { s.desk.dropped(photos); s.desk.dropped(f) } else { s.end(account); }
    }
    assert!(lines.is_sorted_by(|a, b| a < b) && s.desk.open() == 1);
}

/// Names that a prepared disk may have, but that nobody can have meant.
#[test]
fn odd_names_are_not_even_looked_for() {
    let mut desk = Desk::new();
    let top = desk.top(0).unwrap();
    for name in ["", ".", "..", "/", "up/down", "cat\0", "\0"] {
        let reply = desk.ask(&mut |_| panic!("asked for {name:?}"), top, &[&[3][..], name.as_bytes()].concat());
        assert_eq!(reply, Reply::Say(vec![Problem::NotFound as u8]), "{name:?}");
    }
}

#[test]
fn there_is_no_way_out_of_a_folder() {
    let (mut s, top) = Service::new();
    let photos = s.open(top, "Photos").unwrap();
    let (f, _) = s.hand(photos, ALL).unwrap();
    for name in ["", ".", "..", "/", "../Secret", "up/down", "/Secret", "Secret", "cat/", "./cat", "cat\0", "CAT"] {
        assert_eq!(s.open(f, name), Err(Problem::NotFound), "{name:?}");
    }
    let link = s.open(f, "link").unwrap();
    assert_eq!(s.ask(link, Question::About).unwrap().0[17..], *b"../Secret/plan");
    assert_eq!((s.read(link), s.names(link).map(|_| ())), (Err(Problem::NotAFile), Err(Problem::NotAFolder)));
    assert_eq!(s.open(f, "broken"), Err(Problem::Damaged));
    // Numbers that lead nowhere.
    for number in [0, s.next + 1, u64::MAX] { assert_eq!(s.read(number), Err(Problem::NotAllowed)) }
}

#[test]
fn accounts_have_limits_and_end() {
    let (mut s, top) = Service::new();
    let photos = s.open(top, "Photos").unwrap();
    let mut accounts = Vec::new();
    // However greedy these are, the next one still gets its file.
    while let Ok((f, account)) = s.hand(photos, ALL) {
        let mut lines = vec![f];
        while let Ok(l) = s.open(f, "cat") { lines.push(l) }
        assert_eq!(s.hand(f, 0).map(|_| ()), Err(Problem::TooMany));
        assert!(lines.len() <= PER_ACCOUNT);
        accounts.push((account, lines));
    }
    assert!(accounts[..3].iter().all(|a| a.1.len() == PER_ACCOUNT) && accounts.len() > 50, "{}", accounts.len());
    assert_eq!(s.desk.open(), IN_ALL + 2);
    let other = s.open(top, "Secret").unwrap(); // the shell still can
    s.open(other, "plan").unwrap();
    let (account, lines) = accounts.remove(1);
    assert_eq!(s.end(account), 40);
    assert!(lines.iter().all(|l| s.read(*l) == Err(Problem::NotAllowed)));
    assert!(s.read(accounts[0].1[1]).is_ok());
    assert_eq!((s.end(0), s.end(account), s.end(u64::MAX)), (0, 0, 0));
    assert!(s.names(photos).is_ok());
    let (_, new) = s.hand(photos, ALL).unwrap();
    assert!(accounts.iter().all(|a| a.0 != new) && new != account);
    s.desk.dropped(accounts[0].1[1]);
    // Whoever has much gets no more while there are so many others.
    assert_eq!(s.open(accounts[0].1[0], "cat"), Err(Problem::TooMany));
    accounts[1..].iter().for_each(|a| { s.end(a.0); });
    assert!(s.open(accounts[0].1[0], "cat").is_ok());
}

#[test]
fn lists_come_in_pieces_and_whole() {
    let (mut s, top) = Service::new();
    let many = s.open(top, "Many").unwrap();
    let names = s.names(many).unwrap();
    assert_eq!(names.len(), 200);
    assert!(names.iter().enumerate().all(|(i, e)| e.about.unwrap().size == i as u64 && e.problem.is_none()));
    let first = s.ask(many, Question::List { after: 0, sizes: false }).unwrap().0;
    assert!(first.len() < ROOM && Listing::parse(&first).unwrap().entries.len() == 64);
    // With sizes it takes the reader longer, so it stops sooner, each time anew.
    for after in [0, 505] {
        let part = Listing::parse(&s.ask(many, Question::List { after, sizes: true }).unwrap().0).unwrap();
        assert!(part.next != 0 && part.entries.len() == 10, "{}", part.entries.len());
    }
    let photos = s.open(top, "Photos").unwrap();
    let broken = s.names(photos).unwrap().into_iter().find(|e| e.name == "broken").unwrap();
    assert!(broken.problem == Some(Problem::Damaged) && broken.about.is_none());
    // "..", "up/down" and "." are no names. They are counted and not given.
    let list = Listing::parse(&s.ask(photos, Question::List { after: 0, sizes: false }).unwrap().0).unwrap();
    assert_eq!((list.entries.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), list.left_out), (vec!["broken", "cat", "link"], 3));
    assert_eq!(Listing::parse(&[0; 12]), None);
    assert!(Listing::parse(&[0; 13]).is_some_and(|l| l.entries.is_empty() && l.next == 0 && l.lost.is_none()));
}

#[test]
fn names_that_are_too_long_are_counted() {
    let mut tree = sample();
    let long = |c: &str| c.repeat(LONGEST + 1);
    let mut names: BTreeMap<String, u64> = (0..130).map(|i| (format!("m{i:03}"), 2)).collect();
    // At the start, at the end, and around where one answer ends and the next begins.
    for name in [long("a"), long("b"), long("z"), format!("m063{}", long("x")), format!("m063{}", long("y")), format!("m064{}", long("x"))] { names.insert(name, 2); }
    let longest = "n".repeat(LONGEST);
    names.insert(longest.clone(), 2);
    tree.nodes[1] = Node::Folder(names);
    let (mut s, top) = Service::with(tree);
    let photos = s.open(top, "Photos").unwrap();
    for sizes in [false, true] {
        let (mut after, mut seen, mut left_out) = (0, 0, 0);
        loop {
            let l = Listing::parse(&s.ask(photos, Question::List { after, sizes }).unwrap().0).unwrap();
            seen += l.entries.len(); left_out += l.left_out;
            if l.next == 0 { break }
            after = l.next;
        }
        assert_eq!((seen, left_out), (131, 6));
    }
    assert!(s.open(photos, &longest).is_ok());
    // Nothing but such names.
    s.tree.nodes[1] = Node::Folder([(long("a"), 2)].into());
    let l = Listing::parse(&s.ask(photos, Question::List { after: 0, sizes: true }).unwrap().0).unwrap();
    assert!(l.entries.is_empty() && l.next == 0 && l.left_out == 1);
    // Very many of them take more than one answer, and still come to an end.
    s.tree.nodes[1] = Node::Folder((0..2500).map(|i| (format!("{i}{}", long("a")), 2)).collect());
    let (mut after, mut counts) = (0, Vec::new());
    loop {
        let l = Listing::parse(&s.ask(photos, Question::List { after, sizes: true }).unwrap().0).unwrap();
        counts.push(l.left_out);
        after = l.next;
        if after == 0 { break }
    }
    assert_eq!(counts, [1024, 1024, 452]);
}

#[test]
fn any_bytes_are_dealt_with() {
    let mut seed = 1u64;
    let mut random = move || { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; seed };
    let (mut s, top) = Service::new();
    let photos = s.open(top, "Photos").unwrap();
    let (_, account) = s.hand(photos, ALL).unwrap();
    for _ in 0..200_000 {
        let length = (random() % 24) as usize;
        let mut q: Vec<u8> = (0..length).map(|_| random() as u8).collect();
        if let Some(first) = q.first_mut() { *first %= 16 }
        if random() % 3 == 0 { q = [&[3][..], ["cat", "Secret", "..", "plan", "link"][(random() % 5) as usize].as_bytes()].concat() }
        // Lines of the app only: they never lead to anything outside of Photos.
        let lines: Vec<u64> = (0..=s.next).filter(|n| *n > photos).collect();
        let line = lines[(random() % lines.len() as u64) as usize];
        match s.say(line, &q) {
            Reply::Say(a) => { assert!(!a.is_empty() && a.len() <= ROOM && !a.windows(6).any(|w| w == b"secret")); let _ = (Listing::parse(&a[1..]), About::parse(&a[1..])); }
            Reply::Line(_, l) => if l > 400 { s.desk.dropped(l); s.next = 400 },
        }
        if random() % 50 == 0 { let n = photos + 2 + random() % 60; s.desk.dropped(n) }
    }
    assert!(account == 1 && s.desk.open() <= PER_ACCOUNT + 2);
}

/// The one that reads the disk isn't ours to check. Whatever it answers, the desk passes on only
/// what was asked for, and nobody gets more than they had.
#[test]
fn a_reader_that_lies_gives_nobody_more_rights() {
    let mut seed = 7u64;
    let mut random = move || { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; seed };
    let mut desk = Desk::new();
    let top = desk.top(0).unwrap();
    let mut asked = Vec::new();
    let answer = |answers: Vec<u8>| move |_: &[u8]| answers.clone();
    let about = |kind: u8| [&[0][..], &9u64.to_le_bytes(), &[kind], &[0; 16]].concat();
    let Reply::Line(_, folder) = desk.ask(&mut answer(about(2)), top, &Question::Open("x").write()) else { panic!() };
    let Reply::Line(_, file) = desk.ask(&mut answer(about(1)), top, &Question::Open("y").write()) else { panic!() };
    let Reply::Line(_, names) = desk.ask(&mut answer(vec![]), folder, &Question::Hand { rights: LIST }.write()) else { panic!() };
    let Reply::Line(_, all) = desk.ask(&mut answer(vec![]), folder, &Question::Hand { rights: ALL }.write()) else { panic!() };
    let (mut read, mut refused) = (0, 0);
    for round in 0..100_000 {
        let length = [0, 1, 2, 9, 10, 26, 31, 32, 40, 300, ROOM, ROOM + 1][(random() % 12) as usize];
        let mut lie: Vec<u8> = (0..length).map(|_| random() as u8).collect();
        if let Some(first) = lie.first_mut() { *first %= 2 }
        let q = [Question::About, Question::List { after: 0, sizes: true }, Question::Open("a"), Question::Read { offset: 0, length: 30 }, Question::Read { offset: 0, length: usize::MAX }][(random() % 5) as usize];
        let who = if matches!(q, Question::Read { .. }) { file } else { [names, all][(random() % 2) as usize] };
        let mut reached = false;
        let reply = desk.ask(&mut |q| { reached = true; asked.push(q.to_vec()); lie.clone() }, who, &q.write());
        if who == names { assert_eq!(reached, matches!(q, Question::About | Question::List { .. }), "{round}") }
        match reply {
            Reply::Line(_, new) => {
                assert!(who == all && q == Question::Open("a"));
                desk.dropped(new);
            }
            Reply::Say(a) if a.len() > ROOM => panic!("{round}: {} bytes", a.len()),
            Reply::Say(a) => match (a[0], q) {
                (0, Question::Read { length, .. }) => { assert!(a.len() - 1 <= length); read += 1 }
                (_, Question::Read { .. }) => refused += 1,
                (0, Question::About) => assert!(About::parse(&a[1..]).is_some()),
                (0, _) => assert!(Listing::parse(&a[1..]).is_some()),
                (code, _) => assert!(Problem::from_code(code) as u8 == code || code > 10 || code == 0),
            },
        }
    }
    assert!(read > 1000 && refused > 1000, "{read} {refused}");
    // Neither account nor line is ever told to it.
    assert!(asked.iter().all(|q| q.len() <= 8 + 17));
}

/// A list always gets further, so it ends.
#[test]
fn a_list_can_not_go_round() {
    let mut desk = Desk::new();
    let top = desk.top(0).unwrap();
    struct Liar(Vec<u64>);
    impl Tree for Liar {
        fn top(&self) -> u64 { 0 }
        fn about(&mut self, _: u64) -> Result<About, Problem> { Err(Problem::NotFound) }
        fn target(&mut self, _: u64) -> Result<String, Problem> { Err(Problem::NotFound) }
        fn list(&mut self, _: u64, _: u64, each: &mut dyn FnMut(u64, Seen) -> bool) -> Result<(), Problem> {
            self.0.iter().all(|place| each(*place, Seen::Entry("a", Kind::File)));
            Err(Problem::Damaged) // so there is more
        }
        fn find(&mut self, _: u64, _: &str) -> Result<u64, Problem> { Err(Problem::NotFound) }
        fn read(&mut self, _: u64, _: u64, _: &mut [u8]) -> Result<usize, Problem> { Err(Problem::NotFound) }
    }
    let mut list = |after: u64, places: &[u64]| {
        let mut liar = Liar(places.to_vec());
        match desk.ask(&mut |q| tree::answer(&mut liar, q), top, &Question::List { after, sizes: false }.write()) {
            Reply::Say(answer) if answer == [Problem::Damaged as u8] => false,
            Reply::Say(answer) => answer[0] == 0 && Listing::parse(&answer[1..]).unwrap().next == *places.last().unwrap(),
            Reply::Line(..) => panic!(),
        }
    };
    assert!(list(0, &[1, 2]) && list(2, &[3]) && list(2, &[u64::MAX]));
    assert!(!list(2, &[2]) && !list(2, &[1]) && !list(5, &[7, 4]) && !list(u64::MAX, &[1]));
    // The reader isn't ours, and may answer without going through `tree` at all.
    for (after, next, is_right) in [(0, 0, true), (5, 0, true), (5, 6, true), (5, 5, false), (5, 4, false), (u64::MAX, 1, false)] {
        let bytes = [&[0][..], &u64::to_le_bytes(next), &[1, 0, 0, 0, 0]].concat();
        let Reply::Say(answer) = desk.ask(&mut |_| bytes.clone(), top, &Question::List { after, sizes: false }.write()) else { panic!() };
        assert_eq!(answer == bytes, is_right, "{after} {next}");
    }
    // There is more, but nothing here: that could go on for ever without a word.
    let part = |next: u64, left_out: u32, lost: u8, names: &[&str]| {
        let mut bytes = [&[0][..], &next.to_le_bytes(), &left_out.to_le_bytes(), &[lost]].concat();
        for name in names {
            bytes.extend((name.len() as u16).to_le_bytes());
            bytes.extend([1, 0, 0]);
            bytes.extend([1; 17]);
            bytes.extend(name.as_bytes());
        }
        bytes
    };
    let long = "n".repeat(LONGEST + 1);
    let names = |n: usize| (0..n).map(|i| format!("{i}")).collect::<Vec<_>>();
    let (most, too_many) = (names(MOST_ENTRIES), names(MOST_ENTRIES + 1));
    let texts = |names: &[String]| part(9, 0, 0, &names.iter().map(String::as_str).collect::<Vec<_>>());
    for (bytes, is_right) in [
        (part(0, 0, 0, &[]), true), (part(9, 0, 0, &[]), false), (part(9, 1, 0, &[]), true), (part(9, 0, Problem::Drive as u8, &[]), true), (part(9, 0, 0, &["a"]), true),
        (texts(&most), true), (texts(&too_many), false),
        (part(0, 0, 0, &["a", ""]), false), (part(0, 0, 0, &["."]), false), (part(0, 0, 0, &[".."]), false), (part(0, 0, 0, &["a/b"]), false), (part(0, 0, 0, &["a\0"]), false),
        (part(0, 0, 0, &[&long[1..]]), true), (part(0, 0, 0, &[&long]), false),
    ] {
        let Reply::Say(answer) = desk.ask(&mut |_| bytes.clone(), top, &Question::List { after: 5, sizes: false }.write()) else { panic!() };
        let shown = String::from_utf8_lossy(&bytes[..bytes.len().min(40)]).into_owned();
        assert_eq!(answer == bytes, is_right, "{shown:?}");
        assert!(is_right || answer == [Problem::Damaged as u8]);
    }
}

/// Very many places that can't be read, and one name behind them. No answer goes through all of
/// them, whether the reader keeps count or not, and the name is found.
#[test]
fn gaps_end_an_answer() {
    struct Gaps { most: usize, seen: usize }
    const COUNT: u64 = 10_000;
    impl Tree for Gaps {
        fn top(&self) -> u64 { 0 }
        fn about(&mut self, _: u64) -> Result<About, Problem> { Ok(About { kind: Kind::File, size: 1, changed: 0 }) }
        fn target(&mut self, _: u64) -> Result<String, Problem> { Err(Problem::NotFound) }
        fn list(&mut self, _: u64, after: u64, each: &mut dyn FnMut(u64, Seen) -> bool) -> Result<(), Problem> {
            for place in after + 1..=COUNT {
                self.seen += 1;
                // The drive had one of them, and that is what people should hear.
                let problem = if place == 3 { Problem::Drive } else { Problem::Damaged };
                if !each(place, if place == COUNT { Seen::Entry("last", Kind::File) } else { Seen::Lost(problem) }) { break }
                // As the real one does when an answer has cost enough.
                if self.seen >= self.most { return Err(Problem::NotYet) }
            }
            Ok(())
        }
        fn find(&mut self, _: u64, _: &str) -> Result<u64, Problem> { Ok(1) }
        fn read(&mut self, _: u64, _: u64, _: &mut [u8]) -> Result<usize, Problem> { Err(Problem::NotFound) }
        fn begin(&mut self) { self.seen = 0 }
        fn spent(&self) -> bool { self.seen >= self.most }
    }
    for (most, sizes) in [(usize::MAX, false), (usize::MAX, true), (10, false), (10, true), (1, true)] {
        let mut tree = Gaps { most, seen: 0 };
        let (mut after, mut names, mut answers) = (0, Vec::new(), 0);
        loop {
            tree.seen = 0;
            let answer = tree::answer(&mut tree, &tree::about(0, &Question::List { after, sizes }));
            assert!(tree.seen <= 64, "{} places for one answer", tree.seen);
            let list = Listing::parse(Answer::split(&answer).unwrap()).unwrap();
            if after == 0 { assert_eq!(list.lost, Some(if most < 3 { Problem::Damaged } else { Problem::Drive })) }
            assert!(list.next == 0 || list.next > after);
            names.extend(list.entries.into_iter().map(|e| e.name));
            answers += 1;
            after = list.next;
            if after == 0 { break }
        }
        assert_eq!(names, ["last"]);
        assert!(answers >= COUNT / most.min(64) as u64);
    }
}

/// Finding the names cost all there was. That is no reason to give one name for each answer, and
/// find all the others again and again.
#[test]
fn sizes_have_a_count_of_their_own() {
    struct Dear(usize);
    impl Tree for Dear {
        fn top(&self) -> u64 { 0 }
        fn about(&mut self, _: u64) -> Result<About, Problem> { self.0 += 1; Ok(About { kind: Kind::File, size: 1, changed: 0 }) }
        fn target(&mut self, _: u64) -> Result<String, Problem> { Err(Problem::NotFound) }
        fn list(&mut self, _: u64, after: u64, each: &mut dyn FnMut(u64, Seen) -> bool) -> Result<(), Problem> {
            self.0 += 1000;
            (after + 1..=60).all(|place| each(place, Seen::Entry(&format!("{place}"), Kind::File)));
            Ok(())
        }
        fn find(&mut self, _: u64, _: &str) -> Result<u64, Problem> { Ok(1) }
        fn read(&mut self, _: u64, _: u64, _: &mut [u8]) -> Result<usize, Problem> { Err(Problem::NotFound) }
        fn begin(&mut self) { self.0 = 0 }
        fn spent(&self) -> bool { self.0 >= 100 }
    }
    let answer = tree::answer(&mut Dear(0), &tree::about(0, &Question::List { after: 0, sizes: true }));
    let list = Listing::parse(Answer::split(&answer).unwrap()).unwrap();
    assert_eq!((list.entries.len(), list.next), (60, 0));
}

#[test]
fn an_error_of_the_drive_is_told_first() {
    let (drive, damaged) = (Some(Problem::Drive), Some(Problem::Damaged));
    for (one, other, told) in [(None, None, None), (damaged, None, damaged), (None, damaged, damaged), (damaged, drive, drive), (drive, damaged, drive), (drive, None, drive)] {
        assert_eq!(reason(one, other), told);
    }
}

/// Gaps, names that can't be used and errors, wherever they are and however the answers are
/// cut: each is told exactly once, and all the rest is there.
#[test]
fn nothing_is_missing_without_a_word() {
    struct Torn { places: Vec<u8>, spent: usize, enough: usize, fails: Option<u64> }
    impl Tree for Torn {
        fn top(&self) -> u64 { 0 }
        fn about(&mut self, id: u64) -> Result<About, Problem> {
            self.spent += 1;
            if id % 11 == 3 { return Err(Problem::Damaged) }
            Ok(About { kind: Kind::File, size: id, changed: 0 })
        }
        fn target(&mut self, _: u64) -> Result<String, Problem> { Err(Problem::NotFound) }
        fn list(&mut self, _: u64, after: u64, each: &mut dyn FnMut(u64, Seen) -> bool) -> Result<(), Problem> {
            for (place, what) in (1..).zip(&self.places).skip(after as usize) {
                if self.fails == Some(place) {
                    // The drive had a bad moment, and works the next time.
                    self.fails = None;
                    return Err(Problem::Drive);
                }
                let name = format!("{place}");
                if !each(place, match what { 0 => Seen::Unusable, 1 => Seen::Lost(Problem::Damaged), _ => Seen::Entry(&name, Kind::File) }) { break }
            }
            Ok(())
        }
        fn find(&mut self, _: u64, name: &str) -> Result<u64, Problem> { name.parse().map_err(|_| Problem::NotFound) }
        fn read(&mut self, _: u64, _: u64, _: &mut [u8]) -> Result<usize, Problem> { Err(Problem::NotFound) }
        fn begin(&mut self) { self.spent = 0 }
        fn spent(&self) -> bool { self.spent >= self.enough }
    }
    let mut seed = 5u64;
    let mut random = move |n: u64| { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; seed % n };
    for round in 0..2000 {
        let places: Vec<u8> = (0..random(200)).map(|_| random(2 + round % 9) as u8).collect();
        let fails = Some(random(300)).filter(|at| *at > 0);
        let mut tree = Torn { places: places.clone(), spent: 0, enough: 1 + random(80) as usize, fails };
        let (mut names, mut left_out, mut lost, mut after, mut failed) = (Vec::new(), 0, false, 0, 0);
        loop {
            let answer = tree::answer(&mut tree, &tree::about(0, &Question::List { after, sizes: round % 2 == 0 }));
            let list = match Answer::split(&answer) {
                Ok(list) => Listing::parse(list).unwrap(),
                Err(problem) => { assert_eq!(problem, Problem::Drive); failed += 1; assert!(failed == 1); continue }
            };
            for e in &list.entries {
                let place: u64 = e.name.parse().unwrap();
                if round % 2 == 0 { assert_eq!((e.problem.is_some(), e.about.map(|a| a.size)), (place % 11 == 3, (place % 11 != 3).then_some(place))) }
                names.push(place);
            }
            left_out += list.left_out;
            lost |= list.lost.is_some();
            assert!(list.next == 0 || list.next > after);
            after = list.next;
            if after == 0 { break }
        }
        let which = |f: fn(u8) -> bool| (1..).zip(&places).filter(|(_, w)| f(**w)).map(|(p, _)| p).collect::<Vec<u64>>();
        assert_eq!(names, which(|w| w > 1), "{round}");
        assert_eq!((left_out as usize, lost), (which(|w| w == 0).len(), places.contains(&1)), "{round}");
    }
}

/// What isn't found yet comes later, and what is there is not held back for it.
#[test]
fn a_list_goes_on_after_not_yet() {
    struct Slow(Sample, BTreeMap<u64, usize>);
    impl Tree for Slow {
        fn top(&self) -> u64 { 0 }
        fn about(&mut self, id: u64) -> Result<About, Problem> {
            // Some have to be asked for three times.
            let tries = self.1.entry(id).or_default();
            *tries += 1;
            if id % 5 == 0 && *tries < 3 { return Err(Problem::NotYet) }
            self.0.about(id)
        }
        fn target(&mut self, id: u64) -> Result<String, Problem> { self.0.target(id) }
        fn list(&mut self, id: u64, after: u64, each: &mut dyn FnMut(u64, Seen) -> bool) -> Result<(), Problem> { self.0.list(id, after, each) }
        fn find(&mut self, id: u64, name: &str) -> Result<u64, Problem> { self.0.find(id, name) }
        fn read(&mut self, id: u64, offset: u64, out: &mut [u8]) -> Result<usize, Problem> { self.0.read(id, offset, out) }
    }
    let mut tree = Slow(sample(), BTreeMap::new());
    let (mut names, mut after, mut pauses) = (Vec::new(), 0, 0);
    for _ in 0..5000 {
        let answer = tree::answer(&mut tree, &tree::about(7, &Question::List { after, sizes: true }));
        match Answer::split(&answer) {
            Err(problem) => { assert_eq!(problem, Problem::NotYet); pauses += 1 }
            Ok(list) => {
                let list = Listing::parse(list).unwrap();
                assert!(list.entries.iter().all(|e| e.about.is_some()));
                names.extend(list.entries.into_iter().map(|e| e.name));
                if list.next == 0 { break }
                after = list.next;
            }
        }
    }
    assert!(names.len() == 200 && names.is_sorted() && pauses > 20, "{} {pauses}", names.len());
}
