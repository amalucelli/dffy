//! What the user did about a diff's decisions: kept as the places they
//! looked at are ([`super::super::looked`]), each with the digest its code
//! had, and no longer so once that's another. It says what can go in, so
//! only what this user's dffy kept counts ([`crate::ours`]).

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use dffy_core::bstr::{BStr, ByteSlice as _};
use dffy_core::document::Side;
use dffy_core::git::{FileChange, Repo};

use super::super::kept::{self, Kept};
use super::super::request::Diff;
use super::super::{Grouping, Subject};
use super::{Decision, Proof, Sent, State};
use crate::plugin::json::Value;
use crate::review::model::{Comments, compose};
use crate::review::session::{Effect, read_back};
use crate::review::{self, Comment, Op};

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
        let mut marks = self.0.iter();
        let mark = marks.find(|mark| mark.id == decision.id && mark.digest == decision.digest);
        let Some(mark) = mark else {
            return (State::Open, None);
        };
        let state = match &mark.thread {
            _ if mark.accepted => State::Accepted,
            None => State::Open,
            Some((how, root)) => {
                match (
                    how,
                    comments.map_or(Some(root.as_str()), |c| c.now_at(root)),
                ) {
                    (_, None) => State::Open,
                    (Raise::Fix, Some(root)) => State::Fixing(root.to_owned(), mark.sent.clone()),
                    (Raise::Ask, Some(root)) => State::Asked(root.to_owned()),
                }
            }
        };
        match &mark.said {
            Some(said) if said.digest == decision.words => (state, None),
            Some(said) if state != State::Open => (State::Open, Some(said.says.clone())),
            _ => (State::Open, None),
        }
    }

    /// Whether the user accepted `decision`.
    pub(in crate::review::groups) fn accepts(&self, decision: &Decision) -> bool {
        self.state(decision, None).0 == State::Accepted
    }

    /// The mark of decision `id` whose code has `digest` and which says
    /// this, for a change to it. What was done while its code was another's
    /// is forgotten, and so is what was accepted when it said something
    /// else.
    fn of(&mut self, id: &str, digest: u64, said: &Words) -> &mut Mark {
        self.0.retain(|mark| mark.id != id || mark.digest == digest);
        let at = self.0.iter().position(|mark| mark.id == id);
        let at = at.unwrap_or_else(|| {
            self.0.push(Mark {
                id: id.to_owned(),
                digest,
                said: None,
                accepted: false,
                thread: None,
                sent: None,
            });
            self.0.len() - 1
        });
        let mark = &mut self.0[at];
        if mark.said.as_ref().map(|said| said.digest) != Some(said.digest) {
            (mark.accepted, mark.thread, mark.sent) = (false, None, None);
        }
        mark.said = Some(said.clone());
        mark
    }

    fn accept(&mut self, id: &str, digest: u64, said: &Words, accepted: bool) {
        self.of(id, digest, said).accepted = accepted;
        (self.0).retain(|mark| mark.accepted || mark.thread.is_some());
    }

    /// The thread of the fix of decision `id`, whose code has `digest`, was
    /// handed over.
    fn send(&mut self, id: &str, digest: u64, sent: &Sent) {
        let mut marks = self.0.iter_mut();
        let fix = |mark: &&mut Mark| {
            mark.id == id && mark.digest == digest && matches!(mark.thread, Some((Raise::Fix, _)))
        };
        if let Some(mark) = marks.find(fix) {
            mark.sent = Some(sent.clone());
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

/// What the user just did about a decision, to keep.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Deciding {
    subject: Subject,
    id: String,
    digest: u64,
    said: Words,
    act: Act,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Act {
    Accept(bool),
    Raise(Box<Raising>),
    Send(Sent),
}

/// A thread to start for a decision.
#[derive(Debug, Clone, PartialEq)]
struct Raising {
    how: Raise,
    /// Without where it is.
    comment: Comment,
    proof: Vec<Proof>,
    /// The comments file it goes in.
    file: PathBuf,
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
    /// What isn't kept, and why.
    failure: Option<String>,
}

/// What [`Grouping::decided`] has the frontend do.
#[derive(Debug)]
pub(crate) struct Then {
    pub effects: Vec<Effect>,
    /// What to keep next.
    pub next: Option<Deciding>,
}

impl Deciding {
    /// Keeps it, and starts its thread at its code in `diff` of `repo`. It
    /// waits for the locks of the files it writes, so it's work for another
    /// thread than one that draws.
    pub(crate) fn keep(&self, repo: &Repo, diff: &Diff) -> Result<Done, String> {
        let (thread, unkept) = match &self.act {
            Act::Accept(_) => (None, "it isn't kept"),
            Act::Send(_) => (None, "that it's sent isn't kept"),
            Act::Raise(raising) => {
                let root = raising.start(repo, diff)?;
                (Some(root), "that it's started isn't kept")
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
            failure,
        })
    }

    /// Marks it in `marks`, with the `thread` it became.
    fn mark(&self, marks: &mut Marks, thread: Option<&str>) {
        match (&self.act, thread) {
            (Act::Accept(accepted), _) => {
                marks.accept(&self.id, self.digest, &self.said, *accepted);
            }
            (Act::Raise(raising), Some(root)) => {
                let mark = marks.of(&self.id, self.digest, &self.said);
                mark.accepted = false;
                mark.thread = Some((raising.how, root.to_owned()));
                mark.sent = None;
            }
            (Act::Raise(_), None) => {}
            (Act::Send(sent), _) => marks.send(&self.id, self.digest, sent),
        }
    }
}

impl Raising {
    /// Starts the thread, at the first of its code that's in `diff`, and
    /// gives its first comment.
    fn start(&self, repo: &Repo, diff: &Diff) -> Result<String, String> {
        let gone = || "its code isn't in the change any more".to_owned();
        let found = self.proof.iter().find_map(|proof| {
            let path = proof.path.as_bstr();
            let change = (diff.changes.iter()).find(|change| is_at(change, path, proof.side))?;
            Some((proof, change))
        });
        let (proof, change) = found.ok_or_else(gone)?;
        let read = (repo.file_diff(change.clone(), &diff.options))
            .map_err(|e| format!("can't read {}: {e}", proof.path.to_str_lossy()))?;
        let text = match proof.side {
            Side::Old => &read.old,
            Side::New => &read.new,
        };
        // Lines may have come above it, or in its place, since it was shown.
        let lines = proof.code.place(text, proof.lines.start);
        let lines = lines.ok_or("its code isn't as it was shown any more: look at it again")?;
        let at = compose::draft(&read.change, &read, proof.side, lines);
        let at = at.map_err(str::to_owned)?;
        let comment = Comment {
            text: self.comment.text.clone(),
            author: self.comment.author.clone(),
            label: self.comment.label.clone(),
            branch: self.comment.branch.clone(),
            local_only: self.comment.local_only,
            problem: self.comment.problem.clone(),
            verdict: self.comment.verdict,
            ..at
        };
        let add = Op::Add {
            comment: Box::new(comment),
            reply_to: None,
        };
        let ids = review::apply(&self.file, vec![add])?;
        ids.into_iter().flatten().next().ok_or_else(gone)
    }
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
        let said = Words::of(decision);
        (self.marks).accept(&decision.id, decision.digest, &said, accepted);
        self.keep(decision, Act::Accept(accepted)).ok().flatten()
    }

    /// Has `decision` of the diff shown fixed: a thread says what's to fix.
    /// With the user's `words` it's theirs, those words first, as the agent
    /// it's handed to takes only what's under the user's name as what to
    /// do; without, it's the agent's that raised it. `Err` with why not.
    pub(crate) fn fix(
        &mut self,
        decision: &Decision,
        words: &str,
        comments: Option<&Comments>,
    ) -> Result<Option<Deciding>, String> {
        let comments = comments.ok_or("there's no comments file to say what to fix in")?;
        let key = self.shown().map(|subject| subject.key.clone());
        let (text, author, label) = match words.trim() {
            "" => (
                to_fix(decision),
                decision.agent.clone(),
                decision.mark.clone(),
            ),
            words => (
                format!("{words}\n\n{}", to_fix(decision)),
                String::new(),
                None,
            ),
        };
        let comment = Comment {
            text,
            author,
            label,
            branch: comments.others_branch().map(str::to_owned),
            local_only: true,
            problem: key,
            verdict: true,
            ..Comment::default()
        };
        self.raise(decision, Raise::Fix, comment, comments.file())
    }

    /// The threads of fixes on the diff shown that `names` takes, by the
    /// first comment each had as it was started, were handed over as `sent`
    /// says: whether the page shows or not. What to keep now, unless
    /// something else is being kept.
    pub(crate) fn sent(&mut self, names: impl Fn(&str) -> bool, sent: &Sent) -> Option<Deciding> {
        let unsent = |mark: &&Mark| {
            let fix = matches!(&mark.thread, Some((Raise::Fix, root)) if names(root));
            fix && mark.sent.is_none()
        };
        let marks: Vec<(String, u64, Words)> = (self.marks.0.iter())
            .filter(unsent)
            .filter_map(|mark| Some((mark.id.clone(), mark.digest, mark.said.clone()?)))
            .collect();
        let mut first = None;
        for (id, digest, said) in marks {
            self.marks.send(&id, digest, sent);
            let keep = self.keep_of(id, digest, said, Act::Send(sent.clone()));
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
        self.raise(decision, Raise::Ask, comment, file)
    }

    fn raise(
        &mut self,
        decision: &Decision,
        how: Raise,
        comment: Comment,
        file: &Path,
    ) -> Result<Option<Deciding>, String> {
        let waits = |of: &Deciding| of.id == decision.id && matches!(of.act, Act::Raise(_));
        if self.deciding.iter().any(waits) {
            return Err("its thread is being started".to_owned());
        }
        let act = Act::Raise(Box::new(Raising {
            how,
            comment,
            proof: decision.proof.clone(),
            file: file.to_owned(),
        }));
        self.keep(decision, act)
    }

    fn keep(&mut self, decision: &Decision, act: Act) -> Result<Option<Deciding>, String> {
        let id = decision.id.clone();
        self.keep_of(id, decision.digest, Words::of(decision), act)
    }

    /// [`Grouping::keep`] of decision `id`, whose code has `digest`, saying
    /// `said`.
    fn keep_of(
        &mut self,
        id: String,
        digest: u64,
        said: Words,
        act: Act,
    ) -> Result<Option<Deciding>, String> {
        let deciding = Deciding {
            subject: self.shown().cloned().ok_or("no change is shown")?,
            id,
            digest,
            said,
            act,
        };
        self.deciding.push_back(deciding);
        Ok((self.deciding.front().cloned()).filter(|_| self.deciding.len() == 1))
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
                if let (Some(_), Act::Raise(raising)) = (done.thread, &was.act) {
                    let comments = comments.filter(|c| c.sources().contains(&raising.file));
                    if let Some(comments) = comments {
                        then.effects.extend(read_back(comments.reread()));
                    }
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

/// What a thread to fix `decision` says.
fn to_fix(decision: &Decision) -> String {
    let mut out = decision.says.clone();
    if let Some(wrong) = &decision.wrong {
        let _ = write!(out, "\n\nIf it goes in as is: {wrong}");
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
                let _ = write!(out, "\n\nSee also {path}:{first}-{last}{side}");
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
                thread: thread(Raise::Fix, "fix").or_else(|| thread(Raise::Ask, "ask")),
                sent,
            })
        })?;
        Some(Self(marks))
    }
}
