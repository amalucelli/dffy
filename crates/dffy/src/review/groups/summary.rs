//! What an agent that read a diff says of it: what the change is, in a
//! sentence or a few, for each part of its overview's map a name and what
//! the change does there, and what's to decide before it goes in
//! ([`super::decisions`]). It's asked for in one run ([`request`]), in which
//! agents read the change themselves ([`place`]), one or several side by
//! side ([`split`]), whose words are put together ([`merge`], [`order`]).
//!
//! The words are the agent's: plain text that may hold anything, terminal
//! escapes included, so whoever draws it escapes it.

mod mend;
mod merge;
pub(super) mod order;
mod place;
pub(super) mod request;
pub(super) mod split;
mod telling;

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use dffy_core::annotation::Anchor;
use dffy_core::bstr::{BStr, BString, ByteSlice as _};
use dffy_core::diff::Text;
use dffy_core::document::Side;
use dffy_core::git::{FileDiff, Repo, Snapshot};
use dffy_core::outline::Outline;
use dffy_core::overview;

use self::place::Place;
pub(super) use self::telling::Telling;
use super::decisions::raised::{self, Carried, Pinned, Raised, Within};
use super::decisions::settle::{self, Code};
use super::decisions::{Decision, Read};
use super::kept::{self, Kept};
use super::readers::Reader;
use super::request::Reading;
use super::took::Took;
use super::{Entry, Grouping, Job, State, Subject, What, answer, having};
use crate::plugin::json::Value;
use crate::review;
use crate::review::model::Comments;
use crate::review::session::{Effect, plural};

/// The most that's kept of an answer's words, in characters.
const MAX_SUMMARY: usize = 1000;
const MAX_NAME: usize = 48;
const MAX_DOES: usize = 200;

/// The most of what was asked for that an agent is sent, in bytes.
pub(crate) const MAX_ASKED: usize = request::MAX_ASKED_BYTES;

/// What an agent says of a diff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Summary {
    /// Whose words they are.
    pub agent: String,
    /// How it ran, as its replies are labeled.
    pub mark: Option<String>,
    /// When it answered, RFC 3339.
    pub at: String,
    /// What of its answer wasn't used, a few words each.
    pub dropped: Vec<String>,
    /// What it raised and took back, by what's at stake and what it said.
    pub withdrawn: Vec<(String, String)>,
    /// What its run took, once that's over.
    pub took: Option<Took>,
    /// This user's dffy got it: one that's kept may have come with the
    /// repository.
    ours: bool,
    /// Its agent reads still, or ended before it said all there is.
    partial: bool,
    /// How many of its reads said all they would; `None` of one kept before
    /// they were counted.
    reads: Option<usize>,
    /// What of the change nobody read, and why, a few words each.
    gaps: Vec<String>,
    /// What the change is: a sentence or a few on one line. Empty for one
    /// that doesn't say so yet.
    pub text: String,
    /// By the part's name.
    parts: HashMap<Option<String>, Words>,
    /// By path, a hash of the file's changes as it was told of them.
    files: HashMap<String, u64>,
    /// What's to decide, most at stake first; `None` for one that wasn't
    /// asked for that.
    decisions: Option<Vec<Raised>>,
    /// What an earlier run raised, and this one didn't though it read the
    /// same files: still to be decided.
    unsaid: Vec<Raised>,
    /// What an earlier run raised whose code was gone as this one read the
    /// change: no longer to be decided.
    gone: Vec<Raised>,
    /// How many more it raised, which can't be shown.
    lost: usize,
    /// The files that it was to read, by path, and those of them that it
    /// read, as it was sent them whole or opened them, and that it didn't,
    /// when that's known.
    to_read: Vec<String>,
    opened: Option<Vec<String>>,
    unread: Option<Arc<Vec<String>>>,
    /// Of the files to read, those given whole in a prompt and those the
    /// plugin saw opened, counted apart; `None` of one kept before they
    /// were.
    given: Option<Vec<String>>,
    seen: Option<Vec<String>>,
    /// What else changed: `2 docs`.
    pub(super) left_out: Vec<String>,
    /// The files, by path, given to someone who said all there is to say of
    /// them.
    covered: Vec<String>,
}

/// Whether `said`, of what wasn't used of a kept answer, counts decisions
/// that it doesn't keep, so that the page couldn't list them: what an
/// answer kept by an earlier dffy says of what it took back or shows as
/// one with another. The page counts those from what's kept of them.
fn is_uncounted(said: &str) -> bool {
    let Some((n, words)) = said.split_once(' ') else {
        return false;
    };
    let is = |one: &str, many: &str| words == if n == "1" { one } else { many };
    n.bytes().all(|b| b.is_ascii_digit() || b == b',')
        && (is("decision it took back", "decisions it took back")
            || is(
                "decision merged into another",
                "decisions merged into others",
            )
            || is(
                "decision shown as one with another",
                "decisions shown as one with another",
            ))
}

/// What an agent says of a part, each on one line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Words {
    /// A few words to call it by.
    pub name: String,
    /// What the change does there, a sentence.
    pub does: String,
}

/// A change of the diff as it is now.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Now<'a> {
    pub entry: &'a Entry,
    /// The line it starts on, 0-based, for a definition.
    pub start: Option<usize>,
}

impl<'a> Now<'a> {
    /// `entry`, of a file with this `outline`, if it could be read.
    pub(crate) fn of(entry: &'a Entry, outline: Option<&Outline>) -> Self {
        let start = match entry.what {
            What::Item(item) => outline.and_then(|outline| outline.items.get(item)),
            What::Outside | What::File => None,
        };
        Self {
            entry,
            start: start.map(|item| item.place.lines.start),
        }
    }
}

/// What an agent was asked to read.
#[derive(Default)]
pub(super) struct Described {
    /// The names of the parts, which the prompt numbers from 1.
    pub parts: Vec<Option<String>>,
    /// As [`Summary`] has them.
    pub files: HashMap<String, u64>,
    pub to_read: Vec<String>,
    pub left_out: Vec<String>,
    /// The changed lines of the files given to the readers.
    pub lines: usize,
    /// By reader, the files it's given, by path, and those of them that its
    /// prompt has whole.
    pub shares: Vec<Vec<String>>,
    pub sent: Vec<HashSet<String>>,
    /// How many files to read nobody is given, as there are too many.
    pub left: usize,
    /// What's known of the rest of the files, when only those that changed
    /// since are given to anyone.
    pub again: Option<Arc<Summary>>,
    pub held: Held,
    /// Where the files that don't change are read.
    pub sides: Option<(Repo, [Snapshot; 2])>,
    /// Where it's read.
    pub place: Option<Place>,
}

impl Described {
    /// [`raised::Find`].
    fn find(&self, path: &str, side: Side, lines: Range<usize>) -> Option<Pinned> {
        let path = self.held.named(path);
        let pin = |text: &Text| {
            let lines = lines.start..lines.end.min(text.len());
            (!lines.is_empty()).then(|| Anchor::new(text, lines))
        };
        let anchor = match self.held.text(path, side) {
            Some(text) => pin(text),
            None => pin(&self.unchanged(path.into(), side)?),
        }?;
        Some(Pinned {
            within: self.held.within(path, side, &lines),
            path: path.to_owned(),
            side,
            start: lines.start,
            anchor,
            note: None,
        })
    }

    /// The file at `path` on `side`, as the agent was asked about it.
    pub(super) fn text(&self, path: &BStr, side: Side) -> Option<Text> {
        match self.held.text(&path.to_str_lossy(), side) {
            Some(text) => Some(text.clone()),
            None => self.unchanged(path, side),
        }
    }

    /// A file of the repository that the change leaves alone.
    fn unchanged(&self, path: &BStr, side: Side) -> Option<Text> {
        let (repo, snapshots) = self.sides.as_ref()?;
        settle::loader(repo, Some(*snapshots))(path, side)
    }

    /// Every definition that changes, as [`Code::new`] takes them.
    pub(super) fn changes(&self) -> impl Iterator<Item = (String, &str, Option<usize>)> {
        self.held.changes.iter().flat_map(|(path, changes)| {
            let path = path.to_str_lossy().into_owned();
            let file = std::iter::once((path.clone(), "", None));
            let definitions = changes.iter();
            file.chain(
                definitions.map(move |of| (path.clone(), of.id.as_str(), Some(of.lines.start))),
            )
        })
    }

    /// Which of the files to read `readers` read, those that answered: what
    /// each was sent whole, and what it opened. `None` when that isn't known
    /// of each.
    fn read(&self, readers: &[Reader]) -> Option<Vec<String>> {
        let place = self.place.as_ref()?;
        let mut read: HashSet<String> = HashSet::new();
        let mut any = false;
        for reader in readers {
            if !matches!(reader.end, Some(Ok(_))) {
                continue;
            }
            any = true;
            let sent = self.sent.get(reader.share)?;
            read.extend(sent.iter().cloned());
            if let Some(files) = &reader.opened {
                read.extend(place.opened(files, &self.to_read));
            } else {
                let mut given = self.shares.get(reader.share)?.iter();
                let all = given.all(|path| sent.contains(path) || !self.to_read.contains(path));
                all.then_some(())?;
            }
        }
        let to_read = self.to_read.iter().filter(|path| read.contains(*path));
        any.then(|| to_read.cloned().collect())
    }

    /// Of the files to read, those that `readers` that answered were given
    /// whole in their prompts, and those they were seen to open.
    fn given(&self, readers: &[Reader]) -> [Vec<String>; 2] {
        let (mut given, mut opened) = (HashSet::new(), HashSet::new());
        for reader in readers.iter().filter(|r| matches!(r.end, Some(Ok(_)))) {
            given.extend(self.sent.get(reader.share).into_iter().flatten());
            if let (Some(place), Some(files)) = (&self.place, &reader.opened) {
                opened.extend(place.opened(files, &self.to_read));
            }
        }
        let of = |set: &dyn Fn(&String) -> bool| {
            let paths = self.to_read.iter().filter(|path| set(path));
            paths.cloned().collect()
        };
        [
            of(&|path| given.contains(path)),
            of(&|path| opened.contains(path)),
        ]
    }
}

/// The files an agent was asked about, to find the lines its answer names.
#[derive(Default)]
pub(super) struct Held {
    files: Vec<FileDiff>,
    /// By path, each of its definitions that change.
    changes: HashMap<BString, Vec<Changing>>,
}

/// A definition that changes.
struct Changing {
    /// [`Entry::id`].
    id: String,
    side: Side,
    lines: Range<usize>,
}

impl Held {
    /// Of `files`, each with its outline and what changes in it.
    pub(super) fn new(files: impl Iterator<Item = (FileDiff, Outline, Vec<Entry>)>) -> Self {
        let mut out = Self::default();
        for (diff, outline, entries) in files {
            let changes = entries.into_iter().filter_map(|entry| match entry.what {
                What::Item(item) => {
                    let place = &outline.items[item].place;
                    Some(Changing {
                        id: entry.id,
                        side: place.side,
                        lines: place.lines.clone(),
                    })
                }
                What::Outside | What::File => None,
            });
            (out.changes).insert(diff.change.path.clone(), changes.collect());
            out.files.push(diff);
        }
        out
    }

    /// The file at `path` on `side`, of those that change.
    fn text(&self, path: &str, side: Side) -> Option<&Text> {
        let diff = having(&self.files, path, side)?;
        Some(match side {
            Side::Old => &diff.old,
            Side::New => &diff.new,
        })
    }

    /// The path that an agent means by `path`, which may be where the file
    /// is in its copy.
    fn named<'a>(&'a self, path: &'a str) -> &'a str {
        let path = path.strip_prefix("./").unwrap_or(path);
        let paths = || {
            let files = self.files.iter().map(|diff| &diff.change);
            let paths = files.flat_map(|change| [change.path.as_bstr(), change.old_path()]);
            paths.filter_map(|path| path.to_str().ok())
        };
        if paths().any(|of| of == path) {
            return path;
        }
        let is = |of: &&str| {
            path.strip_suffix(of)
                .is_some_and(|rest| rest.ends_with('/'))
        };
        paths().filter(is).max_by_key(|of| of.len()).unwrap_or(path)
    }

    /// What changes around `lines` of the file at `path` on `side`, 0-based:
    /// the innermost definition that any of them is in, or else the file,
    /// when they're shown with its changes.
    fn within(&self, path: &str, side: Side, lines: &Range<usize>) -> Option<Within> {
        let diff = having(&self.files, path, side)?;
        let path = diff.change.path.to_str_lossy().into_owned();
        let meets = |of: &Range<usize>| of.start < lines.end && lines.start < of.end;
        let changes = self.changes.get(&diff.change.path).into_iter().flatten();
        let around = changes.filter(|of| of.side == side && meets(&of.lines));
        if let Some(of) = around.min_by_key(|of| of.lines.len()) {
            return Some(Within {
                path,
                definition: Some((of.id.clone(), of.lines.start)),
            });
        }
        let near = diff.hunks.iter().any(|hunk| {
            meets(&match side {
                Side::Old => hunk.old_start..hunk.old_start + hunk.old_len,
                Side::New => hunk.new_start..hunk.new_start + hunk.new_len,
            })
        });
        near.then_some(Within {
            path,
            definition: None,
        })
    }
}

impl Subject {
    /// The summary kept of it, as [`Subject::kept`] reads its groups.
    pub(crate) fn kept_summary(&self) -> Result<Option<Summary>, String> {
        let kept = self.read_as::<Summary>()?;
        Ok(kept.map(|(summary, text)| Summary {
            ours: self.ours.read().has(&text),
            ..summary
        }))
    }

    /// Keeps `summary` of it.
    pub(super) fn keep_summary(&self, summary: &Summary) -> Result<(), String> {
        match self.keep(summary)? {
            Some(text) => self.ours.keep(&text),
            None => Ok(()),
        }
    }
}

impl Grouping {
    /// Starts run `id` to have an agent read `subject`, the diff shown,
    /// whose review `comments` describe; what's to be said when one runs
    /// already. What the checks say and what was asked for are
    /// [`Reading::with`]'s.
    pub(crate) fn summarize(
        &mut self,
        id: u64,
        subject: Subject,
        comments: Option<&Comments>,
    ) -> Result<Reading, Vec<Effect>> {
        self.begin(Job::Summary, id, subject, comments)
    }

    /// [`Grouping::show`] with what [`Subject::kept_summary`] said. What an
    /// agent says as it reads is newer.
    pub(crate) fn show_summary(&mut self, subject: Subject, kept: Option<Summary>) {
        self.turn_to(subject);
        if !self.is_reading() || self.summary.result.is_none() {
            self.summary.show(kept);
        }
    }

    /// Whether an agent reads the diff shown.
    pub(super) fn is_reading(&self) -> bool {
        let run = self.run.as_ref().filter(|run| run.job == Job::Summary);
        run.is_some_and(|run| self.shows(&run.subject))
    }

    /// Whether an agent reads `subject`, shown or not.
    pub(crate) fn reads(&self, subject: &Subject) -> bool {
        let run = self.run.as_ref().filter(|run| run.job == Job::Summary);
        run.is_some_and(|run| run.subject == *subject)
    }

    /// What the run that's going makes.
    pub(crate) fn job(&self) -> Option<Job> {
        self.run.as_ref().map(|run| run.job)
    }

    /// Where the summary stands, as [`Grouping::state`] does of the groups.
    pub(crate) fn summary_state(&self) -> State<'_, Summary> {
        self.summary.state(self.asking(Job::Summary))
    }

    /// The summary of the diff shown, whatever a run is doing.
    pub(crate) fn summary(&self) -> Option<&Arc<Summary>> {
        self.summary.result.as_ref()
    }
}

impl Summary {
    /// What its agent says is to decide.
    pub(super) fn raised(&self) -> Option<&[Raised]> {
        self.decisions.as_deref()
    }

    /// That, and then what it didn't say again, each with whether it is
    /// that.
    pub(super) fn all(&self) -> impl Iterator<Item = (&Raised, bool)> {
        let raised = self.raised().unwrap_or_default().iter();
        let unsaid = self.unsaid.iter().map(|of| (of, true));
        raised.map(|of| (of, false)).chain(unsaid)
    }

    /// How many of the files it was to read its agent read, as far as that
    /// was seen, when it was.
    pub(super) fn read_files(&self) -> Option<Read> {
        let unread = self.unread.as_ref()?;
        let apart = (self.given.as_ref()).zip(self.seen.as_ref());
        let apart = apart.map(|(given, seen)| {
            let given: HashSet<&String> = given.iter().collect();
            [
                given.len(),
                seen.iter().filter(|f| !given.contains(f)).count(),
            ]
        });
        Some(Read {
            opened: self.to_read.len() - unread.len(),
            of: self.to_read.len(),
            apart,
        })
    }

    /// The files its agent wasn't seen to read, when that's known.
    pub(super) fn unread(&self) -> Option<Arc<Vec<String>>> {
        self.unread.clone()
    }

    /// Why a change isn't said to be ready by what its agent says, a few
    /// words each, with how many files changed `since`.
    pub(super) fn held_back(&self, since: Option<usize>) -> Vec<String> {
        let mut out = Vec::new();
        if self.partial && self.gaps.is_empty() {
            out.push(format!("{} didn't finish reading it", self.agent));
        }
        out.extend(self.gaps.iter().cloned());
        match self.read_files() {
            None if self.partial => {}
            None => out.push(format!("dffy can't see which files {} opens", self.agent)),
            Some(read) if read.opened < read.of => {
                let files = plural(read.of - read.opened, "file");
                out.push(format!("dffy didn't see {} open {files}", self.agent));
            }
            Some(_) => {}
        }
        if self.lost > 0 {
            let lost = plural(self.lost, "decision");
            out.push(format!("{lost} it raised can't be shown"));
        }
        match since {
            None => out.push("whether the code changed since isn't known yet".to_owned()),
            Some(0) => {}
            Some(files) => out.push(format!("{} changed since", plural(files, "file"))),
        }
        if !self.ours {
            out.push("nothing shows that your dffy got this answer".to_owned());
        }
        out
    }

    /// How many files changed since it was asked for, the new ones and those
    /// no longer there among them, `now` being every change of the diff.
    pub(super) fn changed_since(&self, now: &[Now]) -> usize {
        let now = hashes(now.iter().map(|now| now.entry));
        let gone = (self.files.keys()).filter(|path| !now.contains_key(*path));
        let other = (now.iter()).filter(|(path, hash)| self.files.get(*path) != Some(hash));
        let other = other.map(|(path, _)| path);
        gone.chain(other).collect::<HashSet<_>>().len()
    }

    /// Has each decision be the one it's the same as of `earlier`, a run
    /// before: [`raised::follow`].
    pub(super) fn follow(&mut self, earlier: &Self, code: &mut Code) -> Vec<Carried> {
        let of = self.decisions.as_deref_mut().unwrap_or_default();
        raised::follow(of, earlier.all().map(|(of, _)| of), code)
    }

    /// Whether it's less than its agent was to say.
    pub(super) fn is_partial(&self) -> bool {
        self.partial
    }

    /// How many of its reads said all they would, when that was counted.
    pub(super) fn reads(&self) -> Option<usize> {
        self.reads
    }

    /// Adds what's to decide by `earlier`, a run before, unless this one
    /// says it too, as it follows that ([`Summary::follow`]): of files that
    /// nobody read all of now it's as it was, of the others it's left
    /// unsaid, and what's gone from `code` is no longer to decide.
    pub(super) fn keep_of(&mut self, earlier: &Self, code: &mut Code) {
        let covered: HashSet<&str> = self.covered.iter().map(String::as_str).collect();
        let said: HashSet<&str> = (self.raised().unwrap_or_default().iter())
            .map(|of| of.id.as_str())
            .collect();
        let (mut left, mut unsaid, mut gone) = (Vec::new(), Vec::new(), Vec::new());
        for (was, unsaid_before) in earlier.all().filter(|(of, _)| !said.contains(&*of.id)) {
            if code.settle(was).is_none() {
                gone.push(was.clone());
            } else if unsaid_before || covered.contains(was.file()) {
                unsaid.push(was.clone());
            } else {
                left.push(was.clone());
            }
        }
        if !left.is_empty() {
            self.decisions.get_or_insert_default().extend(left);
        }
        (self.unsaid, self.gone) = (unsaid, gone);
    }

    /// What an earlier run raised whose code was gone as this one read.
    pub(super) fn gone(&self) -> &[Raised] {
        &self.gone
    }

    /// Forgets what's left unsaid that `is` so, of its code as it's in
    /// `code`.
    pub(super) fn forget(&mut self, code: &mut Code, is: impl Fn(&Decision) -> bool) {
        (self.unsaid).retain(|of| !code.settle(of).is_some_and(|of| is(&of)));
    }

    /// The files that need no reading again while what changes in them has
    /// this hash: an agent of this user's read them, and said what there is
    /// to decide.
    pub(super) fn known(&self) -> HashMap<&str, u64> {
        let known = self.ours && self.decisions.is_some();
        let covered = self.covered.iter().filter(|_| known);
        covered
            .filter_map(|path| Some((path.as_str(), *self.files.get(path)?)))
            .collect()
    }

    /// What of the change nobody read, and why, a few words each.
    pub(super) fn gaps(&self) -> &[String] {
        &self.gaps
    }

    /// What it says of `part`, of the diff as it is now. A part that wasn't
    /// there when it was written has no words.
    pub(crate) fn part(&self, part: &overview::Part) -> Option<&Words> {
        self.parts.get(&part.name)
    }
}

/// Those of the files `to_read` that aren't `opened`, when that's known.
fn unread(to_read: &[String], opened: Option<&[String]>) -> Option<Arc<Vec<String>>> {
    let opened: HashSet<&String> = opened?.iter().collect();
    let left = to_read.iter().filter(|path| !opened.contains(path));
    Some(Arc::new(left.cloned().collect()))
}

/// By path, a hash of the changes of each file that `entries` are of.
fn hashes<'a>(entries: impl IntoIterator<Item = &'a Entry>) -> HashMap<String, u64> {
    (entries.into_iter())
        .map(|entry| (entry.path.to_str_lossy().into_owned(), entry.file))
        .collect()
}

/// [`answer::text`] on one line.
pub(super) fn line(value: &Value, key: &str, most: usize) -> Option<String> {
    let text = answer::text(value, key, most)?;
    Some(text.split_whitespace().collect::<Vec<_>>().join(" "))
}

impl Kept for Summary {
    const FILE: &str = "dffy/summaries.json";

    fn fields(&self) -> Vec<(&'static str, Value)> {
        let parts = self.parts.iter().map(|(part, words)| {
            kept::object(vec![
                ("part", part.as_deref().map_or(Value::Null, kept::string)),
                ("name", kept::string(&words.name)),
                ("does", kept::string(&words.does)),
            ])
        });
        let files = self.files.iter().map(|(path, hash)| {
            kept::object(vec![
                ("path", kept::string(path)),
                ("hash", kept::hash(*hash)),
            ])
        });
        let list = |paths: &[String]| {
            let paths = paths.iter().map(|path| kept::string(path));
            Value::Array(paths.collect())
        };
        let mut fields = kept::answered(&self.agent, self.mark.as_deref(), &self.at, &self.dropped);
        fields.extend([
            ("summary", kept::string(&self.text)),
            ("parts", Value::Array(parts.collect())),
            ("files", Value::Array(files.collect())),
        ]);
        let raised = |of: &[Raised]| Value::Array(of.iter().map(Raised::value).collect());
        if let Some(decisions) = &self.decisions {
            fields.push(("decisions", raised(decisions)));
        }
        if !self.withdrawn.is_empty() {
            let withdrawn = self.withdrawn.iter().map(|(stake, says)| {
                kept::object(vec![
                    ("stake", kept::string(stake)),
                    ("says", kept::string(says)),
                ])
            });
            fields.push(("withdrawn", Value::Array(withdrawn.collect())));
        }
        fields.push(("unsaid", raised(&self.unsaid)));
        fields.push(("gone", raised(&self.gone)));
        fields.push(("gaps", list(&self.gaps)));
        fields.push(("covered", list(&self.covered)));
        fields.push(("partial", Value::Bool(self.partial)));
        fields.extend(self.reads.map(|reads| ("reads", review::number(reads))));
        fields.push(("lost", review::number(self.lost)));
        fields.push(("code", list(&self.to_read)));
        fields.push(("left_out", list(&self.left_out)));
        fields.extend(self.took.map(|took| ("took", took.value())));
        fields.extend(
            self.opened
                .as_deref()
                .map(|opened| ("opened", list(opened))),
        );
        fields.extend(self.given.as_deref().map(|given| ("given", list(given))));
        fields.extend(self.seen.as_deref().map(|seen| ("seen", list(seen))));
        fields
    }

    fn decode(value: &Value) -> Option<Self> {
        let parts = kept::list(value, "parts", |part| {
            let words = Words {
                name: kept::text(part, "name")?,
                does: kept::text(part, "does")?,
            };
            Some((kept::text(part, "part"), words))
        })?;
        let files = kept::list(value, "files", |file| {
            Some((kept::text(file, "path")?, kept::read_hash(file)?))
        })?;
        let paths = |key| kept::list(value, key, |path| path.as_str().map(str::to_owned));
        // Without that, some files that are to be read aren't among them.
        let left_out = paths("left_out");
        let whole = |of: Option<Vec<String>>| of.filter(|_| left_out.is_some());
        let to_read = paths("code").unwrap_or_default();
        let opened = whole(paths("opened"));
        Some(Self {
            agent: kept::text(value, "agent")?,
            mark: kept::text(value, "mark"),
            at: kept::text(value, "at")?,
            dropped: (kept::dropped(value)?.into_iter())
                .filter(|said| !is_uncounted(said))
                .collect(),
            withdrawn: kept::list(value, "withdrawn", |of| {
                Some((kept::text(of, "stake")?, kept::text(of, "says")?))
            })
            .unwrap_or_default(),
            took: value.get("took").and_then(Took::decode),
            ours: false,
            partial: value.get("partial") == Some(&Value::Bool(true)),
            reads: value.get("reads").and_then(Value::as_usize),
            text: kept::text(value, "summary")?,
            parts: parts.into_iter().collect(),
            files: files.into_iter().collect(),
            // One that wasn't asked for decisions has none of these.
            decisions: kept::list(value, "decisions", Raised::decode),
            unsaid: kept::list(value, "unsaid", Raised::decode).unwrap_or_default(),
            gone: kept::list(value, "gone", Raised::decode).unwrap_or_default(),
            lost: value.get("lost").and_then(Value::as_usize).unwrap_or(0),
            gaps: paths("gaps").unwrap_or_default(),
            covered: whole(paths("covered")).unwrap_or_default(),
            unread: unread(&to_read, opened.as_deref()),
            given: paths("given"),
            seen: paths("seen"),
            to_read,
            opened,
            left_out: left_out.unwrap_or_default(),
        })
    }
}
