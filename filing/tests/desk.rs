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
    fn list(&mut self, id: u64, after: &str, each: &mut dyn FnMut(&str, Kind, u64) -> bool) -> Result<(), Problem> {
        let Node::Folder(e) = &self.nodes[id as usize] else { panic!("the desk let a list of something else through") };
        for (name, id) in e.iter().filter(|(n, _)| n.as_str() > after) {
            let kind = match self.nodes[*id as usize] { Node::Folder(_) => Kind::Folder, Node::Link(_) => Kind::Link, _ => Kind::File };
            if !each(name, kind, *id) { break }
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
        let (desk, tree) = (Desk::new(), sample());
        let top = desk.top(&tree);
        let mut s = Service { desk, tree, next: 1 };
        let line = s.line(top);
        (s, line)
    }
    fn line(&mut self, row: Row) -> u64 {
        self.next += 1;
        self.desk.add(self.next, row);
        self.next
    }
    fn ask(&mut self, line: u64, q: Question) -> Result<(Vec<u8>, u64), Problem> {
        let q2 = q.write();
        assert_eq!(Question::parse(&q2), Some(q));
        match self.desk.ask(&mut self.tree, line, &q2) {
            Reply::Say(a) => Answer::split(&a).map(|a| (a.to_vec(), 0)),
            Reply::Line(a, row) => { let line = self.line(row); Ok((Answer::split(&a).unwrap().to_vec(), line)) }
        }
    }
    fn end(&mut self, account: u64) -> usize {
        let lines = self.desk.end(account);
        assert!(lines.iter().all(|l| self.desk.ask(&mut self.tree, *l, &[1]) == Reply::Say(vec![Problem::NotAllowed as u8])));
        lines.len()
    }
    fn open(&mut self, line: u64, name: &str) -> Result<u64, Problem> { self.ask(line, Question::Open(name)).map(|a| a.1) }
    fn hand(&mut self, line: u64, rights: u8) -> Result<(u64, u64), Problem> {
        self.ask(line, Question::Hand { rights }).map(|(a, l)| (l, u64::from_le_bytes(a.try_into().unwrap())))
    }
    fn read(&mut self, line: u64) -> Result<Vec<u8>, Problem> { self.ask(line, Question::Read { offset: 0, length: usize::MAX }).map(|a| a.0) }
    fn names(&mut self, line: u64) -> Result<Vec<Entry>, Problem> {
        let (mut all, mut after) = (Vec::new(), String::new());
        loop {
            let l = Listing::parse(&self.ask(line, Question::List { after: &after, sizes: true })?.0).unwrap();
            all.extend(l.entries);
            if !l.more { return Ok(all) }
            after = all.last().unwrap().name.clone();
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
    for number in [0, 1, s.next + 1, u64::MAX] { assert_eq!(s.read(number), Err(Problem::NotAllowed)) }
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
    let first = s.ask(many, Question::List { after: "", sizes: false }).unwrap().0;
    assert!(first.len() < ROOM && Listing::parse(&first).unwrap().entries.len() == 64);
    let photos = s.open(top, "Photos").unwrap();
    let broken = s.names(photos).unwrap().into_iter().find(|e| e.name == "broken").unwrap();
    assert!(broken.problem == Some(Problem::Damaged) && broken.about.is_none());
    // A list that says there is more, but gives nothing to go on from, would never end.
    assert_eq!(Listing::parse(&[1]), None);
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
    let mut s = Service { desk: Desk::new(), tree, next: 1 };
    let top = s.desk.top(&s.tree);
    let top = s.line(top);
    let photos = s.open(top, "Photos").unwrap();
    for sizes in [false, true] {
        let (mut after, mut seen, mut left_out) = (String::new(), 0, 0);
        loop {
            let l = Listing::parse(&s.ask(photos, Question::List { after: &after, sizes }).unwrap().0).unwrap();
            seen += l.entries.len(); left_out += l.left_out;
            if !l.more { break }
            after = l.entries.last().unwrap().name.clone();
        }
        assert_eq!((seen, left_out), (131, 6));
    }
    assert!(s.open(photos, &longest).is_ok());
    // Nothing but such names.
    s.tree.nodes[1] = Node::Folder([(long("a"), 2)].into());
    let l = Listing::parse(&s.ask(photos, Question::List { after: "", sizes: true }).unwrap().0).unwrap();
    assert!(l.entries.is_empty() && !l.more && l.left_out == 1);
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
        if let Some(first) = q.first_mut() { *first %= 8 }
        if random() % 3 == 0 { q = [&[3][..], ["cat", "Secret", "..", "plan", "link"][(random() % 5) as usize].as_bytes()].concat() }
        // Lines of the app only: they never lead to anything outside of Photos.
        let lines: Vec<u64> = (0..=s.next).filter(|n| *n > photos).collect();
        let line = lines[(random() % lines.len() as u64) as usize];
        match s.desk.ask(&mut s.tree, line, &q) {
            Reply::Say(a) => { assert!(!a.is_empty() && a.len() <= ROOM && !a.windows(6).any(|w| w == b"secret")); let _ = (Listing::parse(&a[1..]), About::parse(&a[1..])); }
            Reply::Line(_, row) => { let l = s.line(row); if s.next > 400 { s.desk.dropped(l); s.next = 400 } }
        }
        if random() % 50 == 0 { let n = photos + 2 + random() % 60; s.desk.dropped(n) }
    }
    assert!(account == 1 && s.desk.open() <= PER_ACCOUNT + 2);
}
