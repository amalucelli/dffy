//! Decisions: what a person must settle before a diff goes in, at most
//! [`MOST`], each with the code that proves it. Only an agent that read the
//! change raises one ([`raised`]): what dffy can tell from the code by itself
//! doesn't say what's at stake. What the user did about each is kept
//! ([`marks`]), and holds while the code it's of is as it was ([`settle`]),
//! but for a fix that was handed over, which is to change that.
//! Whether the change can go in is dffy's to say, from what's left and the
//! checks, and never the agent's ([`Headline`]).
//!
//! The page calls these, in order:
//!
//! 1. As it opens, and whenever the list is read again, on a thread of its
//!    own: [`super::Subject::kept_summary`] and
//!    [`super::Subject::kept_marks`]. What they give goes to
//!    [`super::Grouping::show_summary`] and
//!    [`super::Grouping::show_marks`].
//! 2. Once every file is read, and after any of them changes, on a worker:
//!    [`Facts::of`], which is sure without an agent, and [`Settled::read`]
//!    with the [`super::Summary`] there is.
//! 3. Whenever something it shows changed: [`super::Grouping::sheet`], which
//!    is all there is to show, the decisions with their code as it is now.
//! 4. On the key that asks an agent, [`Reads::of`] for what to say before one
//!    is asked for, then [`super::Grouping::summarize`] and the rest of a
//!    run's steps ([`super`]), with [`super::Grouping::take_asks`] after
//!    each, as several may read it.
//! 5. On a decision's key: [`super::Grouping::accept`],
//!    [`super::Grouping::fix`], [`super::Grouping::ask_author`],
//!    [`super::Grouping::suggest_fix`], or, which decide nothing,
//!    [`super::Grouping::note`] and [`super::Grouping::ask_agent`]. Each
//!    gives a [`Deciding`] to do on another thread ([`Deciding::keep`]),
//!    unless one is being done. What came of it goes to
//!    [`super::Grouping::decided`], which gives the next one, and the thread
//!    for an agent to write a change in or answer a question in.
//!    Once that thread reached a session or an agent,
//!    [`super::Grouping::sent`], which is kept the same way.
//!    For a decision that's [`State::Fixing`] or [`State::Asked`] already,
//!    the page goes to its thread, or hands that over again.
//! 6. As it ends: [`super::Grouping::take_deciding`], to keep what isn't yet.
//!
//! The words are the agent's, plain text that may hold anything, so whoever
//! draws them escapes them: those of [`Sheet::notes`] too, which may have
//! what a plugin said.

mod checks;
mod kind;
pub(super) mod marks;
pub(super) mod raised;
pub(super) mod settle;

use std::collections::HashSet;
use std::fmt::Write as _;
use std::ops::Range;
use std::sync::Arc;

use dffy_core::annotation::Anchor;
use dffy_core::bstr::{BString, ByteSlice as _};
use dffy_core::document::Side;
use dffy_core::outline::Group;
use dffy_core::overview::{self, Overview, Size, Touch};

pub(crate) use self::checks::{Came, Check, doubts};
pub(crate) use self::kind::{Found, Kind, LeftOf, listed};
pub(crate) use self::marks::{Deciding, Done, Marks};
pub(crate) use self::settle::{Basis, Settled};
use super::findings::Others;
use super::rounds::unresolved;
use super::summary::{Summary, split};
use super::took::Took;
use super::{Grouping, Subject};
use crate::render::thousands;
use crate::review::finding::Outcome;
use crate::review::model::Comments;
use crate::review::session::plural;

/// How many there are at most.
pub(super) const MOST: usize = 7;

/// Something that a person must settle before the change goes in, or may.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Decision {
    pub kind: Kind,
    /// The same for as long as it's the same decision, whatever run raised
    /// it.
    pub id: String,
    /// What's at stake, in one or two words: `customer data`, `database`.
    pub stake: String,
    /// What happens, in a line.
    pub says: String,
    /// What goes wrong if it's wrong.
    pub wrong: Option<String>,
    /// Where its code is now: one or more, the one that's shown first first.
    pub proof: Vec<Proof>,
    pub needs: Needs,
    /// Whether it can be undone once it's out; `None` when its agent didn't
    /// say.
    pub undo: Option<bool>,
    /// The agent that raised it.
    pub agent: String,
    /// Its code isn't as it was when it was raised.
    pub changed: bool,
    /// The agent read its code again and didn't raise it.
    pub unsaid: bool,
    /// When it was last raised, in RFC 3339; empty where that isn't known.
    at: String,
    pub state: State,
    /// What the agent that had it to fix said came of it.
    pub came: Option<Outcome>,
    /// When that agent answered, in RFC 3339; empty while it didn't.
    answered: String,
    /// It was raised again after that, and is open again.
    pub again: bool,
    /// What it said when the user decided it, if that was something else:
    /// it's open again.
    pub before: Option<String>,
    /// What the user wrote on it: their comment while it's open, else what
    /// its thread says of theirs.
    pub yours: Option<Yours>,
    /// The user's last question to their agent on it, while its thread is
    /// open.
    pub to_agent: Option<Yours>,
    /// Which of its run's two reads raised it.
    pub reads: Agreement,
    /// What else was raised in other words that shows as it, by what's at
    /// stake and what it says.
    pub merged: Vec<(String, String)>,
    /// Of its code now, and of what it says: what the user decides is of
    /// both.
    digest: u64,
    words: u64,
    /// What to ask the change's author, in the agent's words.
    question: Option<String>,
    /// How its agent ran, as its replies are labeled.
    mark: Option<String>,
}

/// Lines that show what a decision says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Proof {
    /// The file's on that side.
    pub path: BString,
    pub side: Side,
    /// 0-based, one or more: where they were, of those that are `gone`.
    pub lines: Range<usize>,
    /// What to see there, in a line.
    pub note: Option<String>,
    /// The lines, as they say now, or as they said.
    pub code: Anchor,
    /// They were removed, or can't be found any more.
    pub gone: bool,
}

/// What a run's two reads say of a decision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Agreement {
    /// Its run had one read, before a change was read twice.
    Unknown,
    Both,
    /// One raised it, and the other didn't.
    One,
    /// The other read said this of the same code, which is the opposite.
    Disagree(String),
}

impl Agreement {
    pub(super) fn of(agreed: &raised::Agreed) -> Self {
        match &agreed.against {
            Some(says) => Self::Disagree(says.clone()),
            None if agreed.is_both() => Self::Both,
            None if agreed.is_one() => Self::One,
            None => Self::Unknown,
        }
    }
}

/// What a decision takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Needs {
    /// A fix: it's wrong as it is.
    Fix,
    /// An answer that only a person has.
    You,
}

/// What the user did about a decision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum State {
    Open,
    Accepted,
    /// It's to be fixed, as the thread with this first comment says, and
    /// was handed over to be, unless `None`.
    Fixing(String, Option<Sent>),
    /// Its author is asked, by the comment with this id.
    Asked(String),
    /// There's nothing to do about it.
    Done,
}

/// What the user wrote on a decision, in a thread on its code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Yours {
    pub kind: Wrote,
    /// Its thread's first comment.
    pub root: String,
    /// The comment with the user's words, which an edit changes; `None` of
    /// a fix of the agent's words alone.
    pub id: Option<String>,
    pub text: String,
    /// Of a comment, what they said in its thread before.
    pub earlier: Vec<String>,
    /// On the review's host: its text is the host's now, and more of the
    /// user's is a reply.
    pub posted: bool,
    /// Its thread is resolved.
    pub resolved: bool,
    /// Of a fix that was handed over, the user's follow-ups in it since,
    /// by id, which wait to be handed over too.
    pub waiting: Vec<String>,
}

/// What the user wrote on a decision is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Wrote {
    /// A comment of theirs, kept local, that decides nothing.
    Comment,
    /// What to fix, for their agent.
    Fix,
    /// A question to the review's author, in a draft of theirs.
    Ask,
    /// A draft of theirs that an agent writes the change for.
    Suggest,
    /// A question to their agent, which answers in its thread.
    Question,
}

/// Whom the thread of a fix was handed to, and when.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Sent {
    /// A session's or an agent's name, as dffy shows it.
    pub to: String,
    /// RFC 3339, in the offset of the machine that sent it.
    pub at: String,
}

/// Whether the change can go in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Headline {
    /// No agent read it and said what there is to decide, so nothing is
    /// known of that.
    NotRead,
    /// Not while this many decisions are left.
    Hold(usize),
    /// Not while checks fail, as these words say: `lint failed`.
    Failing(String),
    /// An agent read every file that changed, but for [`Sheet::left_out`],
    /// nothing is left to decide or to wait for, and the checks pass. It's
    /// the one a person may act on without looking.
    Ready,
    /// Nothing is left to decide, and dffy can't say that it's ready, for
    /// this reason.
    YourCall(String),
}

/// Whose words the decisions are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct By {
    pub agent: String,
    /// How it ran, as its replies are labeled.
    pub mark: Option<String>,
    /// When it answered, RFC 3339.
    pub at: String,
    /// What that took.
    pub took: Option<Took>,
    /// How many of its reads said all they would; `None` when that wasn't
    /// counted.
    pub reads: Option<usize>,
}

/// How many of the files it was to read an agent was sent whole, or dffy saw
/// it open. It may have opened more.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Read {
    /// Either.
    pub opened: usize,
    pub of: usize,
    /// How many it had whole in a prompt, and how many more dffy saw it
    /// open; `None` of an answer kept before they were counted apart.
    pub apart: Option<[usize; 2]>,
}

impl Read {
    /// `146 files in the prompt · 31 more opened`, and how many were
    /// neither, `2 not read`: a file in a prompt isn't said to be read.
    pub(crate) fn words(self) -> String {
        if self.opened == 0 {
            return format!("{} not read", files(self.of));
        }
        let mut out = self.parts(" · ");
        if self.opened < self.of {
            let _ = write!(out, " · {} not read", thousands(self.of - self.opened));
        }
        out
    }

    /// [`Read::so_far`] for a status bar: `12 in the prompt, 3 more opened,
    /// of 95`.
    pub(crate) fn brief(self) -> String {
        format!("{}, of {}", self.parts(", "), thousands(self.of))
    }

    /// While agents read: `12 files in the prompt · 3 more opened, of 95`.
    pub(crate) fn so_far(self) -> String {
        format!("{}, of {}", self.parts(" · "), thousands(self.of))
    }

    /// How many were in the prompt and how many more opened, `between`
    /// them.
    fn parts(self, between: &str) -> String {
        match self.apart {
            None => format!("{} in the prompt or opened", files(self.opened)),
            Some([0, opened]) => format!("{} opened", files(opened)),
            Some([given, 0]) => format!("{} in the prompt", files(given)),
            Some([given, opened]) => {
                let opened = thousands(opened);
                format!(
                    "{} in the prompt{between}{opened} more opened",
                    files(given)
                )
            }
        }
    }
}

/// `1 file`, `12 files`.
fn files(n: usize) -> String {
    format!("{} file{}", thousands(n), if n == 1 { "" } else { "s" })
}

impl Sheet {
    /// `2 decisions merged into others`, when any are.
    pub(crate) fn merged_words(&self) -> Option<String> {
        let into = if self.merged == 1 {
            "another"
        } else {
            "others"
        };
        let words = format!("{} merged into {into}", plural(self.merged, "decision"));
        (self.merged > 0).then_some(words)
    }

    /// `1 decision withdrawn by claude`, when its agent took any back.
    pub(crate) fn withdrawn_words(&self) -> Option<String> {
        let by = self.by.as_ref()?;
        let n = self.withdrawn.len();
        (n > 0).then(|| format!("{} withdrawn by {}", plural(n, "decision"), by.agent))
    }
}

/// What to do once nothing is left to decide.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Next {
    /// Something is left.
    Decide,
    /// Have an agent do the fixes in the threads with these first comments.
    SendFixes(Vec<String>),
    /// Post the review, with the questions to its author if there are any.
    PostReview,
    Commit,
    /// The change is in already, or isn't the user's to put in.
    Nothing,
}

/// All that's shown of what's to decide on a diff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Sheet {
    pub headline: Headline,
    /// What the change is, in a sentence, and at most two more on it; `None`
    /// until an agent said.
    pub sentence: Option<String>,
    pub more: Option<String>,
    /// Those left first, then the others; the ones with most at stake first
    /// of each. After the decisions is what was asked for and what was
    /// found, so too ([`Sheet::sort`]).
    pub decisions: Vec<Decision>,
    /// Those that no longer apply, as their code is gone from the change,
    /// as they were raised, the newest first: once each, however many runs
    /// raised one, by its title or its places. Nothing is decided of them,
    /// and they hold nothing back.
    pub gone: Vec<Decision>,
    /// How many are left that keep the change from going in.
    pub left: usize,
    /// An agent said what there is to decide, which may be nothing.
    pub said: bool,
    /// The agent said only some of it: it reads still, or it ended early.
    pub partial: bool,
    /// Who said all this; `None` before an agent did.
    pub by: Option<By>,
    /// `None` when it isn't known which files it read.
    pub read: Option<Read>,
    /// The files it wasn't sent and dffy didn't see it open, by path.
    pub unread: Arc<Vec<String>>,
    /// What else changed that it wasn't to read: `2 docs`.
    pub left_out: Vec<String>,
    /// How many files changed since the agent answered; `None` until that's
    /// known.
    pub since: Option<usize>,
    /// A few words each: what of the answer isn't used.
    pub notes: Vec<String>,
    /// How many more it raised, which can't be shown.
    pub lost: usize,
    /// How many were raised again in other words and show with one of
    /// `decisions`, as each of those lists them.
    pub merged: usize,
    /// What the agent raised and took back as it read on, by what's at
    /// stake and what it said.
    pub withdrawn: Vec<(String, String)>,
    pub next: Next,
    /// The threads of the fixes not handed over yet, by their first
    /// comments, of those that aren't resolved.
    pub to_send: Vec<String>,
}

/// What the page knows besides the decisions.
#[derive(Clone, Copy, Default)]
pub(crate) struct Around<'a> {
    /// What [`Settled::read`] said last, `None` until it did. One of another
    /// answer counts for nothing.
    pub settled: Option<&'a Settled>,
    /// What every check of the review's CI says.
    pub checks: &'a [Check],
    /// What else keeps it from being ready, a few words each: what its host
    /// says of it.
    pub held: &'a [String],
    /// Where the threads of those that are fixed and asked about are, and of
    /// what was found.
    pub comments: Option<&'a Comments>,
    /// What else there is to settle.
    pub others: Option<&'a Others>,
    /// The user's comments on the review's host that aren't resolved, by
    /// their threads' first comments. They keep it from being ready, and
    /// don't hold it: only the user knows which of them it has to wait for.
    pub open: &'a [String],
    /// The change isn't committed yet.
    pub uncommitted: bool,
}

/// What an agent would read of a change, to say before one is asked to.
/// Which agent is [`crate::review::ask::Asking::default_agent`]'s to say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Reads {
    /// Those sent to the agent: all but the credential files.
    pub files: usize,
    /// The files a tool keeps credentials in by its name for them, which
    /// aren't sent. Those found holding a key are known only as a run
    /// starts, and aren't sent either.
    pub credentials: usize,
    /// How many read it side by side, at most: what one read before and
    /// stayed as it was takes none.
    pub readers: usize,
    /// The lines that change in what's to read.
    pub lines: usize,
}

impl Reads {
    pub(crate) fn of(files: &[overview::File]) -> Self {
        let read = || files.iter().filter(|file| is_read(file));
        let lines = read().map(split::lines).sum();
        let credentials = (files.iter())
            .filter(|file| overview::keeps_secrets(file.path.as_bstr(), None))
            .count();
        Self {
            files: files.len() - credentials,
            credentials,
            readers: split::readers(lines, read().count()),
            lines,
        }
    }

    /// Whether it's more than one run reads, and so read in pieces.
    pub(crate) fn is_pieced(self) -> bool {
        self.lines > split::MOST_LINES
    }

    /// How many agents that takes at most: each reader twice, as a change is
    /// read twice, and another that puts what they raise in order.
    pub(crate) fn agents(self) -> usize {
        2 * self.readers + 1
    }

    /// What's said of the credential files, when there are any: `, apart
    /// from 2 credential files` where the agent reads a copy, which hasn't
    /// them, and else, in the working tree, which has, `, asked not to open
    /// 2 credential files`.
    pub(crate) fn apart(self, copied: bool) -> String {
        let files = plural(self.credentials, "credential file");
        match self.credentials {
            0 => String::new(),
            _ if copied => format!(", apart from {files}"),
            _ => format!(", asked not to open {files}"),
        }
    }
}

/// What a file of a change is that an agent isn't to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum LeftOut {
    Doc,
    Lock,
    Binary,
    /// It may hold secrets.
    Credentials,
}

impl LeftOut {
    const ALL: [(Self, &str); 4] = [
        (Self::Doc, "doc"),
        (Self::Lock, "lock file"),
        (Self::Binary, "binary file"),
        (Self::Credentials, "credential file"),
    ];

    /// What one is called.
    pub(super) fn name(self) -> &'static str {
        let mut all = Self::ALL.into_iter();
        all.find(|(of, _)| *of == self).map_or("", |(_, name)| name)
    }

    pub(super) fn named(name: &str) -> Option<Self> {
        let mut all = Self::ALL.into_iter();
        Some(all.find(|(_, of)| *of == name)?.0)
    }

    /// What `file` is by the extension of its format, or the name its package
    /// manager gives a lock file, if it's one of these. A folder of
    /// documentation may have anything in it, and a file named as a README
    /// is often, without an extension, anything else.
    pub(super) fn of(file: &overview::File) -> Option<Self> {
        const DOCS: [&str; 6] = ["md", "markdown", "rst", "adoc", "asciidoc", "org"];
        let path = file.path.to_str_lossy();
        let name = path.rsplit('/').next().unwrap_or(&path);
        let extension = name.rsplit_once('.').map(|(_, extension)| extension);
        let doc = extension.is_some_and(|of| DOCS.contains(&&*of.to_lowercase()));
        if overview::is_lock(file.path.as_bstr()) {
            Some(Self::Lock)
        } else {
            (doc && file.group == Group::Docs).then_some(Self::Doc)
        }
    }

    /// `2 docs, 1 lock file`, as a list, of those there are.
    pub(super) fn words(all: &[Self]) -> Vec<String> {
        let each =
            Self::ALL.map(|(what, name)| (all.iter().filter(|of| **of == what).count(), name));
        let some = each.into_iter().filter(|(n, _)| *n > 0);
        some.map(|(n, name)| plural(n, name)).collect()
    }
}

/// Whether an agent is to read all of `file`, as far as its name tells.
pub(super) fn is_read(file: &overview::File) -> bool {
    LeftOut::of(file).is_none()
}

impl Grouping {
    /// All that's shown of what's to decide on the diff shown.
    pub(crate) fn sheet(&self, around: &Around) -> Sheet {
        let summary = self.summary().map(|summary| &**summary);
        let review = self.shown().is_some_and(Subject::is_review);
        sheet(summary, self.marks(), (self.is_reading(), review), around)
    }
}

/// All that's shown of what's to decide on a diff that `summary` says
/// what's to decide of, the user having done `marks` about it, while it's
/// `reading` or not and of a `review` or not.
pub(super) fn sheet(
    summary: Option<&Summary>,
    marks: &Marks,
    (reading, review): (bool, bool),
    around: &Around,
) -> Sheet {
    let raised = summary.and_then(Summary::raised);
    // What's settled of another answer says nothing of this one.
    let settled = (around.settled).filter(|settled| settled.is_of(summary));
    let mut decisions = match (settled, summary.filter(|_| raised.is_some())) {
        (Some(settled), _) => settled.decisions.clone(),
        (None, Some(summary)) => summary.all().map(settle::as_raised).collect(),
        (None, None) => Vec::new(),
    };
    let others = around.others.iter().flat_map(|others| &others.raised);
    decisions.extend(others.filter_map(|of| settle::other(of, around.settled)));
    for decision in &mut decisions {
        (decision.state, decision.before) = marks.state(decision, around.comments);
        if let Some(comments) = around.comments {
            decision.hear_of_fix(comments);
        }
        decision.yours = marks.yours(decision, around.comments);
        decision.to_agent = marks.question(decision, around.comments);
    }
    // What was accepted, and isn't raised any more, is done with. What an agent
    // says it fixed stays: it's for the user to see.
    decisions.retain(|of| !(of.unsaid && of.state == State::Accepted));
    kind::sort(&mut decisions);
    let left = decisions.iter().filter(|of| of.is_left()).count();
    let to_send = unsent(&decisions, around.comments);
    let since = raised.and(settled).map(|settled| settled.files);
    let earlier = summary.map_or(&[][..], Summary::gone).iter();
    let earlier = earlier.map(|raised| settle::as_raised((raised, false)));
    let gone = settled.map_or(&[][..], |settled| &settled.gone).iter();
    let gone = once(gone.cloned().chain(earlier));
    let read = summary.and_then(Summary::read_files);

    let mut why = doubts(around.checks);
    if reading {
        why = vec!["it's being read".to_owned()];
    } else if let Some(summary) = summary {
        why.extend(summary.held_back(since));
    }
    why.extend(around.held.iter().cloned());
    let read_at = summary.map_or("", |summary| &summary.at);
    why.extend(under_way(&decisions, around.comments, read_at));
    let listed = threads(&decisions, around.comments);
    let open = around.open.iter();
    let open = open.filter(|root| !listed.contains(*root)).count();
    why.extend((open > 0).then(|| unresolved(open, "of yours")));
    let notes: Vec<String> = (summary.iter())
        .flat_map(|summary| summary.gaps().iter().chain(&summary.dropped).cloned())
        .collect();
    let (sentence, more) = match summary.filter(|summary| !summary.text.is_empty()) {
        Some(summary) => {
            let (first, rest) = first_sentence(&summary.text);
            let rest = (!rest.is_empty()).then(|| rest.to_owned());
            (Some(first.to_owned()), rest)
        }
        None => (None, None),
    };
    // What was found holds a change that no agent read for decisions too.
    let holds = raised.is_some() || left > 0;
    Sheet {
        headline: headline(holds.then_some(left), around.checks, &why),
        sentence,
        more,
        left,
        said: raised.is_some(),
        partial: summary.is_some_and(Summary::is_partial),
        by: summary.map(|summary| By {
            agent: summary.agent.clone(),
            mark: summary.mark.clone(),
            at: summary.at.clone(),
            took: summary.took,
            reads: summary.reads(),
        }),
        read,
        unread: summary.and_then(Summary::unread).unwrap_or_default(),
        left_out: summary.map_or_else(Vec::new, |summary| summary.left_out.clone()),
        since,
        notes,
        lost: summary.map_or(0, Summary::lost),
        merged: decisions.iter().map(|of| of.merged.len()).sum(),
        withdrawn: summary.map_or_else(Vec::new, |summary| summary.withdrawn.clone()),
        next: if left > 0 {
            Next::Decide
        } else if !to_send.is_empty() {
            Next::SendFixes(to_send.clone())
        } else if review {
            Next::PostReview
        } else if around.uncommitted {
            Next::Commit
        } else {
            Next::Nothing
        },
        decisions,
        gone,
        to_send,
    }
}

/// What the user did about `decisions` that others are still to act on, or
/// that no agent read since it was done, the last time being at `read`:
/// `1 fix isn't in yet`.
fn under_way(decisions: &[Decision], comments: Option<&Comments>, read: &str) -> Vec<String> {
    let count = |is: &dyn Fn(&Decision) -> bool| decisions.iter().filter(|of| is(of)).count();
    let asked =
        count(&|of| matches!(&of.state, State::Asked(root) if !is_answered(root, comments)));
    let mut out = Vec::new();
    for (n, ending) in [
        (count(&Decision::awaits_fix), "in yet"),
        (count(&|of| of.is_fix_unread(read)), "read again yet"),
    ] {
        if n > 0 {
            let s = if n == 1 { " isn't" } else { "es aren't" };
            out.push(format!("{n} fix{s} {ending}"));
        }
    }
    if asked > 0 {
        let s = if asked == 1 { " isn't" } else { "s aren't" };
        out.push(format!("{asked} question{s} answered yet"));
    }
    out
}

/// Of `gone`, the newest first, each but those with the title of one kept
/// before them, whatever its case and spaces, or at all of its places: the
/// runs that raised it before its code changed would list it as often.
fn once(gone: impl Iterator<Item = Decision>) -> Vec<Decision> {
    let (mut titles, mut places) = (HashSet::new(), HashSet::new());
    gone.filter(|of| {
        let words = format!("{} {}", of.stake, of.says).to_lowercase();
        let title = words.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut at: Vec<_> = (of.proof.iter())
            .map(|proof| {
                let lines = (proof.lines.start, proof.lines.end);
                (proof.path.clone(), proof.side.index(), lines)
            })
            .collect();
        at.sort();
        let new = !titles.contains(&title) && !places.contains(&at);
        if new {
            titles.insert(title);
            places.insert(at);
        }
        new
    })
    .collect()
}

/// The threads that `decisions` stand for, by their first comments: those of
/// what keeps the change from being ready itself, so that a thread and what
/// it's about count once. One of anything else is a thread as any.
pub(crate) fn threads(decisions: &[Decision], comments: Option<&Comments>) -> HashSet<String> {
    let mut out = HashSet::new();
    for of in decisions {
        let own = match &of.state {
            State::Asked(root) if !is_answered(root, comments) => Some(root),
            State::Fixing(root, _) if of.is_left() || of.awaits_fix() => Some(root),
            State::Open if of.is_left() => None,
            _ => continue,
        };
        out.extend(of.kind.found().map(|_| of.id.clone()));
        let yours = [&of.yours, &of.to_agent].into_iter().flatten();
        out.extend(yours.map(|yours| &yours.root).chain(own).cloned());
    }
    out
}

/// Whether somebody answered the question that `root` is on the review's
/// host, where an agent's answer here isn't, or it's resolved, as far as
/// that's known.
fn is_answered(root: &str, comments: Option<&Comments>) -> bool {
    let thread = comments.map_or_else(Vec::new, |comments| comments.thread(root));
    let resolved = thread.first().is_some_and(|first| first.resolved);
    let mut replies = thread.iter().skip(1);
    resolved || replies.any(|of| !of.author.is_empty() && of.reference.is_some())
}

/// The threads of `decisions` to fix that aren't handed over or resolved.
fn unsent(decisions: &[Decision], comments: Option<&Comments>) -> Vec<String> {
    let open = |root: &str| {
        let thread = comments.map(|comments| comments.thread(root));
        thread.is_none_or(|thread| thread.first().is_some_and(|first| !first.resolved))
    };
    (decisions.iter())
        .filter_map(|decision| match &decision.state {
            State::Fixing(root, None) if open(root) => Some(root.clone()),
            _ => None,
        })
        .collect()
}

/// Whether a change can go in with this many decisions `left`, `None` when
/// no agent raised any, what the `checks` say, and `why` dffy can't say that
/// it's ready.
fn headline(left: Option<usize>, checks: &[Check], why: &[String]) -> Headline {
    let failing: Vec<&str> = (checks.iter().filter(|check| check.failing()))
        .map(|check| check.name.as_str())
        .collect();
    if !failing.is_empty() {
        return Headline::Failing(format!("{} failed", checks::named(&failing)));
    }
    match left {
        None => Headline::NotRead,
        Some(0) if why.is_empty() => Headline::Ready,
        Some(0) => Headline::YourCall(why.join(", ")),
        Some(left) => Headline::Hold(left),
    }
}

/// What dffy is sure of in a change, whoever read it, besides what the checks
/// say ([`Check`]).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Facts {
    pub size: Size,
    /// The kinds of things it touches that matter however few their lines,
    /// with the files of each.
    pub touches: Vec<(Touch, Vec<BString>)>,
}

impl Facts {
    /// Of `overview`'s change, or of its files `only`.
    pub(crate) fn of(overview: &Overview, only: Option<&HashSet<BString>>) -> Self {
        let files = overview.files();
        let keep = |path: &BString| only.is_none_or(|only| only.contains(path));
        let touches = overview.touches().into_iter().filter_map(|of| {
            let paths = of.files.iter().map(|&file| &files[file].path);
            let paths: Vec<BString> = paths.filter(|path| keep(path)).cloned().collect();
            (!paths.is_empty()).then_some((of.what, paths))
        });
        Self {
            size: match only {
                Some(only) => overview.size_of(|path| only.contains(path)),
                None => *overview.size(),
            },
            touches: touches.collect(),
        }
    }
}

/// The sentence that `text` starts with, and the rest of it.
fn first_sentence(text: &str) -> (&str, &str) {
    let ends = text.match_indices(['.', '!', '?']).find(|(at, _)| {
        let mut rest = text[at + 1..].chars();
        let next = |c: char| c.is_uppercase() || c.is_ascii_digit() || "\"'`(".contains(c);
        rest.next() == Some(' ') && rest.next().is_some_and(next)
    });
    match ends {
        Some((at, _)) => (&text[..=at], text[at + 1..].trim_start()),
        None => (text, ""),
    }
}
