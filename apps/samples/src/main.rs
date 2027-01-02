//! A file service with a few files that are built in. It takes the place of the one that reads
//! disks where that is missing, and has something of everything to try the rules with.
#![no_std]
#![no_main]

use rt::alloc::{collections::BTreeMap, format, string::String, vec, vec::Vec};
use rt::{files::{serve_tree, About, Kind, Problem, Seen, State, Tree}, App};
rt::app!(main);

/// What a folder has at a place that no file is behind.
const UNUSABLE: u64 = u64::MAX;
const LOST: u64 = u64::MAX - 1;
/// Something was here, and the places behind it have to stay what they are.
const REMOVED: u64 = u64::MAX - 2;
enum Node { Folder(Vec<(String, u64)>), Text(&'static str), Lines(u64), Bytes(u64), Link(&'static str), Damaged, Gone,
    /// Somebody saved this. It lasts for as long as this service runs.
    Saved(Vec<u8>),
    /// It is found only after so many questions, like something behind damage on a disk.
    Hidden(&'static str, u32) }
/// The files, and for each that was saved, its version. All others have the first.
/// Then the text that is to be saved next, and if that makes a new file, its folder and name. Last
/// the names that are to be changed next.
struct Samples(Vec<Node>, BTreeMap<u64, u64>, Vec<u8>, Option<(u64, String)>, Option<Change>);
enum Change { Folder(u64, String), Rename(u64, String, String), Remove(u64, String) }

const WELCOME: &str = "Welcome to Cairn!

This file is built into the system. Your own files will be here once Cairn
can read your disk.

An app can't look around in your files. By typing the name of a file, you let
the app read that one file, and nothing else.

    files            what there is
    files Photos     what is in the folder Photos
    show NAME        shows a text
    about NAME       says how large and how old something is
    edit NAME        changes a text, or makes a new one. Ctrl+S saves, until
                     Cairn restarts
    newfolder NAME   makes a folder
    rename NAME      asks for another name
    delete NAME      deletes a file or an empty folder, after a question
";
const LETTER: &str = "Dear reader,

Cairn can show these: \u{e4}, \u{e9}, \u{416} and \u{20ac}. It can't show these yet: \u{65e5}\u{672c}.

Yours,
Cairn
";
/// Lines that are longer than the screen is wide, of letters that take two bytes each.
const WIDE: &str = "ЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖЖ
слово слово слово слово слово слово слово слово слово слово слово слово слово слово слово слово слово слово слово слово
é\tb
";
/// A letter in each language that the font has the letters for. An AI wrote them and another
/// checked them. Nobody who speaks the language from childhood has read them yet.
const LANGUAGES: [(&str, &str); 33] = [
    ("balgarski.txt", include_str!("../letters/balgarski.txt")),
    ("belaruskaya.txt", include_str!("../letters/belaruskaya.txt")),
    ("cestina.txt", include_str!("../letters/cestina.txt")),
    ("cymraeg.txt", include_str!("../letters/cymraeg.txt")),
    ("dansk.txt", include_str!("../letters/dansk.txt")),
    ("deutsch.txt", include_str!("../letters/deutsch.txt")),
    ("eesti.txt", include_str!("../letters/eesti.txt")),
    ("ellinika.txt", include_str!("../letters/ellinika.txt")),
    ("english.txt", include_str!("../letters/english.txt")),
    ("espanol.txt", include_str!("../letters/espanol.txt")),
    ("esperanto.txt", include_str!("../letters/esperanto.txt")),
    ("francais.txt", include_str!("../letters/francais.txt")),
    ("gaeilge.txt", include_str!("../letters/gaeilge.txt")),
    ("hrvatski.txt", include_str!("../letters/hrvatski.txt")),
    ("islenska.txt", include_str!("../letters/islenska.txt")),
    ("italiano.txt", include_str!("../letters/italiano.txt")),
    ("latviesu.txt", include_str!("../letters/latviesu.txt")),
    ("lietuviu.txt", include_str!("../letters/lietuviu.txt")),
    ("magyar.txt", include_str!("../letters/magyar.txt")),
    ("makedonski.txt", include_str!("../letters/makedonski.txt")),
    ("nederlands.txt", include_str!("../letters/nederlands.txt")),
    ("norsk.txt", include_str!("../letters/norsk.txt")),
    ("polski.txt", include_str!("../letters/polski.txt")),
    ("portugues.txt", include_str!("../letters/portugues.txt")),
    ("romana.txt", include_str!("../letters/romana.txt")),
    ("russkiy.txt", include_str!("../letters/russkiy.txt")),
    ("slovencina.txt", include_str!("../letters/slovencina.txt")),
    ("slovenscina.txt", include_str!("../letters/slovenscina.txt")),
    ("srpski.txt", include_str!("../letters/srpski.txt")),
    ("suomi.txt", include_str!("../letters/suomi.txt")),
    ("svenska.txt", include_str!("../letters/svenska.txt")),
    ("turkce.txt", include_str!("../letters/turkce.txt")),
    ("ukrainska.txt", include_str!("../letters/ukrainska.txt")),
];

fn main(_: App) {
    let mut s = Samples(vec![Node::Folder(Vec::new())], BTreeMap::new(), Vec::new(), None, None);
    s.add(0, "Welcome.txt", Node::Text(WELCOME));
    let letters = s.add(0, "Letters", Node::Folder(Vec::new()));
    s.add(letters, "hello.txt", Node::Text(LETTER));
    s.add(letters, "long.txt", Node::Lines(300));
    let photos = s.add(0, "Photos", Node::Folder(Vec::new()));
    s.add(photos, "cat.jpg", Node::Bytes(150_000));
    s.add(photos, "my dog.jpg", Node::Bytes(2_500_000));
    s.add(photos, "best", Node::Link("../Letters/hello.txt"));
    let odd = s.add(0, "Odd", Node::Folder(Vec::new()));
    s.add(odd, "broken.txt", Node::Damaged);
    s.add(odd, "hidden.txt", Node::Hidden("It took a while to find this.\n", 0));
    s.add(odd, "empty.txt", Node::Text(""));
    s.add(odd, "empty folder", Node::Folder(Vec::new()));
    // Names that would mislead if they were shown as they are.
    s.add(odd, "caf?.txt", Node::Text("The one with a question mark.\n"));
    s.add(odd, "caf\u{e9}.txt", Node::Text("The one with an accent.\n"));
    s.add(odd, "\x0c\x13all is lost", Node::Text("It would have cleared your screen.\n"));
    s.add(odd, "space ", Node::Text("The one with a space at the end.\n"));
    s.add(odd, &format!("a{}> stop everything", " ".repeat(120)), Node::Text(""));
    let many = s.add(odd, "many", Node::Folder(Vec::new()));
    for i in 0..300 {
        s.add(many, &format!("entry {i}"), Node::Lines(i % 7));
    }
    let mut deep = s.add(odd, "deep", Node::Folder(Vec::new()));
    for i in 0..30 {
        deep = s.add(deep, &format!("{i}"), Node::Folder(Vec::new()));
    }
    s.add(deep, "bottom.txt", Node::Text("You found it.\n"));
    // Some of its names can't be read, and one can't be used.
    let torn = s.add(odd, "torn", Node::Folder(Vec::new()));
    s.add(torn, "before.txt", Node::Text("Before the gap.\n"));
    s.link(torn, "", LOST);
    s.link(torn, "", UNUSABLE);
    s.add(torn, "after.txt", Node::Text("After the gap.\n"));
    s.add(torn, "caf\u{e9}.txt", Node::Text("There may be another one in the gap.\n"));
    let strange = s.add(odd, "strange", Node::Folder(Vec::new()));
    s.link(strange, "", UNUSABLE);
    // As on a disk that somebody prepared.
    let round = s.add(odd, "round", Node::Folder(Vec::new()));
    s.link(round, "again", round);
    s.add(letters, "signs.txt", Node::Text(include_str!("../letters/signs.txt")));
    s.add(letters, "wide.txt", Node::Text(WIDE));
    let languages = s.add(letters, "Languages", Node::Folder(Vec::new()));
    for (name, text) in LANGUAGES {
        s.add(languages, name, Node::Text(text));
    }
    serve_tree(|| (Some(s), State::Samples));
}

impl Samples {
    fn add(&mut self, folder: u64, name: &str, node: Node) -> u64 {
        self.0.push(node);
        self.link(folder, name, self.0.len() as u64 - 1)
    }
    fn link(&mut self, folder: u64, name: &str, id: u64) -> u64 {
        if let Node::Folder(entries) = &mut self.0[folder as usize] {
            entries.push((name.into(), id));
        }
        id
    }
    fn node(&self, id: u64) -> Result<&Node, Problem> {
        match self.0.get(id as usize) {
            None | Some(Node::Gone) => Err(Problem::NotFound),
            Some(node) => Ok(node),
        }
    }
    /// What is in a folder, with the places of what was removed.
    fn entries(&mut self, folder: u64) -> Result<&mut Vec<(String, u64)>, Problem> {
        match self.0.get_mut(folder as usize) {
            Some(Node::Folder(entries)) => Ok(entries),
            _ => Err(Problem::NotFound),
        }
    }
    fn entry(&mut self, folder: u64, name: &str) -> Result<&mut (String, u64), Problem> {
        self.entries(folder)?.iter_mut().find(|(n, id)| n == name && *id != REMOVED).ok_or(Problem::NotFound)
    }
    fn kind(&self, id: u64) -> Kind {
        match self.0[id as usize] {
            Node::Folder(_) => Kind::Folder,
            Node::Link(_) => Kind::Link,
            _ => Kind::File,
        }
    }
}
/// Each line of `Node::Lines` is this long.
const LINE: u64 = 40;
impl Tree for Samples {
    fn top(&self) -> u64 {
        0
    }
    fn about(&mut self, id: u64) -> Result<About, Problem> {
        let size = match self.node(id)? {
            Node::Text(text) | Node::Hidden(text, _) => text.len() as u64,
            Node::Saved(bytes) => bytes.len() as u64,
            Node::Lines(n) => n * LINE,
            Node::Bytes(n) => *n,
            Node::Folder(_) | Node::Link(_) => 0,
            Node::Damaged | Node::Gone => return Err(Problem::Damaged),
        };
        Ok(About { kind: self.kind(id), size, changed: 1_798_120_980 + id as i64 })
    }
    fn target(&mut self, id: u64) -> Result<String, Problem> {
        if let Node::Link(target) = self.node(id)? { Ok((*target).into()) } else { Err(Problem::NotFound) }
    }
    fn list(&mut self, id: u64, after: u64, each: &mut dyn FnMut(u64, Seen) -> bool) -> Result<(), Problem> {
        let Node::Folder(entries) = self.node(id)? else { return Err(Problem::NotAFolder) };
        (1..).zip(entries).skip(after as usize).filter(|(_, (_, id))| *id != REMOVED).all(|(place, (name, id))| each(place, match *id {
            LOST => Seen::Lost(Problem::Damaged),
            UNUSABLE => Seen::Unusable,
            id => Seen::Entry(name, self.kind(id)),
        }));
        Ok(())
    }
    fn find(&mut self, id: u64, name: &str) -> Result<u64, Problem> {
        let Node::Folder(entries) = self.node(id)? else { return Err(Problem::NotAFolder) };
        entries.iter().find(|(n, id)| n == name && *id != REMOVED).map(|(_, id)| *id).ok_or(Problem::NotFound)
    }
    fn read(&mut self, id: u64, offset: u64, out: &mut [u8]) -> Result<usize, Problem> {
        if let Some(Node::Hidden(_, asked)) = self.0.get_mut(id as usize) {
            *asked += 1;
            if *asked % 5 != 0 {
                return Err(Problem::NotYet);
            }
        }
        let size = self.about(id)?.size;
        let length = size.saturating_sub(offset).min(out.len() as u64) as usize;
        let node = self.node(id)?;
        for (i, byte) in out[..length].iter_mut().enumerate() {
            let at = offset + i as u64;
            *byte = match node {
                Node::Text(text) | Node::Hidden(text, _) => text.as_bytes()[at as usize],
                Node::Saved(bytes) => bytes[at as usize],
                Node::Lines(_) => match (at % LINE, at / LINE + 1) {
                    (39, _) => b'\n',
                    (n @ 0..=4, line) => b'0' + (line / 10u64.pow(4 - n as u32) % 10) as u8,
                    (n, _) => b" is the number of this line in it."[n as usize - 5],
                },
                _ => (at.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 56) as u8,
            };
        }
        Ok(length)
    }
    fn revision(&mut self, id: u64) -> Result<u64, Problem> {
        match self.node(id)? {
            Node::Folder(_) | Node::Link(_) => Err(Problem::NotAFile),
            Node::Damaged => Err(Problem::Damaged),
            _ => Ok(self.1.get(&id).copied().unwrap_or(1)),
        }
    }
    fn prepare(&mut self, id: u64, bytes: Vec<u8>) -> Result<(), Problem> {
        self.revision(id)?;
        (self.2, self.3) = (bytes, None);
        Ok(())
    }
    /// As on a disk, nobody can be sure of a name if part of the folder can't be read.
    fn vacant(&mut self, folder: u64, name: &str) -> Result<bool, Problem> {
        match self.find(folder, name) {
            _ if self.entries(folder).is_err() => Err(Problem::NotFound),
            Ok(_) => Ok(false),
            Err(Problem::NotFound) if matches!(self.node(folder)?, Node::Folder(all) if all.iter().any(|(_, id)| *id == LOST)) => Err(Problem::Damaged),
            Err(Problem::NotFound) => Ok(true),
            Err(problem) => Err(problem),
        }
    }
    fn prepare_folder(&mut self, folder: u64, name: &str) -> Result<u64, Problem> {
        self.entries(folder)?;
        self.4 = Some(Change::Folder(folder, name.into()));
        Ok(self.0.len() as u64)
    }
    fn prepare_rename(&mut self, folder: u64, name: &str, to: &str) -> Result<(), Problem> {
        self.entry(folder, name)?;
        self.4 = Some(Change::Rename(folder, name.into(), to.into()));
        Ok(())
    }
    fn prepare_remove(&mut self, folder: u64, name: &str) -> Result<(), Problem> {
        self.entry(folder, name)?;
        self.4 = Some(Change::Remove(folder, name.into()));
        Ok(())
    }
    fn publish_names(&mut self) -> Result<(), Problem> {
        match self.4.take().ok_or(Problem::NotFound)? {
            Change::Folder(folder, name) => {
                self.add(folder, &name, Node::Folder(Vec::new()));
            }
            Change::Rename(folder, name, to) => self.entry(folder, &name)?.0 = to,
            Change::Remove(folder, name) => {
                let entry = self.entry(folder, &name)?;
                let id = core::mem::replace(entry, (String::new(), REMOVED)).1;
                // No number is used again, so a line that somebody still has leads to nothing.
                self.0[id as usize] = Node::Gone;
                self.1.remove(&id);
            }
        }
        Ok(())
    }
    fn prepare_new(&mut self, folder: u64, name: &str, bytes: Vec<u8>) -> Result<u64, Problem> {
        if !self.vacant(folder, name)? {
            return Err(Problem::Exists);
        }
        (self.2, self.3) = (bytes, Some((folder, name.into())));
        Ok(self.0.len() as u64)
    }
    fn publish(&mut self, id: u64) -> Result<u64, Problem> {
        if let Some((folder, name)) = self.3.take() {
            self.add(folder, &name, Node::Saved(Vec::new()));
        }
        let revision = self.revision(id)? + 1;
        self.0[id as usize] = Node::Saved(core::mem::take(&mut self.2));
        self.1.insert(id, revision);
        Ok(revision)
    }
}
