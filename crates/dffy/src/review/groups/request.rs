//! What a run needs of its diff before an agent is asked about it: the files
//! read on several threads, where the agent runs and what the change's
//! authors say of it. What it's asked is [`summary::request`]'s.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc};

use dffy_core::bstr::ByteSlice as _;
use dffy_core::diff::{Line, LineKind, Options};
use dffy_core::git::{FileChange, FileDiff, Repo, Revisions};
use dffy_core::outline::Group;

use super::decisions::Check;
use super::is_range;
use super::summary::pages::Paging;
use super::summary::request::{Given, Review};
use super::summary::{self, Described, Summary};
use super::walkthrough::Shown;
use crate::copy::ChangeCopy;
use crate::plugin::agent::{Cwd, Ends};
use crate::review::model::text::one_line;
use crate::review::prompt::indented;

/// The most of a prompt the description is, and the most the commit
/// messages are.
pub(super) const MAX_CLAIM_BYTES: usize = 8 << 10;

/// The files whose text is held, in bytes of it: those past it are left
/// out, so a diff of any size takes bounded memory.
pub(super) const MAX_HELD_BYTES: usize = 64 << 20;

/// The most threads that read the files.
const MAX_THREADS: usize = 8;

/// What's said of a file that may hold secrets, of which a prompt has the
/// path and no more.
pub(super) const KEPT_SECRET: &str = ", as it may hold secrets: don't open it";

/// Why a run that was stopped has nothing.
pub(super) const STOPPED: &str = "stopped";

/// The diff to read.
pub(crate) struct Diff {
    /// Its files, as the frontend lists them.
    pub changes: Vec<FileChange>,
    pub options: Options,
    pub revisions: Revisions,
    /// `-R`.
    pub reverse: bool,
}

/// A run that's to read its diff.
pub(crate) struct Reading {
    /// Set once the run isn't wanted.
    stop: Arc<AtomicBool>,
    /// What the review's authors say of it.
    description: Option<String>,
    /// What the checks say and what was asked for ([`Reading::with`]).
    checks: Vec<Check>,
    asked: String,
    /// What was made of the diff before.
    earlier: Option<Arc<Summary>>,
    /// What its agents are to write pages with.
    paging: Option<Paging>,
    /// The review that the diff is.
    review: Option<Shown>,
    /// It's to be reviewed, and not read for what to decide.
    reviews: Option<Review>,
}

/// A run's diff, read.
pub(crate) struct Prepared {
    /// What each share's readers are asked, one for each time it's read.
    pub(super) prompts: Vec<Vec<String>>,
    /// What each of them ends with.
    pub(super) ends: Ends,
    pub(super) cwd: Cwd,
    /// The copy that the agents run in instead.
    pub(super) copy: Option<ChangeCopy>,
    /// A directory beside the working tree that they read too.
    pub(super) beside: Option<PathBuf>,
    /// What the answers are taken by.
    pub(super) described: Box<Described>,
}

impl Reading {
    pub(super) fn new(
        stop: Arc<AtomicBool>,
        description: Option<String>,
        paging: Option<Paging>,
    ) -> Self {
        Self {
            stop,
            description,
            checks: Vec::new(),
            asked: String::new(),
            earlier: None,
            paging,
            review: None,
            reviews: None,
        }
    }

    /// To review the diff as this asks.
    pub(super) fn reviewing(self, reviews: Review) -> Self {
        Self {
            reviews: Some(reviews),
            ..self
        }
    }

    /// With what was made of the diff `earlier`: of that, what's still so
    /// isn't read again.
    pub(super) fn after(self, earlier: Option<Arc<Summary>>) -> Self {
        Self { earlier, ..self }
    }

    /// With what the `checks` say now, what was `asked` of the change's
    /// authors, in the words of whoever did, and the `review` it is.
    pub(crate) fn with(
        self,
        checks: Vec<Check>,
        asked: Option<String>,
        review: Option<Shown>,
    ) -> Self {
        Self {
            checks,
            asked: asked.unwrap_or_default(),
            review,
            ..self
        }
    }

    /// Reads `diff` of `repo`, on several threads, and makes the prompts:
    /// work for a thread of its own. Fails once the run was stopped, for a
    /// diff without anything to read, and for one that the agent is to read
    /// itself and can't.
    pub(crate) fn prepare(self, repo: &Repo, diff: Diff) -> Result<Prepared, String> {
        let repo = repo.without_object_cache();
        let paging = (self.paging)
            .map(|paging| paging.at(&repo, (&diff.revisions, diff.reverse), self.review.as_ref()));
        let given = Given {
            claims: Claims {
                description: self.description.as_deref().unwrap_or_default(),
                commits: &commits(&repo, &diff.revisions),
            },
            asked: &self.asked,
            checks: &self.checks,
            review: self.reviews.as_ref(),
            ..Given::default()
        };
        // Pages of what changed since alone would be taken for the whole
        // change's.
        let unpaged = paging.as_ref().is_some_and(Paging::is_first);
        let earlier = self.earlier.as_ref().filter(|_| !unpaged);
        let mut prepared = summary::request::prepare(
            &repo,
            diff,
            (&given, earlier, paging.is_some()),
            &self.stop,
        )?;
        prepared.described.paging = paging;
        Ok(prepared)
    }
}

/// Gives `take` what `read` makes of each of `changes`, in order, read on
/// several threads; `None` once `stop` is set.
pub(super) fn each<T: Send>(
    repo: &Repo,
    changes: Vec<FileChange>,
    stop: &AtomicBool,
    read: impl Fn(&Repo, FileChange) -> T + Sync,
    mut take: impl FnMut(T),
) -> Option<()> {
    // The rest are left to the viewer, which goes on meanwhile.
    let cores = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    let threads = (cores / 2).clamp(1, MAX_THREADS);
    let (give, jobs) = mpsc::channel::<(usize, FileChange)>();
    let (jobs, read) = (&Mutex::new(jobs), &read);
    let (done, ended) = mpsc::channel();
    std::thread::scope(|scope| {
        for _ in 0..threads {
            let (repo, done) = (repo.clone(), done.clone());
            scope.spawn(move || {
                loop {
                    let job = jobs.lock().unwrap_or_else(PoisonError::into_inner).recv();
                    let Ok((i, change)) = job else { break };
                    // Each job has an end, which is waited for.
                    let file = going(stop).map(|()| read(&repo, change));
                    if done.send((i, file)).is_err() {
                        break;
                    }
                }
            });
        }
        drop(done);
        // Dropped as this ends, which ends the threads.
        let (give, count) = (give, changes.len());
        let mut changes = changes.into_iter().enumerate();
        // Few are ahead of the next in order, as each holds its text.
        for job in changes.by_ref().take(4 * threads) {
            give.send(job).ok()?;
        }
        let mut early = HashMap::new();
        let mut next = 0;
        while next < count {
            let (i, file) = ended.recv().ok()?;
            going(stop)?;
            early.insert(i, file?);
            while let Some(file) = early.remove(&next) {
                take(file);
                next += 1;
                if let Some(job) = changes.next() {
                    give.send(job).ok()?;
                }
            }
        }
        Some(())
    })
}

/// `None` once `stop` is set.
pub(super) fn going(stop: &AtomicBool) -> Option<()> {
    (!stop.load(Ordering::Relaxed)).then_some(())
}

/// The messages of the commits between the sides of the diff of
/// `revisions`, the newest first; none for what isn't committed, or when
/// git can't say.
fn commits(repo: &Repo, revisions: &Revisions) -> Vec<String> {
    let (Some(range), Some(dir)) = (
        commit_range(&revisions.revs),
        repo.workdir().or_else(|| repo.git_dir()),
    ) else {
        return Vec::new();
    };
    let ran = Command::new("git")
        .args(["log", "-z", "--format=%B", "--no-merges", "--max-count=100"])
        .args(["--no-color", "--no-show-signature", "--end-of-options"])
        .args([&range, "--"])
        .current_dir(dir)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    let Some(out) = ran.ok().filter(|out| out.status.success()) else {
        return Vec::new();
    };
    (out.stdout.split(|&b| b == 0))
        .map(|message| String::from_utf8_lossy(message).trim().to_owned())
        .filter(|message| !message.is_empty())
        .collect()
}

/// The commits of a diff of `revs`, as `git log` names them.
fn commit_range(revs: &[String]) -> Option<String> {
    match revs {
        [] => None,
        [rev] => Some(match rev.split_once("...") {
            // To `git log`, `a...b` is also what only `a` has.
            Some((from, to)) => format!("{from}..{to}"),
            None if is_range(revs) => rev.clone(),
            None => format!("{rev}..HEAD"),
        }),
        [from, to, ..] => Some(format!("{from}..{to}")),
    }
}

/// The order files are read in, by what they're for.
pub(super) fn rank(group: Group) -> usize {
    match group {
        Group::Code => 0,
        Group::Tests => 1,
        Group::Docs => 2,
        Group::Other => 3,
    }
}

/// What the authors of a change say of it.
#[derive(Clone, Copy, Default)]
pub(super) struct Claims<'a> {
    /// The review's, empty without one.
    pub description: &'a str,
    /// The commits' messages, the newest first.
    pub commits: &'a [String],
}

impl Claims<'_> {
    pub(super) fn write(&self, out: &mut String) {
        if !self.description.trim().is_empty() {
            out.push_str("The review's description:\n\n");
            claim(out, self.description, MAX_CLAIM_BYTES);
        }
        // The newest that fit, at least the one; then in the order they
        // were made.
        let mut left = MAX_CLAIM_BYTES;
        let fit = (self.commits.iter())
            .take_while(|message| {
                let fits = left == MAX_CLAIM_BYTES || message.len() <= left;
                left = left.saturating_sub(message.len().max(1));
                fits
            })
            .count();
        if fit == 0 {
            return;
        }
        out.push_str("The commits' messages, the oldest first:\n\n");
        if fit < self.commits.len() {
            let _ = write!(out, "[… {} left out]\n\n", self.commits.len() - fit);
        }
        for message in self.commits[..fit].iter().rev() {
            out.push_str("commit:\n");
            claim(out, message, MAX_CLAIM_BYTES);
        }
    }
}

/// `text` indented, cut at `most` bytes.
pub(super) fn claim(out: &mut String, text: &str, most: usize) {
    let text = text.trim();
    let mut end = text.len().min(most);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    indented(out, text[..end].trim_end());
    if end < text.len() {
        out.push_str("  [… cut]\n\n");
    }
}

/// `+ 12 let sum = x + y;`.
pub(super) fn code_line(out: &mut String, diff: &FileDiff, line: &Line, width: usize) {
    let (sign, at, text) = match line.kind {
        LineKind::Context => (' ', line.new, diff.new.line(line.new)),
        LineKind::Added => ('+', line.new, diff.new.line(line.new)),
        LineKind::Removed => ('-', line.old, diff.old.line(line.old)),
    };
    let text = text.to_str_lossy();
    let text = one_line(text.trim_end_matches(['\n', '\r']));
    let _ = writeln!(out, "{sign}{:>width$} {text}", at + 1);
}
