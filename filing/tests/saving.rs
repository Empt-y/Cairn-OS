//! Saving through the desk and the side that stores, with everything that can go wrong between.
use filing::client::{change, load, save, Outcome};
use filing::rights::*;
use filing::*;

/// What goes wrong, and when.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Fails { Never, Recover(Problem), Room(Problem), Prepare(Problem), Publish }
/// The names stand in the order of the numbers. What was removed has an empty one. `folders` are empty,
/// unless `full` has them.
struct Files { files: Vec<(Vec<u8>, u64)>, names: Vec<String>, new: Option<String>, folders: Vec<u64>, full: Vec<u64>, change: Option<(u64, Option<String>)>, fails: Fails, lasts: Result<bool, Problem>, next: Vec<u8>, room: bool, did: Vec<&'static str> }
impl Tree for Files {
    fn top(&self) -> u64 { 0 }
    fn about(&mut self, id: u64) -> Result<About, Problem> {
        Ok(About { kind: if id == 0 || self.folders.contains(&id) { Kind::Folder } else { Kind::File }, size: self.files[id as usize].0.len() as u64, changed: 0 })
    }
    fn target(&mut self, _: u64) -> Result<String, Problem> { Err(Problem::NotFound) }
    fn list(&mut self, id: u64, _: u64, each: &mut dyn FnMut(u64, Seen) -> bool) -> Result<(), Problem> {
        if self.full.contains(&id) { each(1, Seen::Unusable); }
        Ok(())
    }
    fn prepare_folder(&mut self, folder: u64, name: &str) -> Result<u64, Problem> {
        let id = self.prepare_new(folder, name, vec![])?;
        self.folders.push(id);
        Ok(id)
    }
    fn prepare_rename(&mut self, _: u64, name: &str, to: &str) -> Result<(), Problem> {
        assert!(self.find(0, to).is_err(), "{to} would be replaced");
        self.prepare(0, vec![])?;
        self.change = Some((self.find(0, name)?, Some(to.into())));
        Ok(())
    }
    fn prepare_remove(&mut self, _: u64, name: &str) -> Result<(), Problem> {
        self.prepare(0, vec![])?;
        let id = self.find(0, name)?;
        assert!(!self.full.contains(&id), "something in {name} would be lost");
        self.change = Some((id, None));
        Ok(())
    }
    fn publish_names(&mut self) -> Result<(), Problem> {
        match self.change.take() {
            _ if self.fails == Fails::Publish => { self.did.push("publish"); Err(Problem::Drive) }
            None => self.publish(self.files.len() as u64).map(|_| ()),
            Some((id, to)) => { self.did.push("publish"); self.names[id as usize] = to.unwrap_or_default(); Ok(()) }
        }
    }
    fn find(&mut self, _: u64, name: &str) -> Result<u64, Problem> {
        self.names.iter().position(|n| n == name).map(|i| i as u64).ok_or(Problem::NotFound)
    }
    fn vacant(&mut self, folder: u64, name: &str) -> Result<bool, Problem> {
        assert_eq!(folder, 0);
        self.lasts?;
        Ok(self.find(0, name).is_err())
    }
    fn room_for_new(&mut self, folder: u64, length: usize) -> Result<bool, Problem> { self.room(folder, length) }
    fn prepare_new(&mut self, folder: u64, name: &str, bytes: Vec<u8>) -> Result<u64, Problem> {
        assert!(folder == 0 && self.find(0, name).is_err(), "{name} would be replaced");
        self.prepare(0, bytes)?;
        self.new = Some(name.into());
        Ok(self.files.len() as u64)
    }
    fn read(&mut self, id: u64, offset: u64, out: &mut [u8]) -> Result<usize, Problem> {
        let all = &self.files[id as usize].0;
        let rest = &all[all.len().min(offset as usize)..];
        let n = rest.len().min(out.len()).min(1000);
        out[..n].copy_from_slice(&rest[..n]);
        Ok(n)
    }
    fn revision(&mut self, id: u64) -> Result<u64, Problem> { Ok(self.files[id as usize].1) }
    fn lasts(&self) -> Result<bool, Problem> { self.lasts }
    fn recover(&mut self) -> Result<(), Problem> {
        self.did.push("recover");
        if let Fails::Recover(why) = self.fails { Err(why) } else { Ok(()) }
    }
    fn room(&mut self, _: u64, _: usize) -> Result<bool, Problem> {
        self.did.push("room");
        if let Fails::Room(why) = self.fails { Err(why) } else { Ok(self.room) }
    }
    fn prepare(&mut self, _: u64, bytes: Vec<u8>) -> Result<(), Problem> {
        self.did.push("prepare");
        if let Fails::Prepare(why) = self.fails { return Err(why) }
        self.next = bytes;
        Ok(())
    }
    fn publish(&mut self, id: u64) -> Result<u64, Problem> {
        self.did.push("publish");
        if self.fails == Fails::Publish { return Err(Problem::Drive) }
        if let Some(name) = self.new.take() {
            assert_eq!(id, self.files.len() as u64);
            self.names.push(name);
            self.files.push((vec![], 99));
        }
        let file = &mut self.files[id as usize];
        *file = (std::mem::take(&mut self.next), file.1 + 1);
        Ok(file.1)
    }
}
/// What happens to the desk's questions of one kind, by the code after the first eight bytes.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Lost { Nothing, Question(u8), Answer(u8), Garbage(u8) }
const FINISH: u8 = 0x26;
const PROBE: u8 = 0x27;
struct Service { desk: Desk, storing: Storing, tree: Files, lost: Vec<Lost>, top: u64 }
impl Service {
    fn new() -> Self {
        let mut desk = Desk::with_saving(2, Mark::Clean);
        let top = desk.top(0).unwrap();
        let files = vec![(vec![], 9), (b"one".to_vec(), 9), (b"two".to_vec(), 9)];
        Service { desk, storing: Storing::default(), tree: Files { files, names: ["top", "1", "2"].map(String::from).into(), new: None, folders: vec![], full: vec![], change: None, fails: Fails::Never, lasts: Ok(false), next: vec![], room: true, did: vec![] }, lost: vec![], top }
    }
    fn say(&mut self, line: u64, q: &[u8]) -> Reply {
        let Service { desk, storing, tree, lost, .. } = self;
        desk.ask(&mut |q| {
            let code = q.get(8).copied().unwrap_or(0);
            match *lost.iter().find(|l| matches!(l, Lost::Question(c) | Lost::Answer(c) | Lost::Garbage(c) if *c == code)).unwrap_or(&Lost::Nothing) {
                Lost::Nothing => storing.answer(tree, q),
                Lost::Question(_) => Answer::problem(Problem::Damaged),
                Lost::Answer(_) => { storing.answer(tree, q); Answer::problem(Problem::Damaged) }
                Lost::Garbage(_) => { storing.answer(tree, q); vec![0; 35] }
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
    fn new_file(&mut self, line: u64, name: &str) -> Result<(u64, u64), Problem> {
        match self.say(line, &Question::New(name).write()) {
            Reply::Line(a, line) => Ok((line, u64::from_le_bytes(a[1..].try_into().unwrap()))),
            Reply::Say(a) => Err(Answer::split(&a).unwrap_err()),
        }
    }
    /// A line to one name, good for these.
    fn name(&mut self, line: u64, name: &str, rights: u8) -> Result<u64, Problem> {
        let question = Question::Name { rights, name };
        assert_eq!(Question::parse(&question.write()), Some(question));
        match self.say(line, &question.write()) {
            Reply::Line(_, line) => Ok(line),
            Reply::Say(a) => Err(Answer::split(&a).unwrap_err()),
        }
    }
    fn change(&mut self, line: u64, what: Question) -> Outcome<Problem> { change(|q| self.ask(line, q), what) }
    /// What is there, apart from the top.
    fn names(&self) -> Vec<&str> { self.tree.names[1..].iter().map(|n| n.as_str()).filter(|n| !n.is_empty()).collect() }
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
    fn mark(&mut self) -> Option<Mark> { mark_of(&self.storing.answer(&mut self.tree, MARK)) }
    /// Both services start again over the same files, and get a line to the first one.
    fn again(&mut self, birth: u64, mark: Mark) -> u64 {
        self.storing = Storing::default();
        self.desk = Desk::with_saving(birth, mark);
        self.top = self.desk.top(0).unwrap();
        self.tree.did.clear();
        self.app("1").0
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
    s.desk = Desk::with_saving(0, Mark::Clean);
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
    s.tree.fails = Fails::Publish;
    assert_eq!(s.save(a, 9, b"new"), Outcome::Told(Row::Doubt));
    s.tree.fails = Fails::Never;
    for line in [a, b] { assert_eq!(s.save(line, 9, b"x"), refused(Problem::Doubt)) }
    // Whoever opens it to change it learns that before typing, and reading goes on.
    assert_eq!(s.load(a), Err(Problem::Doubt));
    assert!(s.ask(a, Question::Read { offset: 0, length: 9 }).is_ok());
    assert_eq!(s.mark(), Some(Mark::Doubt));
}

/// A new desk can't take over from one whose saves it knows nothing of.
#[test]
fn a_new_desk_needs_a_new_reader() {
    let mut s = Service::new();
    let (a, _) = s.app("1");
    assert_eq!(s.save(a, 9, b"new"), Outcome::Told(Row::Saved(10)));
    s.desk = Desk::with_saving(3, Mark::Clean);
    s.top = s.desk.top(0).unwrap();
    let (a, _) = s.app("1");
    assert_eq!(s.save(a, 10, b"x"), refused(Problem::Doubt));
    s.storing = Storing::default();
    assert_eq!(s.save(a, 10, b"x"), Outcome::Told(Row::Saved(11)));
}

/// Where files last, nothing is written before the barrier, and that comes once for each desk.
#[test]
fn where_files_last_the_barrier_comes_first() {
    let mut s = Service::new();
    s.tree.lasts = Ok(true);
    for (birth, mark) in [(2, Mark::Clean), (3, Mark::Clean), (9, Mark::Outstanding)] {
        let a = s.again(birth, mark);
        let (revision, _) = s.load(a).unwrap();
        // Reading alone is no reason to write anything, and says nothing about earlier saves.
        assert!(s.tree.did.is_empty() && s.mark().is_none());
        for i in 1..3 { assert_eq!(s.save(a, revision + i - 1, b"new"), Outcome::Told(Row::Saved(revision + i))) }
        assert_eq!(s.tree.did, ["recover", "room", "prepare", "publish", "room", "prepare", "publish"]);
        assert_eq!(s.mark(), Some(Mark::Clean));
    }
    let a = s.again(10, Mark::Doubt);
    assert_eq!((s.load(a), s.save(a, 15, b"x")), (Err(Problem::Doubt), refused(Problem::Doubt)));
    assert!(s.tree.did.is_empty());
}

#[test]
fn what_goes_wrong_is_said_as_it_is() {
    use Fails::*;
    for (fails, told, mark, later) in [
        // It couldn't be written, so nothing is saved any more.
        (Recover(Problem::Doubt), refused(Problem::Doubt), Mark::Doubt, refused(Problem::Doubt)),
        (Room(Problem::Doubt), refused(Problem::Doubt), Mark::Doubt, refused(Problem::Doubt)),
        (Prepare(Problem::Doubt), Outcome::Told(Row::Doubt), Mark::Doubt, refused(Problem::Doubt)),
        (Publish, Outcome::Told(Row::Doubt), Mark::Doubt, refused(Problem::Doubt)),
        // The barrier wasn't passed. The next service may try again.
        (Recover(Problem::Drive), refused(Problem::Drive), Mark::Outstanding, refused(Problem::Doubt)),
        // Nothing was written.
        (Room(Problem::TooLarge), refused(Problem::TooLarge), Mark::Clean, Outcome::Told(Row::Saved(10))),
        (Prepare(Problem::NoRoom), Outcome::Told(Row::NotSaved(Reason::NoSpace)), Mark::Clean, Outcome::Told(Row::Saved(10))),
    ] {
        let mut s = Service::new();
        s.tree.lasts = Ok(true);
        let a = s.again(2, Mark::Clean);
        s.tree.fails = fails;
        assert_eq!((s.save(a, 9, b"new"), s.mark()), (told, Some(mark)), "{fails:?}");
        assert_eq!((s.tree.files[1].clone(), s.storing.held()), ((b"one".to_vec(), 9), 0));
        s.tree.fails = Never;
        assert_eq!(s.save(a, 9, b"new"), later, "{fails:?}");
        // Another service saves again, unless there is doubt.
        let (a, revision) = (s.again(3, mark), s.tree.files[1].1);
        let is = s.save(a, revision, b"again");
        assert_eq!(is, if mark == Mark::Doubt { refused(Problem::Doubt) } else { Outcome::Told(Row::Saved(revision + 1)) });
    }
    let mut s = Service::new();
    s.tree.lasts = Ok(true);
    let a = s.again(2, Mark::Clean);
    s.tree.room = false;
    assert_eq!(s.save(a, 9, b"new"), refused(Problem::NoRoom));
    // A disk that isn't sound isn't written at all.
    s.tree.lasts = Err(Problem::Unsound);
    let a = s.again(3, Mark::Clean);
    for _ in 0..2 { assert_eq!(s.save(a, 9, b"new"), refused(Problem::Unsound)) }
    assert!(s.tree.did.is_empty() && s.mark().is_none());
}

/// An app can't send what only the desk may, nor anything else that leads somewhere.
#[test]
fn the_questions_of_the_desk_are_of_no_use_to_apps() {
    let mut s = Service::new();
    let (a, _) = s.app("1");
    for code in 0x0F..=0xFF {
        for length in [0, 8, 17, 73] {
            assert_eq!(s.say(a, &[vec![code], vec![1; length]].concat()), Reply::Say(vec![Problem::BadQuestion as u8]), "{code:x}");
        }
    }
    // Those before it are for a line to a name or a folder, which this one isn't.
    for code in 0x0B..0x0F {
        for length in [0, 8, 17, 73] {
            assert!(matches!(s.say(a, &[vec![code], vec![1; length]].concat()), Reply::Say(answer) if Answer::split(&answer).is_err()), "{code:x}");
        }
    }
    let mut seed = 3u64;
    let mut random = move || { seed ^= seed << 13; seed ^= seed >> 7; seed ^= seed << 17; seed };
    for _ in 0..50_000 {
        let length = (random() % 40) as usize;
        let q: Vec<u8> = [6 + (random() % 9) as u8].into_iter().chain((0..length).map(|_| (random() % 3) as u8)).collect();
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
    let (mut desk, mut storing) = (Desk::with_saving(2, Mark::Clean), Storing::default());
    desk.top(0).unwrap();
    let mut ask = |line: u64, q: Question| desk.ask(&mut |q| storing.answer(&mut Old, q), line, &q.write());
    let Reply::Line(_, file) = ask(1, Question::Open("a")) else { panic!() };
    let Reply::Line(_, line) = ask(file, Question::Hand { rights: READ | CHANGE }) else { panic!() };
    for q in [Question::ReadVersion { offset: 0, length: 9 }, Question::Begin { base: 1, edits: 1, length: 1 }] {
        assert_eq!(ask(line, q), Reply::Say(vec![Problem::CantChange as u8]));
    }
    assert!(matches!(ask(line, Question::Read { offset: 0, length: 9 }), Reply::Say(a) if a[0] == 0));
}

#[test]
fn a_new_file_is_there_once_it_is_saved() {
    let mut s = Service::new();
    // The shell names it, or an app that may make files there.
    let (maker, account) = s.hand(s.top, MAKE).unwrap();
    for (from, name) in [(s.top, "a"), (maker, "b")] {
        let (new, whose) = s.new_file(from, name).unwrap();
        assert_eq!(whose == account, from == maker);
        assert_eq!(s.load(new), Ok((NOTHING, vec![])));
        assert_eq!(s.tree.find(0, name), Err(Problem::NotFound));
        // It goes on with the same line.
        assert_eq!(s.save(new, NOTHING, b"first"), Outcome::Told(Row::Saved(100)));
        assert_eq!(s.save(new, 100, b"second"), Outcome::Told(Row::Saved(101)));
        assert_eq!(s.save(new, NOTHING, b"again"), refused(Problem::Changed));
        let (reader, _) = s.app(name);
        assert_eq!(s.load(reader), Ok((101, b"second".to_vec())));
        assert_eq!(s.save(reader, 101, b"third"), Outcome::Told(Row::Saved(102)));
        assert_eq!(s.save(new, 101, b"fourth"), refused(Problem::Changed));
    }
    // One without anything in it, and a long one.
    for (name, length) in [("empty", 0), ("long", MAX_BYTES)] {
        let (new, _) = s.new_file(maker, name).unwrap();
        assert_eq!(s.save(new, NOTHING, &vec![7; length]), Outcome::Told(Row::Saved(100)));
        assert_eq!(s.tree.files.last().unwrap().0, vec![7; length]);
    }
    assert_eq!(s.storing.held(), 0);
}

#[test]
fn a_line_to_a_new_file_leads_to_it_once_it_is_there() {
    let mut s = Service::new();
    let (maker, account) = s.hand(s.top, MAKE).unwrap();
    let (new, _) = s.new_file(maker, "new").unwrap();
    let (before, _) = s.hand(new, 0).unwrap();
    assert_eq!(s.save(new, NOTHING, b"text"), Outcome::Told(Row::Saved(100)));
    assert_eq!(About::parse(&s.ask(new, Question::About).unwrap()).map(|(a, _)| (a.kind, a.size)), Some((Kind::File, 4)));
    // No other line changes with it, and none gets a right by it.
    for line in [before, maker] { assert_eq!(s.save(line, 100, b"x"), refused(Problem::NotAllowed)) }
    for rights in [CHANGE, READ | CHANGE, MAKE, READ] { assert_eq!(s.hand(new, rights), Err(Problem::NotAllowed)) }
    assert_eq!(s.desk.end(account).len(), 3);
    assert_eq!(s.save(new, 100, b"x"), refused(Problem::NotAllowed));
}

#[test]
fn no_folder_gives_an_app_the_right_to_change_or_make() {
    let mut s = Service::new();
    let (folder, _) = s.hand(s.top, ALL).unwrap();
    let Reply::Line(_, file) = s.say(folder, &Question::Open("1").write()) else { panic!() };
    assert_eq!(s.load(file), Ok((9, b"one".to_vec())));
    assert_eq!(s.save(file, 9, b"x"), refused(Problem::NotAllowed));
    for line in [folder, file] {
        for rights in [READ | CHANGE, CHANGE, MAKE, ALL | CHANGE | MAKE, FOLDER, RENAME, REMOVE, 255] { assert_eq!(s.hand(line, rights), Err(Problem::NotAllowed)) }
    }
}

#[test]
fn a_new_file_never_takes_the_place_of_another() {
    let mut s = Service::new();
    let (maker, _) = s.hand(s.top, MAKE).unwrap();
    assert_eq!(s.new_file(maker, "1"), Err(Problem::Exists));
    let lines: Vec<u64> = (0..3).map(|_| s.new_file(maker, "new").unwrap().0).collect();
    // One is saved while another is under way.
    let draft = s.ask(lines[0], Question::Begin { base: NOTHING, edits: 1, length: 0 }).unwrap();
    assert_eq!(s.save(s.top, NOTHING, b"x"), refused(Problem::NotAllowed));
    let (other, _) = s.new_file(s.top, "new").unwrap();
    assert_eq!(s.save(other, NOTHING, b"theirs"), Outcome::Told(Row::Saved(100)));
    let report = s.ask(lines[0], Question::Finish { draft: Draft::decode(&draft).unwrap(), edits: 1 }).unwrap();
    assert_eq!(report[65..], [&[3][..], &[0; 8]].concat()); // refused, since it was changed
    for line in lines {
        // Not even for whoever knows the version that is there now.
        for base in [NOTHING, 1, 99, 100] { assert!(matches!(s.save(line, base, b"mine"), Outcome::NotSaved(_))) }
    }
    assert_eq!((s.tree.files.len(), s.tree.files[3].clone()), (4, (b"theirs".to_vec(), 100)));
}

#[test]
fn who_makes_files_can_do_nothing_else() {
    let mut s = Service::new();
    let ((maker, account), (file, _)) = (s.hand(s.top, MAKE).unwrap(), s.app("1"));
    let (new, _) = s.new_file(maker, "new").unwrap();
    for made in [false, true] {
        for line in [maker, new] {
            assert_eq!(s.ask(line, Question::List { after: 0, sizes: false }), Err(Problem::NotAllowed));
            assert_eq!(s.ask(line, Question::Open("1")), Err(Problem::NotAllowed));
            assert_eq!(s.ask(line, Question::Read { offset: 0, length: 9 }), Err(Problem::NotAllowed));
            for rights in [READ, LIST, OPEN, ALL, READ | CHANGE, READ | MAKE, MAKE | CHANGE] { assert_eq!(s.hand(line, rights), Err(Problem::NotAllowed)) }
        }
        assert_eq!(s.load(maker), Err(Problem::NotAllowed));
        assert_eq!(s.load(new).is_ok(), !made);
        assert_eq!(s.save(maker, NOTHING, b"x"), refused(Problem::NotAllowed));
        assert_eq!((s.hand(new, MAKE), s.new_file(new, "more")), (Err(Problem::NotAllowed), Err(Problem::NotAllowed)));
        if !made { assert_eq!(s.save(new, NOTHING, b"x"), Outcome::Told(Row::Saved(100))) }
    }
    // Nothing else gives the right to, not even all there is to read.
    let (all, _) = s.hand(s.top, ALL).unwrap();
    for line in [file, all] { assert_eq!((s.hand(line, MAKE), s.new_file(line, "more")), (Err(Problem::NotAllowed), Err(Problem::NotAllowed))) }
    let plain = s.file("1");
    assert_eq!((s.hand(plain, MAKE), s.new_file(plain, "more")), (Err(Problem::NotAFolder), Err(Problem::NotAFolder)));
    // Names that lead elsewhere, or that people would take for another.
    let long = "x".repeat(61);
    for name in ["", ".", "..", "a/b", "/", "a\0", "caf\u{e9}", "what?", " a", "a ", "a  #1", "a\\b", "\"a\"", "a\nb", &long] {
        assert_eq!(s.new_file(maker, name), Err(Problem::BadName), "{name:?}");
    }
    // It can be passed on, and ends with the account.
    let (copy, same) = s.hand(maker, MAKE).unwrap();
    assert_eq!(same, account);
    let (last, _) = s.new_file(copy, "last").unwrap();
    let lines = s.desk.end(account);
    assert_eq!(lines.len(), 4);
    for line in [maker, copy] { assert_eq!(s.new_file(line, "more"), Err(Problem::NotAllowed)) }
    for line in [new, last] { assert_eq!(s.save(line, NOTHING, b"x"), refused(Problem::NotAllowed)) }
    // What is refused leaves no line behind.
    let (maker, _) = s.hand(s.top, MAKE).unwrap();
    let open = s.desk.open();
    for _ in 0..300 { assert!(s.new_file(maker, "1").is_err() && s.new_file(s.top, "?").is_err()) }
    assert_eq!(s.desk.open(), open);
}

/// Whatever gets lost, "saved" is only said of a file that is there, and the line then leads to it.
#[test]
fn lost_messages_about_a_new_file() {
    use Lost::*;
    for (lost, told) in [
        (vec![Question(FINISH)], Row::NotSaved(Reason::NeverBegan)),
        (vec![Answer(FINISH)], Row::Saved(100)),
        (vec![Garbage(FINISH)], Row::Saved(100)),
        (vec![Question(FINISH), Question(PROBE)], Row::Pending),
        (vec![Answer(FINISH), Answer(PROBE)], Row::Pending),
    ] {
        let mut s = Service::new();
        let (new, _) = s.new_file(s.top, "new").unwrap();
        s.lost = lost;
        assert_eq!(s.save(new, NOTHING, b"text"), Outcome::Told(told));
        s.lost.clear();
        let is_there = s.tree.files.get(3) == Some(&(b"text".to_vec(), 100));
        match told { Row::Saved(_) => assert!(is_there), Row::NotSaved(_) => assert!(!is_there), _ => {} }
        let again = s.save(new, if is_there { 100 } else { NOTHING }, b"more");
        assert_eq!(again, Outcome::Told(Row::Saved(if is_there { 101 } else { 100 })));
        assert_eq!((s.tree.files.len(), s.storing.held()), (4, 0));
    }
}

#[test]
fn a_new_file_that_fails_is_not_there() {
    use Fails::*;
    for (fails, told) in [
        (Recover(Problem::Doubt), refused(Problem::Doubt)),
        (Room(Problem::Doubt), refused(Problem::Doubt)),
        (Publish, Outcome::Told(Row::Doubt)),
        (Prepare(Problem::NoRoom), Outcome::Told(Row::NotSaved(Reason::NoSpace))),
    ] {
        let mut s = Service::new();
        s.tree.lasts = Ok(true);
        s.again(2, Mark::Clean);
        let (new, _) = s.new_file(s.top, "new").unwrap();
        assert!(s.tree.did.is_empty(), "nothing is written before it is saved");
        s.tree.fails = fails;
        assert_eq!(s.save(new, NOTHING, b"x"), told, "{fails:?}");
        assert_eq!((s.tree.files.len(), s.storing.held()), (3, 0));
        s.tree.fails = Never;
        if s.mark() == Some(Mark::Doubt) {
            assert_eq!((s.load(new), s.new_file(s.top, "more")), (Err(Problem::Doubt), Err(Problem::Doubt)));
        } else {
            assert_eq!(s.save(new, NOTHING, b"x"), Outcome::Told(Row::Saved(100)));
        }
    }
    let mut s = Service::new();
    s.tree.lasts = Err(Problem::Unsound);
    s.again(3, Mark::Clean);
    assert_eq!(s.new_file(s.top, "new"), Err(Problem::Unsound));
}

const DONE: Outcome<Problem> = Outcome::Told(Row::Saved(1));
#[test]
fn names_change_as_asked() {
    let mut s = Service::new();
    let (reader, _) = s.app("1");
    let one = s.name(s.top, "1", RENAME).unwrap();
    assert_eq!(s.change(one, Question::Rename("first")), DONE);
    assert_eq!(s.names(), ["first", "2"]);
    // The line goes with it, and a line to the file doesn't care what it is called.
    assert_eq!(s.change(one, Question::Rename("1st")), DONE);
    assert_eq!(s.load(reader), Ok((9, b"one".to_vec())));
    assert_eq!(s.names(), ["1st", "2"]);
    let folder = s.name(s.top, "new", FOLDER).unwrap();
    assert_eq!(s.names(), ["1st", "2"]);
    assert_eq!(s.change(folder, Question::MakeFolder), DONE);
    assert_eq!((s.names(), s.tree.folders.clone()), (vec!["1st", "2", "new"], vec![3]));
    assert_eq!(s.change(folder, Question::MakeFolder), refused(Problem::Exists));
    for (name, left) in [("new", 2), ("2", 1)] {
        let line = s.name(s.top, name, REMOVE).unwrap();
        assert_eq!(s.change(line, Question::Remove), DONE);
        assert_eq!(s.names().len(), left);
        assert_eq!(s.change(line, Question::Remove), refused(Problem::NotFound));
    }
    assert_eq!(s.storing.held(), 0);
}

#[test]
fn a_line_to_a_name_is_good_for_one_thing() {
    let mut s = Service::new();
    let all = [(FOLDER, Question::MakeFolder), (RENAME, Question::Rename("x")), (REMOVE, Question::Remove)];
    let (folder, _) = s.hand(s.top, ALL).unwrap();
    let (maker, _) = s.hand(s.top, MAKE).unwrap();
    let (file, _) = s.app("1");
    // Nobody else can change a name, not even whoever can give others the right to.
    for line in [s.top, folder, maker, file] {
        for (_, question) in all { assert_eq!(s.change(line, question), refused(Problem::NotAllowed)) }
    }
    for line in [folder, maker, file] {
        for (right, _) in all { assert!(matches!(s.name(line, "2", right), Err(Problem::NotAllowed | Problem::NotAFolder))) }
    }
    for (right, _) in all {
        let line = s.name(s.top, if right == FOLDER { "new" } else { "1" }, right).unwrap();
        for (other, question) in all.into_iter().filter(|a| a.0 != right) {
            assert_eq!(s.change(line, question), refused(Problem::NotAllowed), "{other}");
        }
        for rights in 0..=255 { assert!(s.hand(line, rights).is_err()) }
        assert_eq!((s.load(line), s.save(line, NOTHING, b"x")), (Err(Problem::NotAllowed), refused(Problem::NotAllowed)));
        for question in [Question::Open("2"), Question::List { after: 0, sizes: false }, Question::New("x"), Question::Name { rights: right, name: "2" }] {
            assert!(matches!(s.ask(line, question), Err(Problem::NotAllowed | Problem::NotAFolder)));
        }
    }
    // Only these, and only one kind at a time.
    for rights in [READ, READ | REMOVE, MAKE, CHANGE | RENAME, ALL] { assert_eq!(s.name(s.top, "1", rights), Err(Problem::NotAllowed)) }
    assert_eq!(s.name(s.top, "x", FOLDER | REMOVE), Err(Problem::BadQuestion));
    assert_eq!((s.name(s.top, "x", REMOVE), s.name(s.top, "1", FOLDER)), (Err(Problem::NotFound), Err(Problem::Exists)));
    let line = s.name(s.top, "1", RENAME | REMOVE).unwrap();
    let long = "x".repeat(61);
    for name in ["", ".", "..", "a/b", "a\0", "caf\u{e9}", "what?", " a", "a\\b", &long] {
        assert_eq!(s.change(line, Question::Rename(name)), refused(Problem::BadName), "{name:?}");
        assert!(s.name(s.top, name, FOLDER) == Err(Problem::BadName) && s.name(s.top, name, REMOVE) == Err(Problem::NotFound));
    }
    assert_eq!(s.names(), ["1", "2"]);
    // It ends like any other.
    s.desk.dropped(line);
    assert_eq!(s.change(line, Question::Remove), refused(Problem::NotAllowed));
}

#[test]
fn nothing_else_is_replaced_or_removed() {
    let mut s = Service::new();
    let one = s.name(s.top, "1", RENAME | REMOVE).unwrap();
    assert_eq!(s.change(one, Question::Rename("2")), refused(Problem::Exists));
    assert_eq!(s.change(one, Question::Rename("1")), refused(Problem::Exists));
    // Another got the name since.
    (s.tree.names[1], s.tree.names[2]) = ("old".into(), "1".into());
    for question in [Question::Remove, Question::Rename("x")] { assert_eq!(s.change(one, question), refused(Problem::Changed)) }
    // Something happens between the two questions.
    s.tree.names[1] = "one".into();
    let begin = |s: &mut Service, line, question| Draft::decode(&s.ask(line, question).unwrap()).unwrap();
    let report = |s: &mut Service, line, draft| s.ask(line, Question::Finish { draft, edits: 0 }).unwrap()[65..].to_vec();
    let not = |why: u8| [&[why][..], &[0; 8]].concat();
    let (one, new) = (s.name(s.top, "one", RENAME | REMOVE).unwrap(), s.name(s.top, "x", FOLDER).unwrap());
    let (rename, folder) = (begin(&mut s, one, Question::Rename("x")), begin(&mut s, new, Question::MakeFolder));
    assert_eq!(s.names(), ["one", "1"], "nothing has changed yet");
    assert_eq!(report(&mut s, new, folder)[0], 1);
    assert_eq!(report(&mut s, one, rename), not(3));
    // A draft is of use only through its own line.
    let remove = begin(&mut s, one, Question::Remove);
    assert!(s.ask(new, Question::Finish { draft: remove, edits: 0 }).is_err());
    assert_eq!(s.names(), ["one", "1", "x"]);
    // A folder that isn't empty stays, also if that came about meanwhile.
    let line = s.name(s.top, "x", REMOVE).unwrap();
    let remove = begin(&mut s, line, Question::Remove);
    s.tree.full.push(3);
    assert_eq!(report(&mut s, line, remove), not(2));
    assert_eq!(s.change(line, Question::Remove), refused(Problem::NotEmpty));
    assert_eq!(s.names(), ["one", "1", "x"]);
    s.desk.tidy(&mut |q| s.storing.answer(&mut s.tree, q));
}

/// Whatever gets lost or fails, it is only said to be done if it is.
#[test]
fn names_when_things_go_wrong() {
    let all = [("new", FOLDER, Question::MakeFolder, &["1", "2", "new"][..]), ("1", RENAME, Question::Rename("x"), &["x", "2"]), ("1", REMOVE, Question::Remove, &["2"])];
    for (name, right, question, after) in all {
        for (lost, told) in [
            (vec![Lost::Question(FINISH)], Row::NotSaved(Reason::NeverBegan)),
            (vec![Lost::Answer(FINISH)], Row::Saved(1)),
            (vec![Lost::Garbage(FINISH)], Row::Saved(1)),
            (vec![Lost::Question(FINISH), Lost::Question(PROBE)], Row::Pending),
            (vec![Lost::Answer(FINISH), Lost::Answer(PROBE)], Row::Pending),
        ] {
            let mut s = Service::new();
            let line = s.name(s.top, name, right).unwrap();
            s.lost = lost.clone();
            assert_eq!(s.change(line, question), Outcome::Told(told), "{lost:?}");
            s.lost.clear();
            let is_done = s.names() == after;
            assert!(is_done || s.names() == ["1", "2"]);
            match told { Row::Saved(_) => assert!(is_done), Row::NotSaved(_) => assert!(!is_done), _ => {} }
            // The line knows the new name, even if that was only found out now.
            let again = s.change(line, if right == RENAME { Question::Rename("y") } else { question });
            assert_eq!(again == DONE, !is_done || right == RENAME, "{again:?}");
            assert_eq!(s.names(), if right == RENAME { &["y", "2"][..] } else { after });
        }
        for (fails, told) in [
            (Fails::Recover(Problem::Doubt), refused(Problem::Doubt)),
            (Fails::Room(Problem::Doubt), refused(Problem::Doubt)),
            (Fails::Publish, Outcome::Told(Row::Doubt)),
            (Fails::Prepare(Problem::NoRoom), Outcome::Told(Row::NotSaved(Reason::NoSpace))),
        ] {
            let mut s = Service::new();
            s.tree.lasts = Ok(true);
            s.again(2, Mark::Clean);
            let line = s.name(s.top, name, right).unwrap();
            assert!(s.tree.did.is_empty());
            s.tree.fails = fails;
            assert_eq!(s.change(line, question), told, "{fails:?}");
            assert_eq!(s.names(), ["1", "2"]);
            s.tree.fails = Fails::Never;
            if s.mark() == Some(Mark::Doubt) {
                assert_eq!((s.change(line, question), s.name(s.top, name, right)), (refused(Problem::Doubt), Err(Problem::Doubt)));
            }
        }
        // On a full disk, things can still be deleted and renamed.
        let mut s = Service::new();
        s.tree.room = false;
        let line = s.name(s.top, name, right).unwrap();
        assert_eq!(s.change(line, question), if right == FOLDER { refused(Problem::NoRoom) } else { DONE });
        s.tree.lasts = Err(Problem::Unsound);
        assert!(matches!(s.name(s.top, name, right), Err(Problem::Unsound)));
    }
}
