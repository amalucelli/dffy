//! What the change outline says of its rows' uses: the changed code using a
//! definition, and where one moved from or to. The core tells them from
//! every file of the diff put together, which on a large diff takes longer
//! than a frame has. So the viewer only hands over what's read and asks for
//! the files it shows, and a worker puts it together and answers.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use dffy_core::bstr::{BStr, BString, ByteSlice};
use dffy_core::outline::{Item, MOST_ALIKE, Mark, Mentions, Outline, User, Uses};

use crate::render::escape;

/// The most names of users kept for an item, more than any row shows.
const MAX_NAMES: usize = 30;

/// The files of the outline put together, and those not yet.
#[derive(Default)]
pub(crate) struct Links {
    /// What came since a worker last put it together. Held for no longer
    /// than it takes to add to: the viewer waits on it.
    waiting: Mutex<Vec<Change>>,
    joined: Mutex<Joined>,
}

enum Change {
    Read(BString, Arc<Outline>, Mentions),
    Gone(BString),
}

#[derive(Default)]
struct Joined {
    uses: Uses,
    /// Those in `uses`, for their items' names.
    outlines: HashMap<BString, Arc<Outline>>,
}

/// A file to say the uses of: the position of its entry, and its outline.
pub(crate) struct Ask {
    pub file: usize,
    pub path: BString,
    pub outline: Arc<Outline>,
}

/// What's said of each item of a file's `outline`.
pub(crate) struct Answer {
    pub file: usize,
    pub outline: Arc<Outline>,
    pub items: Vec<Said>,
    /// The diff adds the file: what isn't first is what only it uses.
    pub added: bool,
}

/// What's said of an item.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Said {
    /// It's among those shown before the file's "more".
    pub first: bool,
    /// It's a test in a file of code, or what only tests use there: it
    /// shows under the file's tests.
    pub test: bool,
    pub moved: Option<Moved>,
    pub used: Option<Used>,
}

/// Where the other end of a move is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Moved {
    /// The file it's in; `None` for the item's own.
    pub path: Option<String>,
    /// The line it starts at, from 1.
    pub line: usize,
}

/// `name shared with 2 others in this change`, of a name `others` other
/// changes have.
pub(crate) fn shared(others: usize) -> String {
    let others = match others {
        1 => "1 other".to_owned(),
        n if n > MOST_ALIKE => format!("over {MOST_ALIKE} others"),
        n => format!("{n} others"),
    };
    format!("name shared with {others} in this change")
}

/// The changed code using an item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Used {
    /// By these.
    By(Names),
    /// Something uses the name, which this many other changes have too, or
    /// more than [`MOST_ALIKE`].
    Shared(usize),
    /// Its name is in too much of the changed code to tell who uses it.
    Common,
    /// It's removed, and the changed code of these names it.
    Still(String),
}

/// The changed code using an item, by name, each once: those its language's
/// rules say use it, and those matched by name, which may not.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Names {
    /// How many there are, and how many of them are matched by name.
    pub count: usize,
    pub maybe: usize,
    /// All of them as a row lists them: the sure ones first, then the
    /// others, each after a `?`.
    pub row: String,
    /// The sure ones, and the others.
    pub sure: String,
    pub guessed: String,
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Links {
    /// The file at `path` was read: `outline`, with its `mentions`.
    pub(crate) fn read(&self, path: BString, outline: Arc<Outline>, mentions: Mentions) {
        lock(&self.waiting).push(Change::Read(path, outline, mentions));
    }

    /// The file at `path` has no outline now.
    pub(crate) fn gone(&self, path: BString) {
        lock(&self.waiting).push(Change::Gone(path));
    }

    /// Puts together what came since, then says what's known for `asks`.
    /// A worker's to run.
    pub(crate) fn answer(&self, asks: &[Ask]) -> Vec<Answer> {
        let joined = self.join();
        asks.iter()
            .map(|ask| Answer {
                file: ask.file,
                outline: Arc::clone(&ask.outline),
                items: joined.items(ask.path.as_ref(), &ask.outline),
                added: joined.uses.is_added(ask.path.as_ref()),
            })
            .collect()
    }

    /// What `tell` says of all the uses there are. A worker's to run.
    pub(crate) fn told<R>(&self, tell: impl FnOnce(&Uses) -> R) -> R {
        tell(&self.join().uses)
    }

    /// Puts together what came since it last was.
    fn join(&self) -> MutexGuard<'_, Joined> {
        let mut joined = lock(&self.joined);
        // On a line of its own, which lets the lock go.
        let waiting = std::mem::take(&mut *lock(&self.waiting));
        for change in waiting {
            joined.take(change);
        }
        joined
    }
}

impl Joined {
    fn take(&mut self, change: Change) {
        match change {
            Change::Read(path, outline, mentions) => {
                self.uses.put(path.clone(), &outline, mentions);
                self.outlines.insert(path, outline);
            }
            Change::Gone(path) => {
                self.uses.remove(path.as_ref());
                self.outlines.remove(&path);
            }
        }
    }

    fn items(&self, path: &BStr, outline: &Outline) -> Vec<Said> {
        (outline.items.iter().enumerate())
            .zip(self.uses.shown_first(path, outline))
            .map(|((i, item), first)| Said {
                first,
                test: self.uses.is_for_tests(path, i),
                moved: self.uses.moved(path, i).map(|to| Moved {
                    path: (to.path != path).then(|| escape(to.path)),
                    line: to.place.lines.start + 1,
                }),
                used: self.used(path, i, item),
            })
            .collect()
    }

    fn used(&self, path: &BStr, i: usize, item: &Item) -> Option<Used> {
        let mark = item.mark?;
        let users = self.uses.used_by(path, i);
        if users.is_empty() {
            return self.uses.is_common(path, i).then_some(Used::Common);
        }
        if mark == Mark::Removed {
            // Its name may be another's now.
            return (self.uses.still_used(path, i)).then(|| Used::Still(self.names(&users).row));
        }
        match self.uses.sharing(path, i) {
            0 => Some(Used::By(self.names(&users))),
            // Code doesn't name a test, and tests' names are often alike.
            _ if item.marked_test => None,
            others => Some(Used::Shared(others)),
        }
    }

    /// The names of `users`, each once, up to [`MAX_NAMES`] of each list:
    /// one is sure where any of its uses is.
    fn names(&self, users: &[User]) -> Names {
        let (mut order, mut sure) = (Vec::new(), HashMap::new());
        for user in users {
            let name = self.name(user);
            if let Some(exact) = sure.get_mut(&name) {
                *exact |= user.exact;
            } else {
                sure.insert(name.clone(), user.exact);
                order.push(name);
            }
        }
        let (exact, guessed): (Vec<&String>, Vec<&String>) =
            order.iter().partition(|name| sure[*name]);
        let list = |names: &[&String], mark: &str| {
            let mut out = String::new();
            for (n, name) in names.iter().enumerate() {
                let comma = if n == 0 { "" } else { ", " };
                if n == MAX_NAMES {
                    out.push_str(", …");
                    break;
                }
                let _ = write!(out, "{comma}{mark}{name}");
            }
            out
        };
        let (marked, unmarked) = (list(&guessed, "?"), list(&exact, ""));
        let row = match (unmarked.is_empty(), marked.is_empty()) {
            (false, false) => format!("{unmarked}, {marked}"),
            (true, _) => marked,
            (false, true) => unmarked.clone(),
        };
        Names {
            count: order.len(),
            maybe: guessed.len(),
            row,
            sure: unmarked,
            guessed: list(&guessed, ""),
        }
    }

    /// `Config::load`, or the file's name for lines outside every item.
    fn name(&self, user: &User) -> String {
        let item = (user.item).and_then(|i| self.outlines.get(user.path)?.items.get(i));
        let Some(item) = item else {
            let file = user
                .path
                .rsplit_once_str("/")
                .map_or(user.path, |(_, f)| f.as_bstr());
            return escape(file);
        };
        let name = escape(item.id.name.as_bytes());
        match &item.id.container {
            Some(container) => {
                let language = crate::grammars().detect(user.path, b"");
                let apart = match language.map(dffy_core::highlight::Language::name) {
                    Some("rust" | "cpp" | "php") => "::",
                    _ => ".",
                };
                format!("{}{apart}{name}", escape(container.as_bytes()))
            }
            None => name,
        }
    }
}
