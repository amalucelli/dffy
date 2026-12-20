//! A walkthrough: what a change is, in a few words for someone who has never
//! seen its code, and the pages to read it by, in order. An agent writes it:
//! one that worked on the change, which `dffy walkthrough apply` keeps
//! ([`command`]), or one that a run has read it
//! ([`super::summary::pages`]). Everything it names was found in the diff
//! first ([`files`]).
//!
//! A page holds changes by name ([`Name`]), not by what they were: an edit
//! leaves a change on its page, marked as changed since. Where
//! those names are in a file is [`Found`]'s to say, and
//! [`super::sorted::Sorted`] puts that together.
//!
//! It belongs to a branch or a review and not to one diff of it ([`Of`]), so
//! it's still there after a commit. A diff shows what it has of each page.

pub(crate) mod command;
pub(super) mod files;
mod found;
pub(super) mod given;

use std::ops::Range;
use std::path::PathBuf;
use std::sync::Arc;

use dffy_core::annotation::Anchor;
use dffy_core::document::Side;
use dffy_core::git::{Repo, Revisions};

pub(crate) use self::found::{Found, NamesIn};
use super::kept::{self, Kept};
use super::read::ReadMarks;
use super::{Entry, REVIEW, REVISIONS, Subject, What, checkout};
use crate::plugin::json::Value;
use crate::review;

/// The most pages there are, and boxes in a diagram.
pub(crate) const MOST_PAGES: usize = 7;
pub(crate) const MOST_BOXES: usize = 8;

/// The most things asked for, and characters of each.
const MOST_ASKED: usize = 8;
const ASKED: usize = 200;

/// The most characters each text has.
pub(super) const WHAT: usize = 300;
pub(super) const TITLE: usize = 40;
pub(super) const LINE: usize = 70;
pub(super) const TEXT: usize = 600;
const LABEL: usize = 24;

/// How to say what a change is, for any agent that does.
pub(crate) const SAYS_WHAT: &str = "\
- `what` says what's different now for whoever uses it, and why, in one or two sentences of everyday words. No names of functions, files or tools there, nor in a page's `title` and `line`.
";

/// How to say what a session was asked for, for the one that made the
/// change.
pub(crate) const SAYS_ASKED: &str = "\
- `asked` is for the session that made the change, and for no other: what you were asked for, at most 8 things of at most 200 characters, in the words of whoever asked, with a plan or a spec you worked from. Leave out what a later request took back. Say nothing of whether it's done: a reviewer does.
";

/// Who pages are for, for any agent that writes some.
pub(crate) const SAYS_WHOM: &str = "\
- Write for a person who has never seen this code and hasn't heard of the project's parts.
";

/// The order of pages that one agent writes by what it read.
pub(crate) const SAYS_ORDER: &str = "\
- Order the pages so that each needs only the ones before it.
";

/// How to write pages, for any agent that writes some.
pub(crate) const SAYS_PAGES: &str = "\
- A page's `title` names what it's about, and its `line` says the most important thing about it beside that in a list.
- A page's `text` is one to three sentences: what this part does and why it's there. Explain a name from the code when you use one.
- Say what's risky, unfinished or not tested instead of selling the change. What breaks something gets a page of its own, whose `line` says so.
- Cover the change. What's mechanical, such as renames, goes on one page that says so.
";

/// How to draw a page's diagram, for one that may have some.
pub(crate) const SAYS_DIAGRAM: &str = "\
- A `diagram` helps where one part hands something to another. It has at most 8 boxes, each of something the page names, and `arrows` from one box's label to another's.
";

pub(crate) const SAYS_LENGTHS: &str = "\
- The longest each text can be, in characters: `what` 300, `title` 40, `line` 70, `text` 600, a box's `label` 24.
";

/// What an agent says of a change. Its texts may hold anything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Walkthrough {
    /// Whose words they are.
    pub agent: String,
    /// When, RFC 3339.
    pub at: String,
    /// Whoever wrote it edited files here, as dffyd saw. No command says so
    /// of itself.
    pub wrote: bool,
    /// A run that read the change wrote it, which the next one may replace.
    pub run: bool,
    /// What the change is, for whoever uses what it changes.
    pub what: String,
    /// What the session that made the change was asked for, in the asker's
    /// words: a reviewer says what of it is done. Empty from anyone else.
    pub asked: Vec<String>,
    /// In the order to read them.
    pub pages: Vec<Arc<Page>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Page {
    /// No other page has it.
    pub title: String,
    /// What the list says after the title.
    pub line: String,
    pub text: String,
    /// In the order to read them.
    pub changes: Vec<Name>,
    pub diagram: Option<Diagram>,
}

/// Boxes and the arrows between them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Diagram {
    /// Each its label and the change it's of, among [`Page::changes`].
    pub boxes: Vec<(String, usize)>,
    /// From one box to another, by their places in [`Diagram::boxes`].
    pub arrows: Vec<(usize, usize)>,
}

/// A change as a page names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Name {
    /// Of a folder, with the `/` it ends in.
    pub path: String,
    pub which: Which,
    /// The code as the page was written.
    was: Was,
    /// That of each file in a folder, by path.
    each: Vec<(String, Was)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Which {
    /// All that changes in the file, but for what its page names besides.
    File,
    /// [`Which::File`] of each file in the folder.
    Folder,
    /// What [`super::Entry::id`] names: a definition as `--outline` has it.
    Id(String),
    /// Lines of one side, found again by their text.
    Lines {
        side: Side,
        lines: Range<usize>,
        anchor: Anchor,
    },
    /// Lines of the new side to read beside the change, which leaves them
    /// as they were: they cover none of it.
    Unchanged { lines: Range<usize>, anchor: Anchor },
}

impl Which {
    /// Whether it's of all of a file, or of a folder's.
    fn is_whole(&self) -> bool {
        matches!(self, Self::File | Self::Folder)
    }

    /// Whether it's of code that the change leaves alone.
    pub(crate) fn is_unchanged(&self) -> bool {
        matches!(self, Self::Unchanged { .. })
    }
}

/// Hashes of the code a page was written on: of what its name is of as it
/// reads now, which is the same in every diff of the branch, and of what
/// changes there, which isn't when a commit had some of that.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Was {
    text: u64,
    change: u64,
}

impl Name {
    /// One of no code, for the tests of how it's said.
    #[cfg(test)]
    pub(crate) fn of(path: &str, which: Which) -> Self {
        Self {
            path: path.to_owned(),
            which,
            was: Was::default(),
            each: Vec::new(),
        }
    }

    /// `function:find in src/plugin.rs`, as it was given.
    pub(crate) fn words(&self) -> String {
        match &self.which {
            Which::File | Which::Folder => self.path.clone(),
            Which::Id(id) => format!("{id} in {}", self.path),
            Which::Lines { side, lines, .. } => {
                let side = match side {
                    Side::Old => "old ",
                    Side::New => "",
                };
                let (first, last) = (lines.start + 1, lines.end);
                format!("{side}lines {first}-{last} of {}", self.path)
            }
            Which::Unchanged { lines, .. } => {
                let (first, last) = (lines.start + 1, lines.end);
                format!("unchanged lines {first}-{last} of {}", self.path)
            }
        }
    }

    /// Whether `other` names the same.
    fn names(&self, other: &Self) -> bool {
        self.path == other.path
            && match (&self.which, &other.which) {
                (Which::File, Which::File) | (Which::Folder, Which::Folder) => true,
                (Which::Id(a), Which::Id(b)) => a == b,
                (Which::Unchanged { lines: a, .. }, Which::Unchanged { lines: b, .. }) => a == b,
                (
                    Which::Lines { side, lines, .. },
                    Which::Lines {
                        side: other_side,
                        lines: other_lines,
                        ..
                    },
                ) => (side, lines) == (other_side, other_lines),
                _ => false,
            }
    }
}

impl Page {
    /// How many of its names are of something that changes.
    pub(crate) fn named(&self) -> usize {
        let names = self.changes.iter();
        names.filter(|name| !name.which.is_unchanged()).count()
    }

    /// One of dffy's own words, with whose they are: of no walkthrough, and
    /// naming nothing.
    pub(crate) fn of_dffy(title: &str, text: &str) -> (Arc<Walkthrough>, Arc<Self>) {
        let by = Walkthrough {
            agent: "dffy".to_owned(),
            at: String::new(),
            wrote: false,
            run: false,
            what: String::new(),
            asked: Vec::new(),
            pages: Vec::new(),
        };
        let page = Self {
            title: title.to_owned(),
            line: String::new(),
            text: text.to_owned(),
            changes: Vec::new(),
            diagram: None,
        };
        (Arc::new(by), Arc::new(page))
    }
}

impl Walkthrough {
    /// What's said of whoever wrote it beside their name.
    pub(crate) fn mark(&self) -> Option<&'static str> {
        self.wrote.then_some("wrote the change")
    }

    /// For the benchmarks: one with `changes` on `n` pages in turn.
    pub(crate) fn dealt<'a>(changes: impl Iterator<Item = &'a Entry>, n: usize) -> Self {
        let mut names = vec![Vec::new(); n.max(1)];
        for (at, change) in changes.enumerate() {
            let which = match change.what {
                What::File => Which::File,
                What::Item(_) | What::Outside => Which::Id(change.id.clone()),
            };
            let hash = match which {
                Which::File => change.file,
                _ => change.hash,
            };
            names[at % n.max(1)].push(Name {
                path: change.path.to_string(),
                which,
                was: Was {
                    text: 0,
                    change: hash,
                },
                each: Vec::new(),
            });
        }
        let pages = names.into_iter().enumerate().map(|(at, changes)| {
            Arc::new(Page {
                title: format!("Page {}", at + 1),
                line: "Dealt to a page in turn.".to_owned(),
                text: "Each change goes to the next page, whatever it is.".to_owned(),
                changes,
                diagram: None,
            })
        });
        Self {
            agent: "the benchmark".to_owned(),
            at: String::new(),
            wrote: false,
            run: false,
            what: "Every change, dealt to pages.".to_owned(),
            asked: Vec::new(),
            pages: pages.collect(),
        }
    }

    /// `by claude`, or `by claude, who wrote the change`.
    pub(crate) fn by(&self) -> String {
        let agent = review::model::text::one_line(&self.agent);
        match self.mark() {
            Some(mark) => format!("by {agent}, who {mark}"),
            None => format!("by {agent}"),
        }
    }
}

/// Whose a walkthrough is.
///
/// Every diff that ends at what's checked out is the branch's: uncommitted
/// changes, staged or not, those since a checkpoint, `main..` and `main`
/// itself, and a review whose head is checked out. With nothing on a
/// branch, it's the commit's, in that worktree. A review whose head isn't
/// checked out has its own, and any other range goes by the revisions as
/// given, so that `main..topic` is the same one after a push. The paths a
/// diff is limited to don't count. One shown reversed is its own. The pages
/// a run writes of a piece are the piece's, kept as its decisions are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Of {
    key: String,
    /// Of a piece, the change it's of.
    change: Option<String>,
    /// The directory [`Kept::FILE`] is under; `None` outside git, where
    /// nothing is kept.
    store: Option<PathBuf>,
}

/// A review shown, by what names it and the commit it's of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Shown {
    pub review: String,
    pub head: String,
}

impl Shown {
    /// Whether it's what `head`, the working tree's commit, is on: what's
    /// said of it is of what's checked out then, on a branch or on none, as
    /// any command run there has it.
    pub(crate) fn is_checked_out(&self, head: Option<&str>) -> bool {
        head == Some(self.head.as_str())
    }
}

impl Of {
    pub(crate) fn new(
        repo: &Repo,
        (revisions, reverse): (&Revisions, bool),
        review: Option<&Shown>,
    ) -> Self {
        let branch = review::current_branch(repo);
        let here = match review {
            Some(shown) => shown.is_checked_out(review::head_commit(repo).as_deref()),
            None => ends_here(&revisions.revs, branch.as_deref()),
        };
        let mut key = match review {
            _ if here => checkout(repo),
            Some(shown) => format!("{REVIEW}{}", shown.review),
            None => format!("{REVISIONS}{}", revisions.revs.join(" ")),
        };
        if reverse {
            key.push_str(" -R");
        }
        Self {
            key,
            change: None,
            store: review::shared_dir(repo),
        }
    }

    /// Of the piece `subject`.
    pub(super) fn of_piece(subject: &Subject) -> Self {
        let (key, change) = subject.kept_as();
        Self {
            key: key.to_owned(),
            change: change.map(str::to_owned),
            store: subject.store.clone(),
        }
    }

    /// Where `repo`'s walkthroughs and what's read of its changes are kept.
    pub(crate) fn files(repo: &Repo) -> Vec<PathBuf> {
        let dir = review::shared_dir(repo).into_iter();
        dir.flat_map(|dir| [dir.join(Walkthrough::FILE), dir.join(ReadMarks::FILE)])
            .collect()
    }

    /// The one kept, if there is one. It reads a file that holds others' too.
    pub(crate) fn read(&self) -> Result<Option<Walkthrough>, String> {
        self.read_as()
    }

    /// The `T` kept of it.
    pub(super) fn read_as<T: Kept>(&self) -> Result<Option<T>, String> {
        let Some(dir) = &self.store else {
            return Ok(None);
        };
        Ok(kept::read_as(&dir.join(T::FILE), &self.key)?.map(|(of, _)| of))
    }

    /// Keeps what `change` makes of the `T` kept of it, and gives that;
    /// `None` outside git.
    pub(super) fn update<T: Kept>(
        &self,
        change: impl FnOnce(Option<T>) -> T,
    ) -> Result<Option<T>, String> {
        let Some(dir) = &self.store else {
            return Ok(None);
        };
        let key = (self.key.as_str(), self.change.as_deref());
        let kept = kept::update(&dir.join(T::FILE), key, |was| change(was.map(|of| of.0)))?;
        Ok(Some(kept.0))
    }

    /// Keeps `walkthrough` in place of the one there was.
    fn keep(&self, walkthrough: &Walkthrough) -> Result<(), String> {
        let dir = self.store.as_ref().ok_or("there's nowhere to keep it")?;
        kept::put_in(&dir.join(Walkthrough::FILE), (&self.key, None), walkthrough).map(drop)
    }

    /// Keeps `walkthrough`, which a run wrote, unless there's one that none
    /// did. Returns whether it did: outside git, where there's nothing to
    /// keep it in, as if it had.
    pub(super) fn keep_of_run(&self, walkthrough: &Walkthrough) -> Result<bool, String> {
        let mut kept = true;
        self.update(|now: Option<Walkthrough>| match now {
            Some(now) if !now.run => {
                kept = false;
                now
            }
            _ => walkthrough.clone(),
        })?;
        Ok(kept)
    }

    /// Deletes it; false when there was none.
    fn remove(&self) -> Result<bool, String> {
        (self.store.as_ref()).map_or(Ok(false), |dir| {
            kept::remove(&dir.join(Walkthrough::FILE), &self.key)
        })
    }
}

/// Whether a diff of `revs` ends at what's checked out, on `branch` if
/// that's one.
fn ends_here(revs: &[String], branch: Option<&str>) -> bool {
    let end = match revs {
        [] => return true,
        [rev] => match rev.rsplit_once("..") {
            Some((_, end)) => end.trim_start_matches('.'),
            None => match rev.split_once("^!").or_else(|| rev.split_once("^-")) {
                Some((end, _)) => end,
                // Compared with the working tree.
                None => return true,
            },
        },
        [.., end] => end,
    };
    matches!(end, "" | "HEAD" | "@")
        || branch.is_some_and(|branch| {
            let end = end.strip_prefix("refs/").unwrap_or(end);
            end.strip_prefix("heads/").unwrap_or(end) == branch
        })
}

impl Kept for Walkthrough {
    const FILE: &str = "dffy/walkthrough.json";

    fn fields(&self) -> Vec<(&'static str, Value)> {
        let mut out = vec![
            ("agent", kept::string(&self.agent)),
            ("at", kept::string(&self.at)),
            ("wrote", Value::Bool(self.wrote)),
            ("run", Value::Bool(self.run)),
        ];
        out.extend(self.given(true));
        out
    }

    fn decode(value: &Value) -> Option<Self> {
        let is = |key: &str| value.get(key) == Some(&Value::Bool(true));
        Some(Self {
            agent: kept::text(value, "agent")?,
            at: kept::text(value, "at")?,
            wrote: is("wrote"),
            run: is("run"),
            ..given::read(value).ok()?
        })
    }
}

#[cfg(test)]
pub(crate) mod tests;
