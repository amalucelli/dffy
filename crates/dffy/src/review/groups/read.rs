//! What the user read of a change. A mark is on the code, whatever it's read
//! by: one of a file's changes by its path and its id, kept with what it was
//! then, or some lines of one by what they say. So what's read on one page
//! is read on every other it's on, in the file tree and on the overview, and
//! a mark no longer holds once its code is other code.
//!
//! The marks of a change are kept as its walkthrough is ([`Of`]), so they
//! last over a commit and over another walkthrough of it.

use std::collections::BTreeMap;
use std::sync::Arc;

use dffy_core::bstr::ByteSlice as _;

use super::Entry;
use super::kept::{self, Kept};
use super::walkthrough::{Of, Walkthrough, Which};
use crate::plugin::json::Value;
use crate::review::number;

/// One of a file's changes, by its place among them, as a page holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Cover {
    pub at: usize,
    /// `None` for all of it.
    pub few: Option<Arc<Few>>,
}

impl Cover {
    pub(crate) fn whole(at: usize) -> Self {
        Self { at, few: None }
    }
}

/// Some of a change's lines and all of them, a hash each, ascending.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Few {
    these: Vec<u64>,
    all: Vec<u64>,
}

impl Few {
    pub(crate) fn new(mut these: Vec<u64>, mut all: Vec<u64>) -> Self {
        these.sort_unstable();
        all.sort_unstable();
        Self { these, all }
    }
}

/// Which of `some` are in `all`, both ascending, each as often as it's there.
fn among<'a>(some: &'a [u64], all: &'a [u64]) -> impl Iterator<Item = bool> + 'a {
    let mut all = all.iter().peekable();
    some.iter().map(move |line| {
        while all.next_if(|other| *other < line).is_some() {}
        all.next_if_eq(&line).is_some()
    })
}

/// Whether something was read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum State {
    Read,
    /// It was, and is other code now.
    Changed,
    /// Some of it was: the rest came since, or wasn't read with that.
    Partly,
    Unread,
}

impl State {
    /// Read once each of `states` is.
    pub(crate) fn all(states: impl IntoIterator<Item = Self>) -> Self {
        let (mut all, mut changed) = (true, false);
        for state in states {
            all &= state == Self::Read;
            changed |= state == Self::Changed;
        }
        match (all, changed) {
            (true, _) => Self::Read,
            (_, true) => Self::Changed,
            _ => Self::Unread,
        }
    }
}

/// What's read of a change, by path and then by the change's id in its file.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct ReadMarks(BTreeMap<String, BTreeMap<String, Mark>>);

#[derive(Debug, Clone, PartialEq, Eq)]
enum Mark {
    All(Code),
    /// These of its lines, as [`Few`] has them.
    Few(Vec<u64>),
}

/// A change as it was read, as [`Entry`] has it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Code {
    hash: u64,
    text: u64,
    size: usize,
    gone: Arc<[u64]>,
}

impl Code {
    fn of(entry: &Entry) -> Self {
        Self {
            hash: entry.hash,
            text: entry.text,
            size: entry.size,
            gone: Arc::clone(&entry.gone),
        }
    }

    /// Whether who read this read all of `entry`: the same change, or with
    /// the same code after it, less of one, as once some was committed.
    fn holds(&self, entry: &Entry) -> bool {
        let same = entry.text != 0 && self.text == entry.text;
        self.hash == entry.hash
            || (same && entry.size <= self.size && among(&entry.gone, &self.gone).all(|was| was))
    }
}

/// What to mark: changes, or lines of them, as read or not.
pub(crate) type What = Vec<(Entry, Option<Arc<Few>>)>;

/// Whether `now` is the same code as `was`: what else its files have doesn't
/// count.
pub(crate) fn is_same(was: &What, now: &What) -> bool {
    let same = |((a, some), (b, other)): (&(Entry, _), &(Entry, _))| {
        a.is(b) && a.hash == b.hash && some == other
    };
    was.len() == now.len() && was.iter().zip(now).all(same)
}

/// All of `entries`, one file's.
pub(crate) fn all_of(entries: &[Entry]) -> What {
    entries.iter().map(|entry| (entry.clone(), None)).collect()
}

impl ReadMarks {
    /// Whether anything in the file at `path` was read.
    pub(crate) fn has(&self, path: &str) -> bool {
        self.0.contains_key(path)
    }

    /// Whether the user marked all that `walk` names, whatever code that is by
    /// now: of a file or a folder, something in it.
    pub(crate) fn had_all(&self, walk: &Walkthrough) -> bool {
        let mut names = walk.pages.iter().flat_map(|page| &page.changes);
        names.all(|name| match &name.which {
            Which::Unchanged { .. } => true,
            Which::Id(id) => (self.0.get(&name.path)).is_some_and(|marks| marks.contains_key(id)),
            Which::File | Which::Lines { .. } => self.has(&name.path),
            Which::Folder => self.0.keys().any(|path| path.starts_with(&name.path)),
        })
    }

    /// Whether `entry` was read, or these lines of it.
    pub(crate) fn state(&self, entry: &Entry, few: Option<&Few>) -> State {
        let marks = self.0.get(&*entry.path.to_str_lossy());
        match (marks.and_then(|marks| marks.get(&entry.id)), few) {
            (None, _) | (Some(Mark::Few(_)), None) => State::Unread,
            (Some(Mark::All(code)), _) if code.holds(entry) => State::Read,
            (Some(Mark::All(_)), _) => State::Changed,
            (Some(Mark::Few(read)), Some(few)) => {
                match among(&few.these, read).filter(|was| *was).count() {
                    0 => State::Unread,
                    n if n == few.these.len() => State::Read,
                    // Other code is in the place of some that was read.
                    _ if among(read, &few.all).any(|there| !there) => State::Changed,
                    _ => State::Partly,
                }
            }
        }
    }

    /// Whether all of a file's `entries` were read.
    pub(crate) fn all(&self, entries: &[Entry]) -> bool {
        !entries.is_empty() && (entries.iter()).all(|entry| self.state(entry, None) == State::Read)
    }

    /// What's marked of `entries` by `covers`: read once all of them are.
    pub(crate) fn of(&self, entries: &[Entry], covers: &[Cover]) -> State {
        let state = |cover: &Cover| self.state(&entries[cover.at], cover.few.as_deref());
        let some = |of: &Cover| matches!(state(of), State::Read | State::Partly);
        match State::all(covers.iter().map(state)) {
            State::Unread if covers.iter().any(some) => State::Partly,
            all => all,
        }
    }

    pub(crate) fn mark(&mut self, what: &What, read: bool) {
        for (entry, few) in what {
            let marks = self.0.entry(entry.path.to_string()).or_default();
            let now = match few {
                None => read.then(|| Mark::All(Code::of(entry))),
                Some(few) => {
                    let was = match marks.remove(&entry.id) {
                        Some(Mark::All(code)) if code.holds(entry) => few.all.clone(),
                        Some(Mark::Few(lines)) => lines,
                        _ => Vec::new(),
                    };
                    let others = was.iter().zip(among(&was, &few.these));
                    let others = others.filter(|(_, these)| !these).map(|(line, _)| *line);
                    let mut lines: Vec<u64> = others.collect();
                    if read {
                        lines.extend(&few.these);
                        lines.sort_unstable();
                    }
                    if among(&few.all, &lines).all(|was| was) {
                        Some(Mark::All(Code::of(entry)))
                    } else {
                        (!lines.is_empty()).then_some(Mark::Few(lines))
                    }
                }
            };
            match now {
                Some(now) => drop(marks.insert(entry.id.clone(), now)),
                None => drop(marks.remove(&entry.id)),
            }
        }
        self.0.retain(|_, marks| !marks.is_empty());
    }
}

impl Of {
    /// What's read of it. It reads a file that holds others' too.
    pub(crate) fn read_marks(&self) -> Result<ReadMarks, String> {
        Ok(self.read_as()?.unwrap_or_default())
    }

    /// Marks `what` as `read` or not among what's kept, which another viewer
    /// may have changed since, and gives all of it; `None` outside git, where
    /// nothing is kept.
    pub(crate) fn mark(&self, what: &What, read: bool) -> Result<Option<ReadMarks>, String> {
        self.update(|was: Option<ReadMarks>| {
            let mut now = was.unwrap_or_default();
            now.mark(what, read);
            now
        })
    }
}

impl Kept for ReadMarks {
    const FILE: &str = "dffy/read.json";

    fn fields(&self) -> Vec<(&'static str, Value)> {
        let hashes = |of: &[u64]| Value::Array(of.iter().map(|of| kept::hash(*of)).collect());
        let mark = |(id, mark): (&String, &Mark)| {
            let mut fields = vec![("id", kept::string(id))];
            match mark {
                Mark::All(code) => {
                    fields.extend([
                        ("hash", kept::hash(code.hash)),
                        ("text", kept::hash(code.text)),
                        ("size", number(code.size)),
                    ]);
                    fields.extend((!code.gone.is_empty()).then(|| ("gone", hashes(&code.gone))));
                }
                Mark::Few(lines) => fields.push(("lines", hashes(lines))),
            }
            kept::object(fields)
        };
        let files = self.0.iter().map(|(path, marks)| {
            kept::object(vec![
                ("path", kept::string(path)),
                ("changes", Value::Array(marks.iter().map(mark).collect())),
            ])
        });
        vec![("read", Value::Array(files.collect()))]
    }

    fn decode(value: &Value) -> Option<Self> {
        let hash = |value: &Value| u64::from_str_radix(value.as_str()?, 16).ok();
        let hashes = |value: &Value, key: &str| {
            let mut hashes = kept::list(value, key, hash)?;
            hashes.sort_unstable();
            Some(hashes)
        };
        let mark = |value: &Value| {
            let mark = if value.get("lines").is_some() {
                Mark::Few(hashes(value, "lines")?)
            } else {
                Mark::All(Code {
                    hash: hash(value.get("hash")?)?,
                    text: hash(value.get("text")?)?,
                    size: value.get("size")?.as_usize()?,
                    gone: match value.get("gone") {
                        Some(_) => hashes(value, "gone")?.into(),
                        None => Arc::default(),
                    },
                })
            };
            Some((kept::text(value, "id")?, mark))
        };
        let files = kept::list(value, "read", |file| {
            let marks = kept::list(file, "changes", mark)?;
            Some((kept::text(file, "path")?, marks.into_iter().collect()))
        })?;
        Some(Self(files.into_iter().collect()))
    }
}
