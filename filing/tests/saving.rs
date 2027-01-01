//! Saving through the desk and the side that stores, with everything that can go wrong between.
use filing::client::{load, save, Outcome};
use filing::rights::*;
use filing::*;

struct Files { files: Vec<(Vec<u8>, u64)>, fails: bool }
impl Tree for Files {
    fn top(&self) -> u64 { 0 }
    fn about(&mut self, id: u64) -> Result<About, Problem> {
        Ok(About { kind: if id == 0 { Kind::Folder } else { Kind::File }, size: self.files[id as usize].0.len() as u64, changed: 0 })
    }
    fn target(&mut self, _: u64) -> Result<String, Problem> { Err(Problem::NotFound) }
    fn list(&mut self, _: u64, _: u64, _: &mut dyn FnMut(u64, Seen) -> bool) -> Result<(), Problem> { Ok(()) }
    fn find(&mut self, _: u64, name: &str) -> Result<u64, Problem> { name.parse().map_err(|_| Problem::NotFound) }
    fn read(&mut self, id: u64, offset: u64, out: &mut [u8]) -> Result<usize, Problem> {
        let all = &self.files[id as usize].0;
        let rest = &all[all.len().min(offset as usize)..];
        let n = rest.len().min(out.len()).min(1000);
        out[..n].copy_from_slice(&rest[..n]);
        Ok(n)
    }
    fn revision(&mut self, id: u64) -> Result<u64, Problem> { Ok(self.files[id as usize].1) }
    fn replace(&mut self, id: u64, bytes: Vec<u8>) -> Result<u64, Problem> {
        if self.fails { return Err(Problem::Drive) }
        let file = &mut self.files[id as usize];
        *file = (bytes, file.1 + 1);
        Ok(file.1)
    }
}
/// What happens to the desk's questions of one kind, by the code after the first eight bytes.
#[derive(Clone, Copy, PartialEq)]
enum Lost { Nothing, Question(u8), Answer(u8), Garbage(u8) }
const FINISH: u8 = 0x26;
const PROBE: u8 = 0x27;
struct Service { desk: Desk, storing: Storing, tree: Files, lost: Vec<Lost>, top: u64 }
impl Service {
    fn new() -> Self {
        let mut desk = Desk::with_saving(1);
        let top = desk.top(0).unwrap();
        let files = vec![(vec![], 9), (b"one".to_vec(), 9), (b"two".to_vec(), 9)];
        Service { desk, storing: Storing::default(), tree: Files { files, fails: false }, lost: vec![], top }
    }
    fn say(&mut self, line: u64, q: &[u8]) -> Reply {
        let Service { desk, storing, tree, lost, .. } = self;
        desk.ask(&mut |q| {
            let code = q.get(8).copied().unwrap_or(0);
            match *lost.iter().find(|l| matches!(l, Lost::Question(c) | Lost::Answer(c) | Lost::Garbage(c) if *c == code)).unwrap_or(&Lost::Nothing) {
                Lost::Nothing => storing.answer(tree, q),
                Lost::Question(_) => Answer::problem(Problem::Damaged),
                Lost::Answer(_) => { storing.answer(tree, q); Answer::problem(Problem::Damaged) }
                Lost::Garbage(_) => { storing.answer(tree, q); vec![0; 27] }
            }
        }, line, q)
    }
    fn ask(&mut self, line: u64, q: Question) -> Result<Vec<u8>, Problem> {
        let bytes = q.write();
        assert_eq!(Question::parse(&bytes), Some(q));
        match self.say(line, &bytes) {
            Reply::Say(a) => Answer::split(&a).map(|a| a.to_vec()),
            Reply::Line(..) => panic!("a line"),
        }
    }
    fn hand(&mut self, line: u64, rights: u8) -> Result<(u64, u64), Problem> {
        match self.say(line, &Question::Hand { rights }.write()) {
            Reply::Line(a, line) => Ok((line, u64::from_le_bytes(a[1..].try_into().unwrap()))),
            Reply::Say(a) => Err(Answer::split(&a).unwrap_err()),
        }
    }
    fn file(&mut self, name: &str) -> u64 {
        let Reply::Line(_, line) = self.say(self.top, &Question::Open(name).write()) else { panic!() };
        line
    }
    /// A line to a file, for a new app that may change it, and its account.
    fn app(&mut self, name: &str) -> (u64, u64) {
        let file = self.file(name);
        self.hand(file, READ | CHANGE).unwrap()
    }
    fn save(&mut self, line: u64, base: u64, text: &[u8]) -> Outcome<Problem> {
        save(|q| self.ask(line, q), base, 1, text.len(), text.chunks(60_000))
    }
    fn load(&mut self, line: u64) -> Result<(u64, Vec<u8>), Problem> {
        let mut text = Vec::new();
        load(|q| self.ask(line, q), |b| text.extend_from_slice(b)).map(|revision| (revision, text))
    }
    fn begin(&mut self, line: u64, length: usize) -> Result<Draft, Problem> {
        self.ask(line, Question::Begin { base: 9, edits: 1, length }).map(|a| Draft::decode(&a).unwrap())
    }
}
fn refused(problem: Problem) -> Outcome<Problem> { Outcome::NotSaved(problem) }

#[test]
fn what_was_saved_is_there_for_everyone() {
    let mut s = Service::new();
    let (a, _) = s.app("1");
    assert_eq!(s.load(a), Ok((9, b"one".to_vec())));
    for (i, length) in [0, 1, 4095, 4096, 4097, 100_000, MAX_BYTES].into_iter().enumerate() {
        let text: Vec<u8> = (0..length).map(|n| (n * 31 >> 3) as u8).collect();
        let base = 9 + i as u64;
        assert_eq!(s.save(a, base, &text), Outcome::Told(Row::Saved(base + 1)));
        let (b, account) = s.app("1");
        assert!(s.load(b) == Ok((base + 1, text)), "{length}");
        s.desk.end(account);
    }
    assert_eq!(s.save(a, 16, &vec![0; MAX_BYTES + 1]), refused(Problem::TooLarge));
    assert_eq!((s.tree.files[2].clone(), s.storing.held()), ((b"two".to_vec(), 9), 0));
}

#[test]
fn nobody_saves_without_the_right_to() {
    let mut s = Service::new();
    let file = s.file("1");
    for rights in [0, READ, ALL] {
        let (line, _) = s.hand(file, rights).unwrap();
        assert_eq!(s.save(line, 9, b"x"), refused(Problem::NotAllowed));
        assert_eq!(s.hand(line, READ | CHANGE), Err(Problem::NotAllowed));
    }
    // Only for a file, only with the right to read it, and not for the shell's own lines.
    assert_eq!(s.hand(s.top, READ | CHANGE), Err(Problem::NotAFile));
    assert_eq!(s.hand(file, CHANGE), Err(Problem::NotAllowed));
    assert_eq!(s.save(file, 9, b"x"), refused(Problem::NotAllowed));
    // Whoever has it can pass it on, or less.
    let (a, account) = s.app("1");
    let (copy, same) = s.hand(a, READ | CHANGE).unwrap();
    let (less, _) = s.hand(a, READ).unwrap();
    assert_eq!((same, s.save(less, 9, b"x")), (account, refused(Problem::NotAllowed)));
    assert_eq!(s.save(copy, 9, b"x"), Outcome::Told(Row::Saved(10)));
    s.desk.end(account);
    for line in [a, copy, less] { assert_eq!(s.save(line, 10, b"y"), refused(Problem::NotAllowed)) }
    // A desk that wasn't told its birth saves nothing.
    s.desk = Desk::with_saving(0);
    s.top = s.desk.top(0).unwrap();
    let (a, _) = s.app("1");
    assert_eq!(s.save(a, 10, b"y"), refused(Problem::CantChange));
    assert_eq!(s.tree.files[1], (b"x".to_vec(), 10));
}

#[test]
fn a_draft_belongs_to_whoever_began_it() {
    let mut s = Service::new();
    let ((a, _), (b, _)) = (s.app("1"), s.app("1"));
    let draft = s.begin(a, 4).unwrap();
    s.ask(a, Question::Piece { draft, offset: 0, bytes: b"mi" }).unwrap();
    assert_eq!(s.ask(b, Question::Piece { draft, offset: 2, bytes: b"ne" }), Err(Problem::BadQuestion));
    assert_eq!(s.ask(b, Question::Finish { draft, edits: 1 }), Err(Problem::BadQuestion));
    s.ask(a, Question::Piece { draft, offset: 2, bytes: b"ne" }).unwrap();
    s.ask(a, Question::Finish { draft, edits: 1 }).unwrap();
    assert_eq!(s.tree.files[1], (b"mine".to_vec(), 10));
}

#[test]
fn whoever_comes_second_overwrites_nothing() {
    let mut s = Service::new();
    let ((a, _), (b, _)) = (s.app("1"), s.app("1"));
    let draft = s.begin(a, 0).unwrap();
    assert_eq!(s.save(b, 9, b"new"), Outcome::Told(Row::Saved(10)));
    // It was the right version when this one began.
    let report = s.ask(a, Question::Finish { draft, edits: 1 }).unwrap();
    assert_eq!(report[65..], [&[3][..], &[0; 8]].concat()); // refused, since it was changed
    assert_eq!(s.save(a, 9, b"old"), refused(Problem::Changed));
    assert_eq!(s.tree.files[1], (b"new".to_vec(), 10));
}

#[test]
fn a_text_that_is_not_whole_is_not_saved() {
    let mut s = Service::new();
    let (a, account) = s.app("1");
    for (offset, bytes) in [(1, &b"x"[..]), (0, b""), (0, b"12345"), (usize::MAX, b"x")] {
        let draft = s.begin(a, 4).unwrap();
        assert!(s.ask(a, Question::Piece { draft, offset, bytes }).is_err());
        assert!(s.ask(a, Question::Finish { draft, edits: 1 }).is_err());
        assert_eq!(s.storing.held(), 0);
    }
    // Too early, and for another text than it was begun with.
    for edits in [1, 2] {
        let draft = s.begin(a, 1).unwrap();
        if edits == 2 { s.ask(a, Question::Piece { draft, offset: 0, bytes: b"x" }).unwrap(); }
        assert_eq!(s.ask(a, Question::Finish { draft, edits }).unwrap()[65], 5); // not taken
    }
    assert_eq!((s.tree.files[1].clone(), s.storing.held()), ((b"one".to_vec(), 9), 0));
    // What was begun doesn't stay behind, whatever ends it.
    for end in 0..3 {
        let (b, other) = s.app("2");
        s.begin(b, 1000).unwrap();
        assert_eq!(s.storing.held(), 1000);
        match end { 0 => s.desk.dropped(b), 1 => drop(s.desk.end(other)), _ => drop(s.begin(b, 7)) }
        let Service { desk, storing, tree, .. } = &mut s;
        desk.tidy(&mut |q| storing.answer(tree, q));
        assert_eq!(s.storing.held(), if end == 2 { 7 } else { 0 });
    }
    s.desk.end(account);
}

/// Whatever gets lost between the two, "saved" is only said if it was, and "not saved" only if not.
#[test]
fn lost_messages_never_lead_to_a_false_answer() {
    use Lost::*;
    for (lost, told) in [
        (vec![Question(FINISH)], Row::NotSaved(Reason::NeverBegan)),
        (vec![Answer(FINISH)], Row::Saved(10)),
        (vec![Garbage(FINISH)], Row::Saved(10)),
        (vec![Question(FINISH), Question(PROBE)], Row::Pending),
        (vec![Answer(FINISH), Answer(PROBE)], Row::Pending),
        (vec![Garbage(FINISH), Garbage(PROBE)], Row::Pending),
    ] {
        let mut s = Service::new();
        let ((a, _), (b, _)) = (s.app("1"), s.app("2"));
        s.lost = lost.clone();
        assert_eq!(s.save(a, 9, b"new"), Outcome::Told(told));
        let saved = s.tree.files[1] == (b"new".to_vec(), 10);
        assert!(saved || s.tree.files[1] == (b"one".to_vec(), 9));
        match told { Row::Saved(_) => assert!(saved), Row::NotSaved(_) => assert!(!saved), _ => {
            // Nobody saves until it is known what became of that one.
            assert_eq!(s.save(b, 9, b"x"), refused(Problem::Busy));
        } }
        s.lost.clear();
        assert_eq!(s.save(b, 9, b"x"), Outcome::Told(Row::Saved(10)));
        assert_eq!(s.storing.held(), 0);
    }
}

#[test]
fn after_a_write_that_failed_nothing_is_saved() {
    let mut s = Service::new();
    let ((a, _), (b, _)) = (s.app("1"), s.app("2"));
    s.tree.fails = true;
    assert_eq!(s.save(a, 9, b"new"), Outcome::Told(Row::Doubt));
    s.tree.fails = false;
    for line in [a, b] { assert_eq!(s.save(line, 9, b"x"), refused(Problem::Doubt)) }
    assert!(s.load(a).is_ok());
}

/// A new desk can't take over from one whose saves it knows nothing of.
#[test]
fn a_new_desk_needs_a_new_reader() {
    let mut s = Service::new();
    let (a, _) = s.app("1");
    assert_eq!(s.save(a, 9, b"new"), Outcome::Told(Row::Saved(10)));
    s.desk = Desk::with_saving(2);
    s.top = s.desk.top(0).unwrap();
    let (a, _) = s.app("1");
    assert_eq!(s.save(a, 10, b"x"), refused(Problem::Doubt));
    s.storing = Storing::default();
    assert_eq!(s.save(a, 10, b"x"), Outcome::Told(Row::Saved(11)));
}

/// An app can't send what only the desk may, nor anything else that leads somewhere.
#[test]
fn the_questions_of_the_desk_are_of_no_use_to_apps() {
    let mut s = Service::new();
    let (a, _) = s.app("1");
    for code in 0x0A..=0xFF {
        for length in [0, 8, 17, 73] {
            assert_eq!(s.say(a, &[vec![code], vec![1; length]].concat()), Reply::Say(vec![Problem::BadQuestion as u8]), "{code:x}");
        }
    }
    let mut seed = 3u64;
    let mut random = move || { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; seed };
    for _ in 0..50_000 {
        let length = (random() % 40) as usize;
        let q: Vec<u8> = [6 + (random() % 4) as u8].into_iter().chain((0..length).map(|_| (random() % 3) as u8)).collect();
        s.say(a, &q);
    }
    assert_eq!(s.tree.files[2], (b"two".to_vec(), 9));
}

/// Files of a reader that can't change them are only read.
#[test]
fn a_tree_that_can_not_be_changed_says_so() {
    struct Old;
    impl Tree for Old {
        fn top(&self) -> u64 { 0 }
        fn about(&mut self, _: u64) -> Result<About, Problem> { Ok(About { kind: Kind::File, size: 1, changed: 0 }) }
        fn target(&mut self, _: u64) -> Result<String, Problem> { Err(Problem::NotFound) }
        fn list(&mut self, _: u64, _: u64, _: &mut dyn FnMut(u64, Seen) -> bool) -> Result<(), Problem> { Ok(()) }
        fn find(&mut self, _: u64, _: &str) -> Result<u64, Problem> { Ok(1) }
        fn read(&mut self, _: u64, _: u64, _: &mut [u8]) -> Result<usize, Problem> { Ok(1) }
    }
    let (mut desk, mut storing) = (Desk::with_saving(1), Storing::default());
    desk.top(0).unwrap();
    let mut ask = |line: u64, q: Question| desk.ask(&mut |q| storing.answer(&mut Old, q), line, &q.write());
    let Reply::Line(_, file) = ask(1, Question::Open("a")) else { panic!() };
    let Reply::Line(_, line) = ask(file, Question::Hand { rights: READ | CHANGE }) else { panic!() };
    for q in [Question::ReadVersion { offset: 0, length: 9 }, Question::Begin { base: 1, edits: 1, length: 1 }] {
        assert_eq!(ask(line, q), Reply::Say(vec![Problem::CantChange as u8]));
    }
    assert!(matches!(ask(line, Question::Read { offset: 0, length: 9 }), Reply::Say(a) if a[0] == 0));
}
