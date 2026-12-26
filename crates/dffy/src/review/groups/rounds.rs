//! Where a review stands once it went back and forth: what became of each of
//! its comments on the host. All of it is counted from the comments file and
//! from where its lines are in the diff shown, and nothing of it is an
//! agent's: what can't be told that way has a count of its own.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::Path;

use dffy_core::annotation::Anchor;
use dffy_core::bstr::{BStr, BString};
use dffy_core::document::Side;
use dffy_core::git::Repo;

use super::kept::{self, Kept};
use crate::plugin::json::Value;
use crate::review::model::text::summary;
use crate::review::model::{At, Comments};
use crate::review::session::plural;
use crate::review::{self, Comment, number};

/// What became of a comment of the user's, in the order they're listed in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Came {
    Resolved,
    /// Its lines aren't as they were when it was written, whether anyone
    /// replied or not.
    Changed,
    /// Its lines aren't found, or may be any of several: whether they're as
    /// they were can't be told.
    Lost,
    /// Somebody else wrote last in its thread, and its lines are as they were.
    Replied,
    /// The same, of a comment without lines to compare: on a whole file, or on
    /// lines that its host couldn't give.
    RepliedWithoutLines,
    Unanswered,
    /// Its file isn't in the diff shown, or the side it's on is another
    /// version there, so nothing tells of its lines.
    Away,
    /// Its lines are still to be found, for as long as its file's diff takes:
    /// every file with comments is diffed in the background, on screen or not
    /// ([`Comments::pending`]).
    Unplaced,
}

/// A thread, by its first comment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Told {
    pub root: String,
    pub path: BString,
    /// The first line of what it says.
    pub says: String,
    pub author: String,
    /// Its lines, 0-based, and what they said: where they are now, or where
    /// they were when they aren't there. `None` of one on a whole file.
    pub on: Option<(Side, Range<usize>, Option<Anchor>)>,
}

/// What the diff shown can tell of the comments.
pub(crate) struct Shown<'a> {
    /// Only the threads in these files, when that's given.
    pub within: Option<&'a HashSet<BString>>,
    /// Whether its old side is the review's base, which comments on an old
    /// side are of, and not the commit last reviewed.
    pub from_base: bool,
    /// Whether the comments on this path were looked for in its file as that
    /// is now.
    pub is_placed: &'a dyn Fn(&str) -> bool,
}

/// The review's threads on its host that nothing else lists.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Rounds {
    /// The user's.
    pub yours: Vec<(Came, Told)>,
    /// Those of others that are open.
    pub others: Vec<Told>,
}

impl Rounds {
    /// Of `comments`, but for the threads that `listed` has, which are listed
    /// as what they were started for, on what's `shown`.
    pub(crate) fn of(comments: &Comments, listed: &HashSet<String>, shown: &Shown<'_>) -> Self {
        let mut out = Self::default();
        for (first, at) in placed(comments, shown).filter(|(of, _)| !listed.contains(&of.id)) {
            if first.author.is_empty() {
                let came = came(comments, first, at.as_ref(), shown.from_base);
                out.yours.push((came, told(first, at.as_ref())));
            } else if !first.resolved {
                out.others.push(told(first, at.as_ref()));
            }
        }
        // As the file has them within each.
        out.yours.sort_by_key(|(came, _)| *came);
        out
    }
}

/// The threads that the user started on the review's host and that aren't
/// resolved, by their first comments, in the files at `within` when that's
/// given. A reply or a change to the code doesn't say that what they asked
/// for was done, so neither takes one off.
pub(crate) fn open_of_yours(comments: &Comments, within: Option<&HashSet<BString>>) -> Vec<String> {
    hosted(comments, within)
        .filter(|first| is_yours_open(first))
        .map(|first| first.id.clone())
        .collect()
}

/// What `n` open comments keep the change from being ready by, `whose` being
/// which: `2 comments of yours aren't resolved`.
pub(crate) fn unresolved(n: usize, whose: &str) -> String {
    let are = if n == 1 { "isn't" } else { "aren't" };
    format!("{} {whose} {are} resolved", plural(n, "comment"))
}

fn is_yours_open(first: &Comment) -> bool {
    first.author.is_empty() && !first.resolved
}

/// How many of the user's comments were open right after each review that
/// they posted from dffy, the first of them first.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Posts {
    pub open: Vec<usize>,
}

impl Posts {
    /// The most kept of a review, the last ones.
    const MOST: usize = 50;

    /// Of the review whose comments are in the file `comments`; none outside
    /// git.
    pub(crate) fn read(repo: &Repo, comments: &Path) -> Result<Self, String> {
        let Some(dir) = review::shared_dir(repo) else {
            return Ok(Self::default());
        };
        let kept = kept::read_as(&dir.join(Self::FILE), &comments.to_string_lossy())?;
        Ok(kept.map_or_else(Self::default, |(posts, _)| posts))
    }

    /// Keeps how many are open now that one was posted, as the file has them.
    pub(crate) fn keep(repo: &Repo, comments: &Path) -> Result<Self, String> {
        let Some(dir) = review::shared_dir(repo) else {
            return Ok(Self::default());
        };
        let there = review::read(comments)?.comments;
        let open = there.iter().filter(|c| c.starts_on_host());
        let open = open.filter(|first| is_yours_open(first)).count();
        let key = comments.to_string_lossy();
        let (posts, _) = kept::update(&dir.join(Self::FILE), (&key, None), |was| {
            let mut posts: Self = was.map(|(posts, _)| posts).unwrap_or_default();
            posts.open.push(open);
            posts
                .open
                .drain(..posts.open.len().saturating_sub(Self::MOST));
            posts
        })?;
        Ok(posts)
    }
}

impl Kept for Posts {
    const FILE: &str = "dffy/rounds.json";

    fn fields(&self) -> Vec<(&'static str, Value)> {
        let open = self.open.iter().map(|open| number(*open)).collect();
        vec![("open", Value::Array(open))]
    }

    fn decode(value: &Value) -> Option<Self> {
        let open = kept::list(value, "open", Value::as_usize)?;
        Some(Self { open })
    }
}

/// Whether the review has threads on its host, and all are resolved.
pub(crate) fn all_resolved(comments: &Comments) -> bool {
    let mut threads = comments.hosted().peekable();
    threads.peek().is_some() && threads.all(|first| first.resolved)
}

/// The first comments of the threads on the review's host. A comment on the
/// review as a whole starts none, and one of a review not submitted yet
/// isn't seen by anyone else.
fn hosted<'a>(
    comments: &'a Comments,
    within: Option<&'a HashSet<BString>>,
) -> impl Iterator<Item = &'a Comment> {
    comments.hosted().filter(move |first| {
        within.is_none_or(|within| within.contains(BStr::new(comments.home(first))))
    })
}

/// Those of [`hosted`] that `shown` has, each with where it is there, once
/// its file's were looked for.
fn placed<'a>(
    comments: &'a Comments,
    shown: &'a Shown<'_>,
) -> impl Iterator<Item = (&'a Comment, Option<At>)> {
    let mut placed: HashMap<&str, HashMap<String, At>> = HashMap::new();
    hosted(comments, shown.within).map(move |first| {
        let home = comments.home(first);
        let at = placed.entry(home).or_insert_with(|| {
            let threads = comments.threads(home.as_bytes());
            let threads = threads.filter(|_| (shown.is_placed)(home));
            let threads = threads.iter().flat_map(|threads| threads.iter());
            threads.map(|of| (of.root.clone(), of.at.clone())).collect()
        });
        (first, at.remove(&first.id))
    })
}

/// Whether somebody else wrote last in the thread of `first`. What nobody
/// else sees on the host answers nothing there.
fn is_answered(comments: &Comments, first: &Comment) -> bool {
    let thread = comments.thread(&first.id);
    let last = (thread.iter()).rfind(|of| of.reference.is_some() && !of.pending);
    last.is_some_and(|last| !last.author.is_empty())
}

fn came(comments: &Comments, first: &Comment, at: Option<&At>, from_base: bool) -> Came {
    let home = comments.home(first).as_bytes();
    let side = first.range().map(|(side, _)| side);
    match at {
        _ if first.resolved => return Came::Resolved,
        _ if comments.file_of(home).is_none() => return Came::Away,
        _ if side == Some(review::Side::Old) && !from_base => return Came::Away,
        None if side.is_some() => return Came::Unplaced,
        Some(At::Changed { .. }) => return Came::Changed,
        Some(At::Lost) => return Came::Lost,
        _ => {}
    }
    match is_answered(comments, first) {
        true if side.is_none() => Came::RepliedWithoutLines,
        true => Came::Replied,
        false => Came::Unanswered,
    }
}

fn told(first: &Comment, at: Option<&At>) -> Told {
    let on = first.range().map(|(side, was)| {
        let side = match side {
            review::Side::Old => Side::Old,
            review::Side::New => Side::New,
        };
        let lines = match at {
            Some(At::Line { lines, .. }) => lines.clone(),
            _ => was,
        };
        (side, lines, first.anchor.clone())
    });
    // An old side's lines are the old file's, by the name it had.
    let old = matches!(on, Some((Side::Old, ..)));
    let path = first.old_path.as_ref().filter(|_| old);
    Told {
        root: first.id.clone(),
        path: path.unwrap_or(&first.path).as_str().into(),
        says: summary(&first.text),
        author: first.author.clone(),
        on,
    }
}
