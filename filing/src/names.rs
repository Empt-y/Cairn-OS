//! Names as people see and type them.
//!
//! A name on a disk can hold anything: colours for the screen, letters that no keyboard here
//! has, or spaces that make it look like another. So everybody shows names by `shown`, and
//! what is typed is compared with that.
use alloc::{collections::BTreeMap, format, string::String, vec::Vec};

/// Longer ones end in "...".
pub const LONGEST_SHOWN: usize = 60;

/// How a name is shown. What can't be shown, or would mislead, is a "?".
pub fn shown(name: &str) -> String {
    cut(harmless(name).replace('/', "?"), LONGEST_SHOWN)
}
/// Text from elsewhere, such as where a link leads, with only what can be shown.
pub fn clean(text: &str) -> String {
    cut(harmless(text), 200)
}
/// Rows of spaces could move what follows to any place on the screen.
fn harmless(text: &str) -> String {
    let count = text.chars().count();
    let mut before = ' '; // so a space at the start counts as a second one
    text.chars().enumerate().map(|(i, c)| {
        let misleads = c == ' ' && (before == ' ' || i + 1 == count);
        before = c;
        if misleads || !(' '..='~').contains(&c) { '?' } else { c }
    }).collect()
}
fn cut(mut text: String, most: usize) -> String {
    if text.len() > most {
        text.truncate(most - 3);
        text.push_str("...");
    }
    text
}

/// What to call each thing in a folder. Those that look the same get a number, in the order
/// of the folder. It comes after two spaces, which no name is shown with, so that nothing
/// else can look like that.
pub fn labels<'a>(names: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut labels: Vec<String> = names.map(shown).collect();
    let mut counts: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    labels.iter().for_each(|l| counts.entry(l.clone()).or_default().0 += 1);
    for label in &mut labels {
        if let Some((all @ 2.., so_far)) = counts.get_mut(label) {
            *so_far += 1;
            debug_assert!(so_far <= all);
            *label = format!("{label}  #{so_far}");
        }
    }
    labels
}

/// Whether nothing else can look like what was typed for this name. If part of a folder can't
/// be read, there may be others there that look the same, and then the numbers don't fit.
pub fn is_certain(name: &str, typed: &str) -> bool {
    let is_cut = name.len() == LONGEST_SHOWN && name.ends_with("...");
    name == typed && !name.contains(['?', '/']) && harmless(name) == name && !is_cut
}

/// Whether a new file may be called that. It has to be shown just as it is, and nothing else may
/// look like it. Quotes and `\` mean something else where people type names.
pub fn may_make(name: &str) -> bool {
    crate::messages::is_name(name) && name.len() <= LONGEST_SHOWN && is_certain(name, name) && !name.contains(['"', '\\'])
}

#[derive(PartialEq, Eq, Debug)]
pub enum Found {
    /// The name on the disk.
    One(String),
    /// So many look like this, and can be told apart by "#1", "#2" and so on.
    Several(usize),
    /// Nothing is called that. Perhaps this was meant.
    None(Option<String>),
}
/// Finds what somebody typed, while going through the names of a folder.
pub struct Finder<'a> {
    typed: &'a str,
    /// The whole name, though it is shown cut.
    whole: Option<String>,
    /// What was typed without a number at the end, and the number.
    numbered: Option<(&'a str, usize)>,
    alike: usize,
    first: Option<String>,
    numbered_alike: usize,
    nth: Option<String>,
    case: Vec<String>,
    near: Option<String>,
}
impl<'a> Finder<'a> {
    pub fn new(typed: &'a str) -> Self {
        let numbered = typed.rsplit_once(" #").and_then(|(name, n)| Some((name.strip_suffix(' ').unwrap_or(name), n.parse().ok()?)));
        Finder { typed, whole: None, numbered, alike: 0, first: None, numbered_alike: 0, nth: None, case: Vec::new(), near: None }
    }
    pub fn look(&mut self, name: &str) {
        let shown = shown(name);
        // All of it can be typed, so no other is the same.
        if name == self.typed && name.len() > LONGEST_SHOWN && !name.contains(['?', '/']) && harmless(name) == name {
            self.whole = Some(name.into());
        }
        if shown == self.typed {
            self.alike += 1;
            self.first.get_or_insert_with(|| name.into());
        }
        if let Some((typed, n)) = self.numbered {
            if shown == typed {
                self.numbered_alike += 1;
                if self.numbered_alike == n {
                    self.nth = Some(name.into());
                }
            }
        }
        if self.case.len() < 2 && shown.eq_ignore_ascii_case(self.typed) {
            self.case.push(shown);
        } else if self.near.is_none() && near(shown.to_ascii_lowercase().as_bytes(), self.typed.to_ascii_lowercase().as_bytes()) {
            self.near = Some(shown);
        }
    }
    pub fn done(self) -> Found {
        // A number only means something if there is more than one.
        let nth = self.nth.filter(|_| self.numbered_alike > 1);
        match (self.whole.or(self.first), nth) {
            // It is shown as exactly that, even if it has a number in it.
            (Some(name), _) if self.alike < 2 => Found::One(name),
            (Some(_), _) => Found::Several(self.alike),
            (None, Some(name)) => Found::One(name),
            (None, None) => Found::None(self.case.into_iter().next().or(self.near)),
        }
    }
}

/// Same but for one letter added, missing or changed, or two swapped.
pub fn near(a: &[u8], b: &[u8]) -> bool {
    let start = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let (a, b) = (&a[start..], &b[start..]);
    if start == 0 && a.len().min(b.len()) < 3 {
        return false;
    }
    match (a, b) {
        ([_, a @ ..], [_, b @ ..]) if a == b => true,
        ([_, a @ ..], _) if a == b => true,
        (_, [_, b @ ..]) if a == b => true,
        ([a0, a1, a @ ..], [b0, b1, b @ ..]) => a0 == b1 && a1 == b0 && a == b,
        _ => false,
    }
}
