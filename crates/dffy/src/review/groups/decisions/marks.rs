//! What the user did about a diff's decisions: each kept with the digest
//! its code had, and no longer so once that's another, unless it's a fix that
//! was handed over. It says what can go
//! in, so only what this user's dffy kept counts ([`crate::ours`]).

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::SystemTime;

use dffy_core::bstr::{BStr, ByteSlice as _};
use dffy_core::document::Side;
use dffy_core::git::{FileChange, Repo};

use super::super::kept::{self, Kept};
use super::super::request::Diff;
use super::super::{Grouping, Subject};
use super::{Decision, Kind, Proof, Sent, State, Wrote, Yours};
use crate::copy::{ChangeCopy, Unmade};
use crate::plugin::json::Value;
use crate::review::finding::Answer;
use crate::review::model::{Comments, compose};
use crate::review::session::{Effect, read_back};
use crate::review::{self, Change, Comment, Op, Purpose, Review, Target};

/// The user's words in a fix they have no more to say of: what the agent said
/// above them is what to do.
const FIX_THIS: &str = "Fix this.";

/// What the user did about the decisions on a diff.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Marks(Vec<Mark>);

#[derive(Debug, Clone, PartialEq, Eq)]
struct Mark {
    /// [`Decision::id`].
    id: String,
    /// Of its code then.
    digest: u64,
    /// What it said then; `None` for one kept without that.
    said: Option<Words>,
    accepted: bool,
    /// The thread it became, by its first comment.
    thread: Option<(Raise, String)>,
    /// That thread, of a fix, was handed over.
    sent: Option<Sent>,
    /// The first of the user's follow-ups in it since, by id: those from
    /// it on wait to be handed over.
    follow_up: Option<String>,
    /// The user's latest note on it, by its thread's first comment.
    note: Option<String>,
    /// The user's latest question to their agent on it, by its thread's
    /// first comment.
    question: Option<String>,
}

/// Which decision a mark is of.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Which {
    id: String,
    /// Of its code now.
    digest: u64,
    said: Words,
    /// It's the same one whatever its code is since, as what was found is:
    /// its fix changes that.
    lasts: bool,
}

impl Which {
    fn of(decision: &Decision) -> Self {
        Self {
            id: decision.id.clone(),
            digest: decision.digest,
            said: Words::of(decision),
            lasts: decision.kind != Kind::Decision,
        }
    }

    /// A fix that was handed over is to change the code, so it's of the same
    /// one after that.
    fn is(&self, mark: &Mark) -> bool {
        let lasts = self.lasts || mark.sent.is_some();
        mark.id == self.id && (lasts || mark.digest == self.digest)
    }
}

/// What a decision says: [`Decision::words`], and the line that tells what
/// it's about.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Words {
    digest: u64,
    says: String,
}

impl Words {
    fn of(decision: &Decision) -> Self {
        Self {
            digest: decision.words,
            says: decision.says.clone(),
        }
    }
}

/// What a decision is made a thread for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Raise {
    Fix,
    Ask,
    /// A draft of the user's with the change an agent writes for it, to
    /// post with their review.
    Suggest,
}

/// What a thread on a decision's code is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Thread {
    /// It's what the user decided, kept with the decision.
    Decides(Raise),
    /// A note of the user's, which decides nothing.
    Note,
    /// A question to the user's agent, which answers in it and decides
    /// nothing.
    Question,
}

impl Marks {
    /// What the user did about `decision`, whose thread, if it became one,
    /// is among `comments`. What they did about it when it said something
    /// else counts for nothing, and what it said then is given.
    pub(super) fn state(
        &self,
        decision: &Decision,
        comments: Option<&Comments>,
    ) -> (State, Option<String>) {
        if decision.kind == Kind::Asked(Answer::Done) {
            return (State::Done, None);
        }
        let which = Which::of(decision);
        let Some(mark) = self.0.iter().find(|mark| which.is(mark)) else {
            return (State::Open, None);
        };
        // The thread a finding is in, or one with a note of the user's, stays
        // when its fix is taken back.
        let undone = |root: &str| {
            let thread = comments.map_or_else(Vec::new, |comments| comments.thread(root));
            thread.first().is_some_and(|first| match first.purpose {
                Some(Purpose::Fix) => false,
                Some(Purpose::Note) => true,
                _ => first.finding.is_some(),
            })
        };
        let state = match &mark.thread {
            _ if mark.accepted && mark.digest == decision.digest => State::Accepted,
            None => State::Open,
            Some((Raise::Fix, root)) if undone(root) => State::Open,
            Some((how, root)) => {
                match (
                    how,
                    comments.map_or(Some(root.as_str()), |c| c.now_at(root)),
                ) {
                    (_, None) => State::Open,
                    (Raise::Fix, Some(root)) => {
                        // Of one handed over, until what follows is too.
                        let waits = (mark.follow_up.as_deref())
                            .is_some_and(|id| comments.is_none_or(|c| c.now_at(id).is_some()));
                        let sent = mark.sent.clone().filter(|_| !waits);
                        State::Fixing(root.to_owned(), sent)
                    }
                    (Raise::Ask | Raise::Suggest, Some(root)) => State::Asked(root.to_owned()),
                }
            }
        };
        match &mark.said {
            Some(said) if said.digest == decision.words => (state, None),
            Some(said) if state != State::Open => (State::Open, Some(said.says.clone())),
            _ => (State::Open, None),
        }
    }

    /// What the user wrote on `decision`, among `comments`, as its state
    /// says: of one that's open, their last comment while it's an open thread
    /// that's a comment with words of theirs in it; of one it's to fix,
    /// their last words in its thread; of one its author is asked, their
    /// draft.
    pub(super) fn yours(&self, decision: &Decision, comments: Option<&Comments>) -> Option<Yours> {
        let (mark, comments) = (self.mark_of(decision)?, comments?);
        let (kind, root) = match (&decision.state, &mark.thread) {
            (State::Accepted | State::Done, _) => return None,
            (State::Open, thread) => {
                // A note that was made the fix is in its thread.
                let note = mark.note.as_deref().or(match thread {
                    Some((Raise::Fix, root)) => Some(root),
                    _ => None,
                });
                (Wrote::Comment, comments.now_at(note?)?)
            }
            (State::Fixing(root, _), _) => (Wrote::Fix, root.as_str()),
            (State::Asked(root), Some((Raise::Suggest, _))) => (Wrote::Suggest, root.as_str()),
            (State::Asked(root), _) => (Wrote::Ask, root.as_str()),
        };
        let mut yours = written(comments, kind, root)?;
        if let Some(first) = mark.follow_up.as_deref().filter(|_| kind == Wrote::Fix) {
            let thread = comments.thread(root);
            let from = thread.iter().position(|of| of.id == first);
            let after = from.map_or(&[][..], |at| &thread[at..]);
            yours.waiting = (after.iter())
                .filter(|of| of.author.is_empty())
                .map(|of| of.id.clone())
                .collect();
        }
        Some(yours)
    }

    /// The user's last question to their agent on `decision`, among
    /// `comments`, while its thread is open, whatever it stands at.
    pub(super) fn question(
        &self,
        decision: &Decision,
        comments: Option<&Comments>,
    ) -> Option<Yours> {
        let (mark, comments) = (self.mark_of(decision)?, comments?);
        let root = comments.now_at(mark.question.as_deref()?)?;
        written(comments, Wrote::Question, root)
    }

    /// The mark of `decision`, while it says what it said then.
    fn mark_of(&self, decision: &Decision) -> Option<&Mark> {
        let which = Which::of(decision);
        let mark = self.0.iter().find(|mark| which.is(mark))?;
        mark.said
            .as_ref()
            .filter(|said| said.digest == decision.words)?;
        Some(mark)
    }

    /// Whether the user accepted `decision`.
    pub(in crate::review::groups) fn accepts(&self, decision: &Decision) -> bool {
        self.state(decision, None).0 == State::Accepted
    }

    /// The mark of the decision `of`, for a change to it. What was done
    /// while its code was another's is forgotten, unless it lasts, and so is
    /// what was accepted when it said something else.
    fn of(&mut self, of: &Which) -> &mut Mark {
        self.0.retain(|mark| mark.id != of.id || of.is(mark));
        let at = self.0.iter().position(|mark| mark.id == of.id);
        let at = at.unwrap_or_else(|| {
            self.0.push(Mark {
                id: of.id.clone(),
                digest: of.digest,
                said: None,
                accepted: false,
                thread: None,
                sent: None,
                follow_up: None,
                note: None,
                question: None,
            });
            self.0.len() - 1
        });
        let mark = &mut self.0[at];
        if mark.said.as_ref().map(|said| said.digest) != Some(of.said.digest) {
            (mark.accepted, mark.thread, mark.sent) = (false, None, None);
            (mark.follow_up, mark.note, mark.question) = (None, None, None);
        }
        (mark.digest, mark.said) = (of.digest, Some(of.said.clone()));
        mark
    }

    fn accept(&mut self, of: &Which, accepted: bool) {
        self.of(of).accepted = accepted;
        (self.0).retain(|mark| {
            mark.accepted || mark.thread.is_some() || mark.note.is_some() || mark.question.is_some()
        });
    }

    /// The decision of `of` became a thread for `how`, with first comment
    /// `root`: no note of the user's is apart from it.
    fn raised(&mut self, of: &Which, how: Raise, root: &str) {
        let mark = self.of(of);
        mark.accepted = false;
        mark.thread = Some((how, root.to_owned()));
        (mark.sent, mark.follow_up) = (None, None);
        mark.note = None;
    }

    /// The fix of the decision `of`.
    fn fix_mut(&mut self, of: &Which) -> Option<&mut Mark> {
        let mut marks = self.0.iter_mut();
        marks.find(|mark| of.is(mark) && matches!(mark.thread, Some((Raise::Fix, _))))
    }

    /// The thread of the fix of the decision `of` was handed over as `sent`
    /// says, what followed it too.
    fn send(&mut self, of: &Which, sent: &Sent) {
        if let Some(mark) = self.fix_mut(of) {
            (mark.sent, mark.follow_up) = (Some(sent.clone()), None);
        }
    }

    /// The user followed the fix of the decision `of` up with the comment
    /// `first`, which waits to be handed over with what follows it; with
    /// `None`, nothing waits any more.
    fn follow(&mut self, of: &Which, first: Option<&str>) {
        if let Some(mark) = self.fix_mut(of) {
            match first {
                Some(first) => {
                    mark.follow_up.get_or_insert_with(|| first.to_owned());
                }
                None => mark.follow_up = None,
            }
        }
    }

    /// The decision `id`, whose code has `digest` now, was raised as
    /// another before, whose code had `was`: what was done about that holds
    /// for it.
    pub(in crate::review::groups) fn carry(&mut self, id: &str, was: u64, digest: u64) {
        let mark = self.0.iter_mut();
        if let Some(mark) = mark
            .into_iter()
            .find(|mark| mark.id == id && mark.digest == was)
        {
            mark.digest = digest;
        }
    }
}

/// What the user wrote of `kind` in the thread with first comment `root`
/// among `comments`; `None` of a comment or a question whose thread isn't
/// one, or is resolved.
fn written(comments: &Comments, kind: Wrote, root: &str) -> Option<Yours> {
    let thread = comments.thread(root);
    let (first, replies) = thread.split_first()?;
    let mut yours = replies.iter().filter(|reply| reply.author.is_empty());
    let mut earlier = Vec::new();
    let words = match kind {
        Wrote::Comment | Wrote::Question => {
            let purpose = match kind {
                Wrote::Comment => Purpose::Note,
                _ => Purpose::Question,
            };
            if first.purpose != Some(purpose) || first.resolved {
                return None;
            }
            if kind == Wrote::Comment {
                let last = yours.next_back()?;
                earlier.extend(yours.map(|of| of.text.clone()));
                Some(*last)
            } else {
                Some(*yours.next()?)
            }
        }
        // A draft made the fix has the user's words first.
        Wrote::Fix => {
            (yours.next_back().copied()).or_else(|| first.author.is_empty().then_some(*first))
        }
        Wrote::Ask | Wrote::Suggest => Some(*first),
    };
    Some(Yours {
        kind,
        root: root.to_owned(),
        id: words.map(|words| words.id.clone()),
        text: words.map_or_else(String::new, |words| words.text.clone()),
        earlier,
        posted: words.is_some_and(|words| words.reference.is_some()),
        resolved: first.resolved,
        waiting: Vec::new(),
    })
}

/// What the user just did about a decision, to keep.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Deciding {
    subject: Subject,
    of: Which,
    act: Act,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Act {
    Accept(bool),
    Raise(Box<Raising>),
    /// The thread with first comment `root` in `file`, the user's comment or
    /// draft or a finding's, becomes the fix, with the user's words for that
    /// as a `reply` if there are any.
    MakeFix {
        root: String,
        file: PathBuf,
        reply: Option<String>,
    },
    /// The user's note on a finding, in the thread it has.
    NoteIn {
        root: String,
        file: PathBuf,
        reply: String,
    },
    /// The fix's thread was handed over.
    Send(Sent),
    /// The fix was followed up with this comment, which waits to be handed
    /// over; with `None`, nothing does any more.
    Follow(Option<String>),
}

/// A thread to start for a decision.
#[derive(Debug, Clone, PartialEq)]
struct Raising {
    how: Thread,
    /// Without where it is.
    comment: Comment,
    /// The user's words, a reply to `comment`, where that's the agent's.
    reply: Option<Comment>,
    proof: Vec<Proof>,
    /// The comments file it goes in.
    file: PathBuf,
    /// The question is asked in a copy of the change, as the working tree
    /// isn't of its code.
    copy: bool,
}

/// Its floats are none of its own: a comment's unknown fields.
impl Eq for Raising {}

/// What came of [`Deciding::keep`].
#[derive(Debug)]
pub(crate) struct Done {
    /// `None` where nothing is kept.
    marks: Option<Marks>,
    /// The thread it became, by its first comment.
    thread: Option<String>,
    /// The lines that thread is on, as they are, where it's to have a
    /// change written for them.
    replaces: Option<Vec<String>>,
    /// The copy of the change that the question in that thread is asked
    /// in, or why there's none.
    copy: Option<Result<ChangeCopy, String>>,
    /// What isn't kept, and why.
    failure: Option<String>,
}

/// What [`Grouping::decided`] has the frontend do.
#[derive(Debug)]
pub(crate) struct Then {
    pub effects: Vec<Effect>,
    /// What to keep next.
    pub next: Option<Deciding>,
    /// The thread, by its first comment, that an agent is to write the
    /// change for, and the lines it's on as they are.
    pub suggest: Option<(String, Vec<String>)>,
    /// The thread, by its first comment, that the user's agent is to answer
    /// the question in, and the copy of the change it's to run in where the
    /// working tree isn't of its code.
    pub ask: Option<(String, Option<ChangeCopy>)>,
}

impl Deciding {
    /// The diff that it was decided of.
    pub(crate) fn subject(&self) -> &Subject {
        &self.subject
    }

    /// Keeps it, and starts its thread at its code in `diff` of `repo`. It
    /// waits for the locks of the files it writes, so it's work for another
    /// thread than one that draws.
    pub(crate) fn keep(&self, repo: &Repo, diff: &Diff) -> Result<Done, String> {
        let mut copy = None;
        let (thread, replaces, unkept) = match &self.act {
            Act::Accept(_) => (None, None, "it isn't kept"),
            Act::Send(_) => (None, None, "that it's sent isn't kept"),
            Act::Follow(_) => (None, None, "that your follow-up waits isn't kept"),
            Act::MakeFix { root, file, reply } => {
                review::update(file, |review| {
                    review.make_fix(root)?;
                    reply_in(review, root, reply.as_deref().and_then(fixes))
                })?;
                (Some(root.clone()), None, "that it's to be fixed isn't kept")
            }
            Act::NoteIn { root, file, reply } => {
                review::update(file, |review| {
                    let change = Change {
                        purpose: Some(Some(Purpose::Note)),
                        ..Change::default()
                    };
                    let set = Op::Set {
                        target: Target::Id(root.clone()),
                        change: Box::new(change),
                    };
                    review.apply(vec![set], SystemTime::now())?;
                    reply_in(review, root, yours(reply))
                })?;
                (Some(root.clone()), None, "that you noted it isn't kept")
            }
            Act::Raise(raising) => {
                let (root, lines) = raising.start(repo, diff)?;
                let suggests = raising.how == Thread::Decides(Raise::Suggest);
                if raising.copy {
                    copy = Some(copied(repo, diff));
                }
                (
                    Some(root),
                    suggests.then_some(lines),
                    "that it's started isn't kept",
                )
            }
        };
        let marked = (self.subject).decide(|marks| self.mark(marks, thread.as_deref()));
        let (marks, failure) = match marked {
            Ok(marks) => (marks, None),
            Err(why) => (None, Some(format!("{unkept}: {why}"))),
        };
        Ok(Done {
            marks,
            thread,
            replaces,
            copy,
            failure,
        })
    }

    /// Marks it in `marks`, with the `thread` it became.
    fn mark(&self, marks: &mut Marks, thread: Option<&str>) {
        match (&self.act, thread) {
            (Act::Accept(accepted), _) => marks.accept(&self.of, *accepted),
            (Act::Raise(raising), Some(root)) => match raising.how {
                Thread::Decides(how) => marks.raised(&self.of, how, root),
                Thread::Note => marks.of(&self.of).note = Some(root.to_owned()),
                Thread::Question => marks.of(&self.of).question = Some(root.to_owned()),
            },
            (Act::NoteIn { .. }, Some(root)) => marks.of(&self.of).note = Some(root.to_owned()),
            (Act::MakeFix { .. }, Some(root)) => marks.raised(&self.of, Raise::Fix, root),
            (Act::Raise(_) | Act::MakeFix { .. } | Act::NoteIn { .. }, None) => {}
            (Act::Send(sent), _) => marks.send(&self.of, sent),
            (Act::Follow(first), _) => marks.follow(&self.of, first.as_deref()),
        }
    }
}

/// Adds `reply` to the thread with first comment `root`, if there's one.
fn reply_in(review: &mut Review, root: &str, reply: Option<Comment>) -> Result<(), String> {
    let reply = reply.map(|reply| Op::Add {
        comment: Box::new(reply),
        reply_to: Some(Target::Id(root.to_owned())),
    });
    let ops = reply.into_iter().collect();
    review.apply(ops, SystemTime::now()).map(drop)
}

impl Raising {
    /// Starts the thread, at the first of its code that's in `diff`, else on
    /// the whole of the first file it was in, and gives its first comment and
    /// the lines it's on.
    fn start(&self, repo: &Repo, diff: &Diff) -> Result<(String, Vec<String>), String> {
        let gone = || "its code isn't in the change any more".to_owned();
        let on_file = |change: &FileChange| {
            let at = compose::file_draft(change).map_err(str::to_owned)?;
            Ok((self.add(at)?, Vec::new()))
        };
        // What was asked for and isn't there has no code to be on.
        if self.proof.is_empty() {
            return on_file(diff.changes.first().ok_or_else(gone)?);
        }
        let (lost, there): (Vec<&Proof>, Vec<_>) = self.proof.iter().partition(|of| of.gone);
        let found = there.into_iter().chain(lost).find_map(|proof| {
            let path = proof.path.as_bstr();
            let change = (diff.changes.iter()).find(|change| is_at(change, path, proof.side))?;
            Some((proof, change))
        });
        let (proof, change) = found.ok_or_else(gone)?;
        if proof.gone {
            return on_file(change);
        }
        let read = (repo.file_diff(change.clone(), &diff.options))
            .map_err(|e| format!("can't read {}: {e}", proof.path.to_str_lossy()))?;
        let text = match proof.side {
            Side::Old => &read.old,
            Side::New => &read.new,
        };
        // Lines may have come above it, or in its place, since it was shown.
        let lines = proof.code.place(text, proof.lines.start).same();
        let lines = lines.ok_or("its code isn't as it was shown any more: look at it again")?;
        let on: Vec<String> = (lines.clone())
            .filter(|&line| line < text.len())
            .map(|line| {
                let line = text.line(line).to_str_lossy();
                line.trim_end_matches(['\n', '\r']).to_owned()
            })
            .collect();
        let at = compose::draft(&read.change, &read, proof.side, lines);
        let at = at.map_err(str::to_owned)?;
        Ok((self.add(at)?, on))
    }

    /// Adds the thread to the comments file, where the comment `at` is, and
    /// gives its first comment.
    fn add(&self, at: Comment) -> Result<String, String> {
        let comment = Comment {
            text: self.comment.text.clone(),
            author: self.comment.author.clone(),
            label: self.comment.label.clone(),
            branch: self.comment.branch.clone(),
            local_only: self.comment.local_only,
            purpose: self.comment.purpose,
            ..at
        };
        let add = Op::Add {
            comment: Box::new(comment),
            reply_to: None,
        };
        let now = SystemTime::now();
        review::update(&self.file, |review| {
            let ids = review.apply(vec![add], now)?;
            let root = (ids.into_iter().flatten().next()).ok_or("its thread didn't start")?;
            reply_in(review, &root, self.reply.clone())?;
            Ok(root)
        })
    }
}

/// A copy of the change `diff` of `repo`, for an agent to read the code of
/// a change that isn't checked out, or why there's none.
fn copied(repo: &Repo, diff: &Diff) -> Result<ChangeCopy, String> {
    let spec = (repo.resolve_revisions(&diff.revisions)).map_err(|e| e.to_string())?;
    let snapshots = spec
        .snapshots(diff.reverse)
        .ok_or("it has no commits to copy")?;
    let stop = AtomicBool::new(false);
    let copy = ChangeCopy::make(repo, snapshots, &diff.changes, &stop);
    copy.map_err(|why| match why {
        Unmade::Failed(why) => format!("there's no copy of the change for the agent: {why}"),
        Unmade::Stopped => "the copy of the change for the agent was stopped".to_owned(),
    })
}

/// Whether the file at `path` on `side` is the one of `change`.
fn is_at(change: &FileChange, path: &BStr, side: Side) -> bool {
    match side {
        Side::New => change.path == path && change.new.is_some(),
        Side::Old => change.old_path() == path && change.old.is_some(),
    }
}

impl Grouping {
    /// What the user did about the decisions on the diff shown.
    pub(super) fn marks(&self) -> &Marks {
        &self.marks
    }

    /// [`Grouping::show`] with what [`Subject::kept_marks`] said. What's
    /// still to be kept isn't in that.
    pub(crate) fn show_marks(&mut self, subject: Subject, kept: Marks) {
        self.turn_to(subject);
        if self.deciding.is_empty() {
            self.marks = kept;
        }
    }

    /// Accepts `decision` of the diff shown, or if it's accepted, doesn't
    /// any more. What to keep now, unless something else is being kept.
    pub(crate) fn accept(&mut self, decision: &Decision) -> Option<Deciding> {
        let accepted = decision.state != State::Accepted;
        (self.marks).accept(&Which::of(decision), accepted);
        self.keep(decision, Act::Accept(accepted)).ok().flatten()
    }

    /// Has `decision` of the diff shown fixed: a thread says what's to fix,
    /// what the agent that raised it said under its name, then the user's
    /// `words` as their reply, or with none [`FIX_THIS`]. The agent it's
    /// handed to takes only what's under the user's name as what to do, and
    /// the rest may be what a stranger's code had the agent say. `Err` with
    /// why not.
    pub(crate) fn fix(
        &mut self,
        decision: &Decision,
        words: &str,
        comments: Option<&Comments>,
    ) -> Result<Option<Deciding>, String> {
        let comments = comments.ok_or("there's no comments file to say what to fix in")?;
        let words = Some(words.trim()).filter(|words| !words.is_empty());
        let words = words.unwrap_or(FIX_THIS);
        if decision.kind.found().is_some() {
            self.waits_for(decision)?;
            let root = decision.id.clone();
            let file = comments.file_with(&root).to_owned();
            let reply = Some(words.to_owned());
            return self.keep(decision, Act::MakeFix { root, file, reply });
        }
        let thread = (
            Self::agents_comment(decision, comments, Purpose::Fix),
            fixes(words),
        );
        let how = (Thread::Decides(Raise::Fix), false);
        self.raise(decision, how, thread, comments.file())
    }

    /// Has `decision` of the diff shown fixed as the user's comment on it,
    /// or their draft not posted, says: its thread becomes the fix's, their
    /// words in it as they are, and a draft is kept local from then on.
    /// `Err` with why not.
    pub(crate) fn make_fix(
        &mut self,
        decision: &Decision,
        comments: Option<&Comments>,
    ) -> Result<Option<Deciding>, String> {
        let comments = comments.ok_or("there's no comments file to say what to fix in")?;
        let yours = (decision.yours.as_ref())
            .filter(|yours| matches!(yours.kind, Wrote::Comment | Wrote::Ask) && !yours.posted)
            .ok_or("there's nothing of yours on it to make the fix")?;
        let root = yours.root.clone();
        self.waits_for(decision)?;
        let file = comments.file_with(&root).to_owned();
        let reply = None;
        self.keep(decision, Act::MakeFix { root, file, reply })
    }

    /// The user added comment `first` to the fix of `decision` of the diff
    /// shown, which was handed over: it waits to be handed over again, with
    /// what follows it. With `None`, the follow-ups that waited are gone,
    /// and it's as it was handed over. What to keep now,
    /// unless something else is being kept.
    pub(crate) fn follow_up(
        &mut self,
        decision: &Decision,
        first: Option<&str>,
    ) -> Option<Deciding> {
        (self.marks).follow(&Which::of(decision), first);
        let act = Act::Follow(first.map(str::to_owned));
        self.keep(decision, act).ok().flatten()
    }

    /// Leaves a note of the user's, `words`, on the code of `decision` of
    /// the diff shown, as [`Grouping::fix`] has a thread start, which
    /// decides nothing. `Err` with why not.
    pub(crate) fn note(
        &mut self,
        decision: &Decision,
        words: &str,
        comments: Option<&Comments>,
    ) -> Result<Option<Deciding>, String> {
        let comments = comments.ok_or("there's no comments file to note it in")?;
        if decision.kind.found().is_some() {
            self.waits_for(decision)?;
            let root = decision.id.clone();
            let file = comments.file_with(&root).to_owned();
            let reply = words.to_owned();
            return self.keep(decision, Act::NoteIn { root, file, reply });
        }
        let thread = (
            Self::agents_comment(decision, comments, Purpose::Note),
            yours(words),
        );
        self.raise(decision, (Thread::Note, false), thread, comments.file())
    }

    /// Asks the user's agent `question` about `decision` of the diff shown,
    /// in a thread as [`Grouping::note`] starts one, which it answers in
    /// ([`Then::ask`]): in the working tree with `in_worktree`, and else in
    /// a copy of the change. It decides nothing. `Err` with why not.
    pub(crate) fn ask_agent(
        &mut self,
        decision: &Decision,
        question: &str,
        comments: Option<&Comments>,
        in_worktree: bool,
    ) -> Result<Option<Deciding>, String> {
        let comments = comments.ok_or("there's no comments file to ask in")?;
        let thread = (
            Self::agents_comment(decision, comments, Purpose::Question),
            yours(question),
        );
        let how = (Thread::Question, !in_worktree);
        self.raise(decision, how, thread, comments.file())
    }

    /// The first comment of a thread on `decision` the user starts for
    /// `purpose`: what the agent that raised it said, under its name, kept
    /// local.
    fn agents_comment(decision: &Decision, comments: &Comments, purpose: Purpose) -> Comment {
        Comment {
            text: agents_words(decision),
            author: agent_of(decision),
            label: decision.mark.clone(),
            branch: comments.others_branch().map(str::to_owned),
            local_only: true,
            purpose: Some(purpose),
            ..Comment::default()
        }
    }

    /// The threads, by their first comments among `comments`, of those of the
    /// decisions with these `ids` on the diff shown that are to be fixed and
    /// weren't handed over.
    pub(crate) fn unsent_fixes(&self, ids: &[String], comments: &Comments) -> Vec<String> {
        let mark = |id: &String| self.marks.0.iter().find(|mark| mark.id == *id);
        let root = |mark: &Mark| match &mark.thread {
            Some((Raise::Fix, root)) if mark.sent.is_none() => {
                comments.now_at(root).map(str::to_owned)
            }
            _ => None,
        };
        ids.iter().filter_map(mark).filter_map(root).collect()
    }

    /// The threads of fixes on the diff shown that `names` takes, by the
    /// first comment each had as it was started, were handed over as `sent`
    /// says: whether the page shows or not. What to keep now, unless
    /// something else is being kept.
    pub(crate) fn sent(&mut self, names: impl Fn(&str) -> bool, sent: &Sent) -> Option<Deciding> {
        let unsent = |mark: &&Mark| {
            let fix = matches!(&mark.thread, Some((Raise::Fix, root)) if names(root));
            fix && (mark.sent.is_none() || mark.follow_up.is_some())
        };
        let marks: Vec<Which> = (self.marks.0.iter())
            .filter(unsent)
            .filter_map(|mark| {
                Some(Which {
                    id: mark.id.clone(),
                    digest: mark.digest,
                    said: mark.said.clone()?,
                    lasts: false,
                })
            })
            .collect();
        let mut first = None;
        for of in marks {
            self.marks.send(&of, sent);
            let keep = self.keep_of(of, Act::Send(sent.clone()));
            first = first.or_else(|| keep.ok().flatten());
        }
        first
    }

    /// Asks the author of the change about `decision` of the diff shown, in
    /// a draft of the user's that says `question`, which posts with their
    /// review. `Err` with why not, as for a change that's no review's.
    pub(crate) fn ask_author(
        &mut self,
        decision: &Decision,
        question: &str,
        comments: Option<&Comments>,
    ) -> Result<Option<Deciding>, String> {
        let comments = comments
            .filter(|_| self.shown().is_some_and(Subject::is_review))
            .ok_or("only a review has an author to ask")?;
        let (file, branch) = comments.for_yours();
        let comment = Comment {
            text: question.trim().to_owned(),
            branch: branch.map(str::to_owned),
            ..Comment::default()
        };
        let how = (Thread::Decides(Raise::Ask), false);
        self.raise(decision, how, (comment, None), file)
    }

    /// Drafts the user's `words` on the code of `decision` of the diff
    /// shown, to post with their review, for an agent to write the change
    /// they ask for under them ([`Then::suggest`]). `Err` with why not, as
    /// for a change that's no review's.
    pub(crate) fn suggest_fix(
        &mut self,
        decision: &Decision,
        words: &str,
        comments: Option<&Comments>,
    ) -> Result<Option<Deciding>, String> {
        let comments = comments
            .filter(|_| self.shown().is_some_and(Subject::is_review))
            .ok_or("only a review has a draft to suggest a change in")?;
        let (file, branch) = comments.for_yours();
        let comment = Comment {
            text: words.trim().to_owned(),
            branch: branch.map(str::to_owned),
            ..Comment::default()
        };
        let how = (Thread::Decides(Raise::Suggest), false);
        self.raise(decision, how, (comment, None), file)
    }

    /// Starts a thread for `decision`, its first comment and a reply to
    /// it, if any: what it's for, and whether the question in it is asked
    /// in a copy of the change.
    fn raise(
        &mut self,
        decision: &Decision,
        (how, copy): (Thread, bool),
        (comment, reply): (Comment, Option<Comment>),
        file: &Path,
    ) -> Result<Option<Deciding>, String> {
        self.waits_for(decision)?;
        let act = Act::Raise(Box::new(Raising {
            how,
            comment,
            reply,
            proof: decision.proof.clone(),
            file: file.to_owned(),
            copy,
        }));
        self.keep(decision, act)
    }

    /// `Err` while a thread of `decision` is being started or made.
    fn waits_for(&self, decision: &Decision) -> Result<(), String> {
        let waits = |of: &Deciding| {
            let starts = matches!(
                of.act,
                Act::Raise(_) | Act::MakeFix { .. } | Act::NoteIn { .. }
            );
            of.of.id == decision.id && starts
        };
        if self.deciding.iter().any(waits) {
            return Err("its thread is being started".to_owned());
        }
        Ok(())
    }

    fn keep(&mut self, decision: &Decision, act: Act) -> Result<Option<Deciding>, String> {
        self.keep_of(Which::of(decision), act)
    }

    fn keep_of(&mut self, of: Which, act: Act) -> Result<Option<Deciding>, String> {
        let deciding = Deciding {
            subject: self.shown().cloned().ok_or("no change is shown")?,
            of,
            act,
        };
        self.deciding.push_back(deciding);
        Ok((self.deciding.front().cloned()).filter(|_| self.deciding.len() == 1))
    }

    /// How many things the user decided are still to be kept.
    pub(crate) fn deciding(&self) -> usize {
        self.deciding.len()
    }

    /// What the user decided is kept, or couldn't be.
    pub(crate) fn decided(
        &mut self,
        done: Result<Done, String>,
        comments: Option<&mut Comments>,
    ) -> Then {
        let was = self.deciding.pop_front();
        let mut then = Then {
            effects: Vec::new(),
            next: self.deciding.front().cloned(),
            suggest: None,
            ask: None,
        };
        let Some(was) = was else {
            return then;
        };
        let shown = self.shows(&was.subject);
        match done {
            Err(why) => then.effects.push(Effect::Fail(why)),
            Ok(done) => {
                if shown {
                    was.mark(&mut self.marks, done.thread.as_deref());
                    if let Some(kept) = done.marks.filter(|_| self.deciding.is_empty()) {
                        self.marks = kept;
                    }
                }
                let file = match &was.act {
                    Act::Raise(raising) => Some(&raising.file),
                    Act::MakeFix { file, .. } | Act::NoteIn { file, .. } => Some(file),
                    Act::Accept(_) | Act::Send(_) | Act::Follow(_) => None,
                };
                let wrote = file.filter(|_| done.thread.is_some());
                let comments = comments.filter(|c| wrote.is_some_and(|f| c.sources().contains(f)));
                if let Some(comments) = comments {
                    then.effects.extend(read_back(comments.reread()));
                }
                if let (Some(root), Act::Raise(raising)) = (done.thread, &was.act) {
                    if raising.how == Thread::Question {
                        match done.copy.transpose() {
                            Ok(copy) => then.ask = Some((root.clone(), copy)),
                            Err(why) => then.effects.push(Effect::Fail(why)),
                        }
                    }
                    then.suggest = done.replaces.map(|lines| (root, lines));
                }
                then.effects.extend(done.failure.map(Effect::Fail));
            }
        }
        then.effects.push(Effect::Redraw);
        then
    }

    /// What the user decided and isn't kept yet, in order, what's being kept
    /// first.
    pub(crate) fn take_deciding(&mut self) -> Vec<Deciding> {
        std::mem::take(&mut self.deciding).into()
    }
}

/// Whose name what `decision` says goes under in a thread: never none,
/// which is the user's.
fn agent_of(decision: &Decision) -> String {
    match decision.agent.trim() {
        "" => "an agent".to_owned(),
        _ => decision.agent.clone(),
    }
}

/// The user's `words`, as a reply of theirs kept local; `None` for nothing
/// but spaces.
fn yours(words: &str) -> Option<Comment> {
    let words = words.trim();
    (!words.is_empty()).then(|| Comment {
        text: words.to_owned(),
        local_only: true,
        ..Comment::default()
    })
}

/// [`yours`], for what has the thread's code fixed: taking the fix back takes
/// that out of the thread and leaves what else the user wrote there.
fn fixes(words: &str) -> Option<Comment> {
    yours(words).map(|reply| Comment {
        purpose: Some(Purpose::Fix),
        ..reply
    })
}

/// What the agent said of `decision`, as a thread on its code has it.
fn agents_words(decision: &Decision) -> String {
    let mut out = match &decision.kind {
        Kind::Asked(Answer::Extra) => format!(
            "The change does this, which wasn't asked for: {}",
            decision.says
        ),
        Kind::Asked(_) => format!("This was asked for: {}", decision.says),
        Kind::Decision | Kind::Found(_) => decision.says.clone(),
    };
    if let Some(wrong) = &decision.wrong {
        let lead = match &decision.kind {
            Kind::Asked(Answer::Extra) => "",
            Kind::Asked(_) => "What's missing: ",
            Kind::Decision | Kind::Found(_) => "If it goes in as is: ",
        };
        let _ = write!(out, "\n\n{lead}{wrong}");
    }
    for (i, proof) in decision.proof.iter().enumerate() {
        let notes = proof.note.as_deref();
        match (i, notes) {
            (0, None) => {}
            (0, Some(note)) => {
                let _ = write!(out, "\n\n{note}");
            }
            (_, note) => {
                let side = match proof.side {
                    Side::Old => ", as it was",
                    Side::New => "",
                };
                let path = proof.path.to_str_lossy();
                let (first, last) = (proof.lines.start + 1, proof.lines.end);
                let _ = if proof.gone {
                    write!(
                        out,
                        "\n\nSee also {path}{side}, whose lines {first}-{last} then are gone"
                    )
                } else {
                    write!(out, "\n\nSee also {path}:{first}-{last}{side}")
                };
                if let Some(note) = note {
                    let _ = write!(out, ": {note}");
                }
            }
        }
    }
    out
}

impl Decision {
    /// What the change's author would be asked about it, in the agent's
    /// words made inert: what the user starts from, to ask in their name.
    pub(crate) fn asks(&self) -> String {
        if let Some(question) = &self.question {
            return inert(question);
        }
        let says = self.says.trim_end_matches('.');
        inert(&match &self.wrong {
            Some(wrong) => format!("{says}. Is that meant? If it isn't: {wrong}"),
            None => format!("{says}. Is that meant?"),
        })
    }
}

/// `text`, of an agent that may have read what a stranger wrote for it, as
/// Markdown that tells nobody and has nothing done wherever it's posted: on
/// one line, as one that starts with a slash is a command, with what's a
/// mention, a link or a tag as code. What it has as code isn't, or it could
/// end that.
fn inert(text: &str) -> String {
    let acts = |word: &str| {
        let mut pairs = word.chars().zip(word.chars().skip(1));
        word.contains(['@', '#', '<', '>', '[', ']', '~', '%', '&', '$', '\\'])
            || word.contains("://")
            || pairs.any(|(a, b)| a == '!' && b.is_alphanumeric())
    };
    let words = text.split_whitespace().map(|word| {
        let word = word.replace('`', "'");
        if acts(&word) {
            format!("`{word}`")
        } else {
            word
        }
    });
    let out = words.collect::<Vec<_>>().join(" ");
    match out.chars().next() {
        Some(c) if c.is_alphanumeric() => out,
        _ => format!("About this: {out}"),
    }
}

impl Subject {
    /// What the user did about the decisions on it, as [`Subject::kept`]
    /// reads its groups.
    pub(crate) fn kept_marks(&self) -> Result<Marks, String> {
        let kept = self.read_as::<Marks>()?;
        let ours = kept.filter(|(_, text)| self.ours.read().has(text));
        Ok(ours.map(|(marks, _)| marks).unwrap_or_default())
    }

    /// Keeps what `change` makes of what the user did, and gives it; `None`
    /// outside git, where nothing is kept.
    pub(in crate::review::groups) fn decide(
        &self,
        change: impl FnOnce(&mut Marks),
    ) -> Result<Option<Marks>, String> {
        let Some(dir) = &self.store else {
            return Ok(None);
        };
        let mut was = None;
        let updated = kept::update(&dir.join(Marks::FILE), self.kept_as(), |kept| {
            let (marks, text) = kept.map_or((None, None), |(m, t)| (Some(m), Some(t)));
            let ours = (text.as_deref()).is_some_and(|text| self.ours.read().has(text));
            let mut marks = marks.filter(|_| ours).unwrap_or_default();
            change(&mut marks);
            was = text;
            marks
        });
        let (marks, text) = updated?;
        self.ours.replace(was.as_deref(), &text)?;
        Ok(Some(marks))
    }
}

impl Kept for Marks {
    const FILE: &str = "dffy/decided.json";

    fn fields(&self) -> Vec<(&'static str, Value)> {
        let marks = self.0.iter().map(|mark| {
            let mut fields = vec![
                ("id", kept::string(&mark.id)),
                ("hash", kept::hash(mark.digest)),
                ("accepted", Value::Bool(mark.accepted)),
            ];
            if let Some(said) = &mark.said {
                let of = vec![
                    ("says", kept::string(&said.says)),
                    ("hash", kept::hash(said.digest)),
                ];
                fields.push(("said", kept::object(of)));
            }
            if let Some((how, root)) = &mark.thread {
                let key = match how {
                    Raise::Fix => "fix",
                    Raise::Ask => "ask",
                    Raise::Suggest => "suggest",
                };
                fields.push((key, kept::string(root)));
            }
            if let Some(sent) = &mark.sent {
                let of = vec![
                    ("to", kept::string(&sent.to)),
                    ("at", kept::string(&sent.at)),
                ];
                fields.push(("sent", kept::object(of)));
            }
            if let Some(first) = &mark.follow_up {
                fields.push(("follow_up", kept::string(first)));
            }
            if let Some(root) = &mark.note {
                fields.push(("note", kept::string(root)));
            }
            if let Some(root) = &mark.question {
                fields.push(("question", kept::string(root)));
            }
            kept::object(fields)
        });
        vec![("decisions", Value::Array(marks.collect()))]
    }

    fn decode(value: &Value) -> Option<Self> {
        let marks = kept::list(value, "decisions", |mark| {
            let thread = |how, key| Some((how, kept::text(mark, key)?));
            let said = mark.get("said").and_then(|said| {
                Some(Words {
                    digest: kept::read_hash(said)?,
                    says: kept::text(said, "says")?,
                })
            });
            let sent = mark.get("sent").and_then(|sent| {
                Some(Sent {
                    to: kept::text(sent, "to")?,
                    at: kept::text(sent, "at")?,
                })
            });
            Some(Mark {
                id: kept::text(mark, "id")?,
                digest: kept::read_hash(mark)?,
                said,
                accepted: mark.get("accepted")? == &Value::Bool(true),
                thread: (thread(Raise::Fix, "fix"))
                    .or_else(|| thread(Raise::Ask, "ask"))
                    .or_else(|| thread(Raise::Suggest, "suggest")),
                sent,
                follow_up: kept::text(mark, "follow_up"),
                note: kept::text(mark, "note"),
                question: kept::text(mark, "question"),
            })
        })?;
        Some(Self(marks))
    }
}
