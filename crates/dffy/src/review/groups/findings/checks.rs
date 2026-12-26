//! Having a change checked: what can be, the run in which an agent reviews
//! it and its answer, which dffy reads, and what's kept of which checks were
//! made, by whom and of which code. A run goes the steps of one that reads a
//! change ([`super::super`]), and beside it. A session that's handed a check
//! gives what it found with `dffy findings apply`, which keeps the same.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Instant, SystemTime};

use super::super::answer::closing;
use super::super::decisions::raised::{Pinned, Raised};
use super::super::decisions::{Kind, LeftOut};
use super::super::kept::{self, Kept};
use super::super::readers::{Asks, run_of};
use super::super::request::{Prepared, Reading};
use super::super::took::Took;
use super::super::{Ask, Subject, hash};
use super::{Added, Files, request};
use crate::plugin::agent::{self, Agent, Said, Used};
use crate::plugin::json::{self, Value};
use crate::review;
use crate::review::finding::{self, Answer, Answered, Check, Report};
use crate::review::model::text::one_line;
use crate::review::session::{Effect, plural};

/// What's to be checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Wanted {
    /// What it's called in the list, and kept as.
    pub name: String,
    /// Those of dffy's own five that it's for, unless it `says` otherwise.
    pub checks: Vec<Check>,
    /// The user's skill, command or sentence, as an agent gets it.
    pub says: Option<String>,
    /// All of the change shown without one.
    pub part: Option<Part>,
    /// The change shown is a piece of a larger one.
    pub piece: bool,
}

/// Some files of a change to check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Part {
    /// What it's called, unless it's what changed since the last check.
    pub title: Option<String>,
    pub paths: Vec<String>,
}

/// What checks everything is called.
pub(crate) const EVERYTHING: &str = "everything";

/// The most characters a name before what's to check has.
const MAX_NAME: usize = 32;

impl Wanted {
    fn own(name: &str, checks: Vec<Check>) -> Self {
        Self {
            name: name.to_owned(),
            checks,
            says: None,
            part: None,
            piece: false,
        }
    }

    /// The one that `line` says, as a `review-with` line or typed: what to
    /// check, or a name, a colon and that.
    pub(crate) fn said(line: &str) -> Option<Self> {
        let line = line.trim();
        let named = line.split_once(": ").filter(|(name, _)| {
            let words = name.split_whitespace().count();
            (1..=3).contains(&words) && !name.starts_with('/') && name.chars().count() <= MAX_NAME
        });
        let (name, says) = named.unwrap_or((line, line));
        let says = says.trim();
        (!says.is_empty()).then(|| Self {
            name: one_line(name.trim()),
            checks: Vec::new(),
            says: Some(says.to_owned()),
            part: None,
            piece: false,
        })
    }

    /// Whether it's to say what of what was asked for is done: what checks
    /// everything, or whether the change is wrong. Not of a part or a piece,
    /// which wasn't asked to do all of it.
    pub(super) fn answers_asked(&self) -> bool {
        let part = self.part.as_ref().is_some_and(|part| part.title.is_some());
        let part = part || self.piece;
        !part && (self.checks.contains(&Check::Wrong) || self.name == EVERYTHING)
    }

    /// Whether it's of the files that changed since the last check alone.
    pub(crate) fn is_again(&self) -> bool {
        self.part.as_ref().is_some_and(|part| part.title.is_none())
    }

    /// What it looks for, for the list.
    pub(crate) fn looks_for(&self) -> String {
        match (&self.says, &self.checks[..]) {
            (Some(says), _) if *says == self.name => String::new(),
            (Some(says), _) => one_line(says),
            (None, [one]) => request::asks(one).to_owned(),
            (None, all) => {
                let names: Vec<&str> = all.iter().map(Check::name).collect();
                names.join(", ")
            }
        }
    }
}

/// What can be checked: everything, each of the five alone, then those of
/// the user's `review-with`, of which one named as one of these takes its
/// place.
pub(crate) fn choices(review_with: &[String]) -> Vec<Wanted> {
    let five = || Check::OWN.to_vec();
    let mut out = vec![Wanted::own(EVERYTHING, five())];
    out.extend(five().into_iter().map(|of| {
        let name = of.name().to_owned();
        Wanted::own(&name, vec![of])
    }));
    for wanted in review_with.iter().filter_map(|line| Wanted::said(line)) {
        let same = |of: &&mut Wanted| of.name.to_lowercase() == wanted.name.to_lowercase();
        match out.iter_mut().find(same) {
            Some(of) => of.says = wanted.says,
            None => out.push(wanted),
        }
    }
    out
}

/// What was checked of a diff, and what came of what was asked for.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Checked {
    /// The last of each, the newest last.
    pub runs: Vec<Ran>,
    pub asked: Option<AskedFor>,
    /// The suggestion to check it that the user turned down, by its reason.
    pub turned_down: Option<String>,
}

/// A check that was made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Ran {
    /// [`Wanted::name`].
    pub what: String,
    /// The part of the change it was of.
    pub part: Option<String>,
    pub by: String,
    /// When, RFC 3339.
    pub at: String,
    pub took: Option<Took>,
    /// What changed in each file as it was checked, by path.
    pub files: HashMap<String, u64>,
    /// The files that aren't for an agent to read, by path.
    pub left_out: HashMap<String, LeftOut>,
    /// A few words each: what of the answer isn't used.
    pub dropped: Vec<String>,
}

/// What a reviewer says of what was asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AskedFor {
    pub by: String,
    pub from: From,
    rows: Vec<Raised>,
}

/// Where what was asked for was known from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum From {
    /// What the user asked their agent, or wrote down.
    Prompts,
    /// What whoever wrote the walkthrough says the user asked.
    Walkthrough,
    Description,
    Commits,
    /// Whoever reviewed it, which dffy told nothing of it.
    Reviewer,
}

impl From {
    const ALL: [(Self, &str); 5] = [
        (Self::Reviewer, "reviewer"),
        (Self::Prompts, "prompts"),
        (Self::Walkthrough, "walkthrough"),
        (Self::Description, "description"),
        (Self::Commits, "commits"),
    ];

    fn name(self) -> &'static str {
        let mut all = Self::ALL.into_iter();
        all.find(|(of, _)| *of == self).map_or("", |(_, name)| name)
    }
}

impl AskedFor {
    /// What `answered` says, each with its lines found in `files`: one whose
    /// lines aren't in the change isn't found, whatever is said of it, and
    /// what nobody asked for is left out without them.
    pub(super) fn of(answered: &[Answered], files: &Files, by: &str, from: From) -> Option<Self> {
        let at = review::timestamp(SystemTime::now());
        let rows = answered.iter().filter_map(|of| {
            let pinned = of.place.as_ref().and_then(|place| files.pin(place));
            let answer = match (of.answer, &pinned) {
                (Answer::Extra, None) => return None,
                (_, None) => Answer::Missing,
                (Answer::Missing, Some(_)) => Answer::Part,
                (answer, Some(_)) => answer,
            };
            let missing = of.missing.clone().filter(|_| answer != Answer::Done);
            let id = format!("asked {:016x}", hash(of.asked.to_lowercase().as_bytes()));
            let raised = Raised::other(
                Kind::Asked(answer),
                (id, by.to_owned()),
                (of.asked.clone(), missing),
                pinned.into_iter().collect(),
            );
            Some(Raised {
                at: at.clone(),
                ..raised
            })
        });
        let rows: Vec<Raised> = rows.take(finding::MOST_ASKED).collect();
        (!rows.is_empty()).then(|| Self {
            by: by.to_owned(),
            from,
            rows,
        })
    }

    pub(super) fn rows(&self) -> &[Raised] {
        &self.rows
    }

    fn answers(&self) -> impl Iterator<Item = (Answer, &Raised)> {
        self.rows.iter().filter_map(|row| match row.kind {
            Kind::Asked(answer) => Some((answer, row)),
            Kind::Decision | Kind::Found(_) => None,
        })
    }

    /// What's still to do of it, in its words.
    pub(crate) fn left(&self) -> impl Iterator<Item = &str> {
        let left = |answer| matches!(answer, Answer::Missing | Answer::Part);
        let rows = self.answers().filter(move |(answer, _)| left(*answer));
        rows.map(|(_, row)| row.says.as_str())
    }

    /// Takes in what a check of some of the change's files `says` of it, in
    /// place of what's known of the same.
    fn update(&mut self, says: Self) {
        for new in says.rows {
            match self.rows.iter().position(|row| row.id == new.id) {
                Some(at) => self.rows[at] = new,
                None if self.rows.len() < finding::MOST_ASKED => self.rows.push(new),
                None => {}
            }
        }
    }
}

impl Checked {
    /// The last check that was made.
    pub(crate) fn last(&self) -> Option<&Ran> {
        self.runs.last()
    }

    /// The last check of all of the change for `what`.
    pub(crate) fn whole(&self, what: &str) -> Option<&Ran> {
        let mut runs = self.runs.iter();
        runs.rfind(|ran| ran.part.is_none() && ran.what == what)
    }

    /// The checks that say what was checked: the last for everything, or
    /// without one, each there is.
    pub(crate) fn telling(&self) -> Vec<&Ran> {
        match self.whole(EVERYTHING) {
            Some(whole) => vec![whole],
            None => self.runs.iter().collect(),
        }
    }

    /// What [`Checked::telling`] left out, as agents aren't to read it: `2
    /// docs, 1 credential file`.
    pub(crate) fn left_out(&self) -> Option<String> {
        let telling = self.telling().into_iter();
        let files: HashMap<&String, LeftOut> = telling
            .flat_map(|ran| &ran.left_out)
            .map(|(path, what)| (path, *what))
            .collect();
        let what: Vec<LeftOut> = files.into_values().collect();
        (!what.is_empty()).then(|| LeftOut::words(&what).join(", "))
    }

    /// Takes in check `ran`, and what's said of what was `asked`: of all of
    /// the change, or of `some` of it, which can't say what's missing.
    fn take_in(&mut self, ran: Option<Ran>, asked: Option<AskedFor>, some: bool) {
        if let Some(mut ran) = ran {
            let earlier = |of: &Ran| of.what == ran.what && of.part == ran.part;
            // Of what changed since alone, the rest is as it was checked.
            if let Some(at) = self.runs.iter().position(earlier) {
                let was = self.runs.remove(at);
                for (path, hash) in was.files {
                    if !ran.left_out.contains_key(&path) {
                        ran.files.entry(path).or_insert(hash);
                    }
                }
                for (path, what) in was.left_out {
                    if !ran.files.contains_key(&path) {
                        ran.left_out.entry(path).or_insert(what);
                    }
                }
            }
            self.runs.push(ran);
        }
        let Some(mut asked) = asked else {
            return;
        };
        if some {
            asked
                .rows
                .retain(|row| row.kind != Kind::Asked(Answer::Missing));
        }
        match &mut self.asked {
            Some(was) if some => was.update(asked),
            was if !asked.rows.is_empty() => *was = Some(asked),
            _ => {}
        }
    }
}

impl Kept for Checked {
    const FILE: &str = "dffy/checked.json";

    fn fields(&self) -> Vec<(&'static str, Value)> {
        let runs = self.runs.iter().map(|ran| {
            let files = ran.files.iter().map(|(path, &file)| {
                kept::object(vec![
                    ("path", kept::string(path)),
                    ("hash", kept::hash(file)),
                ])
            });
            let mut fields = vec![
                ("what", kept::string(&ran.what)),
                ("files", Value::Array(files.collect())),
            ];
            if !ran.left_out.is_empty() {
                let left_out = ran.left_out.iter().map(|(path, what)| {
                    kept::object(vec![
                        ("path", kept::string(path)),
                        ("what", kept::string(what.name())),
                    ])
                });
                fields.push(("left_out", Value::Array(left_out.collect())));
            }
            fields.extend(ran.part.as_ref().map(|of| ("part", kept::string(of))));
            fields.extend(ran.took.as_ref().map(|took| ("took", took.value())));
            fields.extend(kept::answered(&ran.by, None, &ran.at, &ran.dropped));
            kept::object(fields)
        });
        let mut out = vec![("runs", Value::Array(runs.collect()))];
        if let Some(asked) = &self.asked {
            let rows = asked.rows.iter().map(|of| {
                let answer = match of.kind {
                    Kind::Asked(answer) => answer.name(),
                    Kind::Decision | Kind::Found(_) => "",
                };
                let mut fields = vec![
                    ("id", kept::string(&of.id)),
                    ("asked", kept::string(&of.says)),
                    ("state", kept::string(answer)),
                    ("at", kept::string(&of.at)),
                ];
                let missing = of.wrong.as_ref();
                fields.extend(missing.map(|of| ("missing", kept::string(of))));
                fields.extend(of.proof.first().map(|of| ("code", of.value())));
                kept::object(fields)
            });
            let asked = vec![
                ("by", kept::string(&asked.by)),
                ("from", kept::string(asked.from.name())),
                ("rows", Value::Array(rows.collect())),
            ];
            out.push(("asked", kept::object(asked)));
        }
        let down = self.turned_down.as_ref();
        out.extend(down.map(|why| ("turned_down", kept::string(why))));
        out
    }

    fn decode(value: &Value) -> Option<Self> {
        let runs = kept::list(value, "runs", |ran| {
            let files = kept::list(ran, "files", |file| {
                Some((kept::text(file, "path")?, kept::read_hash(file)?))
            })?;
            let left_out = kept::list(ran, "left_out", |file| {
                let what = LeftOut::named(&kept::text(file, "what")?)?;
                Some((kept::text(file, "path")?, what))
            });
            Some(Ran {
                left_out: left_out.unwrap_or_default().into_iter().collect(),
                what: kept::text(ran, "what")?,
                part: kept::text(ran, "part"),
                by: kept::text(ran, "agent")?,
                at: kept::text(ran, "at")?,
                took: ran.get("took").and_then(Took::decode),
                files: files.into_iter().collect(),
                dropped: kept::dropped(ran)?,
            })
        })?;
        let asked = value.get("asked").and_then(|asked| {
            let by = kept::text(asked, "by")?;
            let from = kept::text(asked, "from")?;
            let mut all = From::ALL.into_iter();
            Some(AskedFor {
                from: all.find(|(_, name)| *name == from)?.0,
                rows: kept::list(asked, "rows", |row| {
                    let answer = Answer::named(&kept::text(row, "state")?)?;
                    let code = row.get("code").and_then(Pinned::decode);
                    let raised = Raised::other(
                        Kind::Asked(answer),
                        (kept::text(row, "id")?, by.clone()),
                        (kept::text(row, "asked")?, kept::text(row, "missing")),
                        code.into_iter().collect(),
                    );
                    Some(Raised {
                        at: kept::text(row, "at").unwrap_or_default(),
                        ..raised
                    })
                })?,
                by,
            })
        });
        Some(Self {
            runs,
            asked,
            turned_down: kept::text(value, "turned_down"),
        })
    }
}

impl Subject {
    /// What was checked of it, as [`Subject::kept`] reads its groups.
    pub(crate) fn kept_checked(&self) -> Result<Checked, String> {
        Ok(self.read()?.unwrap_or_default())
    }

    /// Keeps that check `ran` of it, with what it says of what was `asked`,
    /// which is `some` of it when it wasn't of all of the change.
    pub(crate) fn keep_checked(
        &self,
        ran: Option<Ran>,
        asked: Option<AskedFor>,
        some: bool,
    ) -> Result<(), String> {
        self.keep_of_checked(|checked| checked.take_in(ran, asked, some))
    }

    /// Keeps that the user turned down the suggestion to check it that has
    /// the reason `why`.
    pub(crate) fn turn_down_check(&self, why: String) -> Result<(), String> {
        self.keep_of_checked(|checked| checked.turned_down = Some(why))
    }

    fn keep_of_checked(&self, change: impl FnOnce(&mut Checked)) -> Result<(), String> {
        let Some(dir) = &self.store else {
            return Ok(());
        };
        let path = dir.join(Checked::FILE);
        let updated = kept::update(&path, self.kept_as(), |kept| {
            let mut checked = kept.map(|(checked, _)| checked).unwrap_or_default();
            change(&mut checked);
            checked
        });
        updated.map(drop)
    }

    /// The file that what was checked is kept in, outside no git directory.
    pub(crate) fn checked_file(repo: &dffy_core::git::Repo) -> Option<PathBuf> {
        Some(review::shared_dir(repo)?.join(Checked::FILE))
    }

    /// What names it, for `dffy findings apply` to keep a check as its.
    pub(crate) fn name(&self) -> &str {
        &self.key
    }
}

/// The run that checks a change, one at a time.
#[derive(Default)]
pub(crate) struct Checking {
    run: Option<Run>,
    /// What it's still to ask.
    asks: Vec<Ask>,
    /// The diff the last run was of, and why it gave nothing.
    failed: Option<(Subject, String)>,
}

struct Run {
    id: u64,
    subject: Subject,
    wanted: Wanted,
    from: From,
    /// The comments file that what it finds goes in, and the branch there.
    file: PathBuf,
    branch: Option<String>,
    stage: Stage,
    agent: Option<Agent>,
    started: Instant,
    heard: Instant,
}

enum Stage {
    /// The diff is read; the flag stops that.
    Reading(Arc<AtomicBool>),
    Asked(Box<Asks>),
    /// What it found is being written, which nothing stops.
    Taking,
}

impl Run {
    fn name(&self) -> &str {
        self.agent.as_ref().map_or("the agent", |a| a.name.as_str())
    }
}

/// What's being checked, and how far that is.
pub(crate) struct Going<'a> {
    pub wanted: &'a Wanted,
    pub subject: &'a Subject,
    /// Once the plugin said which.
    pub agent: Option<&'a str>,
    /// What it's doing: `reading the changes`, or what the agent says.
    pub step: Option<String>,
    pub started: Instant,
    pub heard: Instant,
}

impl Checking {
    /// Starts run `id` to check `wanted` of `subject`, the findings going in
    /// `file` on `branch`.
    pub(crate) fn start(
        &mut self,
        id: u64,
        (subject, wanted): (Subject, Wanted),
        (file, branch): (PathBuf, Option<String>),
        (description, from): (Option<String>, From),
    ) -> Reading {
        let stop = Arc::new(AtomicBool::new(false));
        let reading = Reading::new(Arc::clone(&stop), description, None);
        let reading = reading.reviewing(request::review(&wanted));
        let now = Instant::now();
        self.failed = None;
        self.run = Some(Run {
            id,
            subject,
            wanted,
            from,
            file,
            branch,
            stage: Stage::Reading(stop),
            agent: None,
            started: now,
            heard: now,
        });
        reading
    }

    /// Run `id` read the diff, or couldn't: the asks to make are
    /// [`Checking::take_asks`]'.
    pub(crate) fn ask(&mut self, id: u64, prepared: Result<Prepared, String>) -> Vec<Effect> {
        let Some(run) = self.run.as_mut().filter(|run| run.id == id) else {
            return Vec::new();
        };
        match prepared {
            Ok(prepared) => {
                let mut asks = Asks::new(prepared);
                self.asks = asks.next(id);
                run.stage = Stage::Asked(Box::new(asks));
                vec![Effect::Redraw]
            }
            Err(why) => self.fail(why),
        }
    }

    pub(crate) fn take_asks(&mut self) -> Vec<Ask> {
        std::mem::take(&mut self.asks)
    }

    /// Whether ask `id` is one of the run's.
    pub(crate) fn runs(&self, id: u64) -> bool {
        let (run, _) = run_of(id);
        self.run.as_ref().is_some_and(|of| of.id == run)
    }

    pub(crate) fn busy(&self) -> bool {
        self.run.is_some()
    }

    /// Whether agents are at it, whose words are paid for.
    pub(crate) fn is_asking(&self) -> bool {
        let stage = self.run.as_ref().map(|run| &run.stage);
        matches!(stage, Some(Stage::Asked(_)))
    }

    /// What the run is at.
    pub(crate) fn going(&self) -> Option<Going<'_>> {
        let run = self.run.as_ref()?;
        Some(Going {
            wanted: &run.wanted,
            subject: &run.subject,
            agent: run.agent.as_ref().map(|agent| agent.name.as_str()),
            step: match &run.stage {
                Stage::Reading(_) => Some("reading the changes".to_owned()),
                Stage::Asked(asks) => asks.step(),
                Stage::Taking => Some("keeping what it found".to_owned()),
            },
            started: run.started,
            heard: run.heard,
        })
    }

    /// Why the last check of `subject` gave nothing.
    pub(crate) fn failed(&self, subject: &Subject) -> Option<&str> {
        let (of, why) = self.failed.as_ref()?;
        (of == subject).then_some(why.as_str())
    }

    /// Something was heard of ask `id`, and what that used, if it says so.
    pub(crate) fn heard(&mut self, id: u64, used: Option<Used>) {
        let (_, number) = run_of(id);
        let Some(run) = &mut self.run else {
            return;
        };
        run.heard = Instant::now();
        if let (Stage::Asked(asks), Some(used)) = (&mut run.stage, used) {
            asks.use_up(number, used);
        }
    }

    /// Ask `id` was stopped at its turns: what it was still to read isn't
    /// checked.
    pub(crate) fn out_of_turns(&mut self, id: u64) {
        let (_, number) = run_of(id);
        if let Some(Stage::Asked(asks)) = self.run.as_mut().map(|run| &mut run.stage) {
            asks.out_of_turns(number);
        }
    }

    /// What the plugin said of ask `id`. What's to be taken of the answers is
    /// the frontend's to, on another thread, for [`Checking::taken`].
    pub(crate) fn said(&mut self, id: u64, said: Said) -> (Option<Taking>, Vec<Effect>) {
        let (_, number) = run_of(id);
        let Some(run) = &mut self.run else {
            return (None, Vec::new());
        };
        run.heard = Instant::now();
        let Stage::Asked(asks) = &mut run.stage else {
            return (None, Vec::new());
        };
        match said {
            Said::Asking(agent) => run.agent = Some(agent),
            Said::Progress(progress) => asks.progress(number, progress),
            Said::NotInstalled => {
                let why = format!("{} (see docs/plugins.md)", agent::missing());
                return (None, self.fail(why));
            }
            Said::Checks(_) => {}
            Said::Answered(answer) => {
                asks.end(number, answer.map(|answer| answer.text));
                if !asks.ended() {
                    self.asks = asks.next(run.id);
                } else if let Some(why) = asks.failed() {
                    let why = why.to_owned();
                    return (None, self.fail(why));
                } else if let Stage::Asked(asks) = std::mem::replace(&mut run.stage, Stage::Taking)
                {
                    let taking = Taking {
                        took: Took::new((run.started.elapsed(), None), &asks.used()),
                        asks,
                        by: run.name().to_owned(),
                        subject: run.subject.clone(),
                        wanted: run.wanted.clone(),
                        from: run.from,
                        file: run.file.clone(),
                        branch: run.branch.clone(),
                    };
                    return (Some(taking), vec![Effect::Redraw]);
                }
            }
        }
        (None, vec![Effect::Redraw])
    }

    /// What the run found is written, or couldn't be.
    pub(crate) fn taken(&mut self, id: u64, taken: Result<Taken, String>) -> Vec<Effect> {
        if !self.runs(id) {
            return Vec::new();
        }
        match taken {
            Err(why) => self.fail(why),
            Ok(Taken { words, failure }) => {
                self.run = None;
                let failure = failure.map(Effect::Fail);
                let said = std::iter::once(Effect::Say(words));
                said.chain(failure).chain([Effect::Redraw]).collect()
            }
        }
    }

    /// Stops the run, unless what it found is being written. What it was
    /// still to say is lost, as a reviewer says what it found at the end.
    pub(crate) fn stop(&mut self) -> Vec<Effect> {
        let Some(run) = self.run.take() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        match &run.stage {
            Stage::Reading(stop) => stop.store(true, Ordering::Relaxed),
            Stage::Asked(asks) => {
                self.asks.clear();
                out.push(Effect::StopAgents(asks.going(run.id)));
            }
            Stage::Taking => {
                self.run = Some(run);
                return vec![Effect::Say("keeping what it found…".to_owned())];
            }
        }
        out.push(Effect::Say("stopped the check".to_owned()));
        out.push(Effect::Redraw);
        out
    }

    fn fail(&mut self, why: String) -> Vec<Effect> {
        let Some(run) = self.run.take() else {
            return Vec::new();
        };
        self.asks.clear();
        self.failed = Some((run.subject, why.clone()));
        vec![Effect::Fail(why), Effect::Redraw]
    }
}

/// A check's answers, to take.
pub(crate) struct Taking {
    asks: Box<Asks>,
    by: String,
    subject: Subject,
    wanted: Wanted,
    from: From,
    file: PathBuf,
    branch: Option<String>,
    took: Took,
}

/// What came of a check.
#[derive(Debug)]
pub(crate) struct Taken {
    words: String,
    /// What isn't kept of it, and why.
    failure: Option<String>,
}

impl Taken {
    /// What isn't kept of it, and why.
    pub(crate) fn failures(self) -> Vec<String> {
        self.failure.into_iter().collect()
    }
}

impl Taking {
    /// Reads the answers, starts the threads of what they found and keeps
    /// that it was checked; why there's none. It waits for the locks of the
    /// files it writes, so it's work for another thread than one that draws.
    pub(crate) fn take(self) -> Result<Taken, String> {
        let readers = &self.asks.readers;
        let shares = &self.asks.described.shares;
        let (mut told, mut read, mut unended) = (Told::default(), HashSet::new(), 0);
        for reader in readers {
            let answer = reader.end.as_ref().and_then(|end| end.as_ref().ok());
            let said = answer.map(|answer| Told::read(answer)).unwrap_or_default();
            if said.ended && !reader.out_of_turns {
                read.extend(shares.get(reader.share).into_iter().flatten());
            } else {
                unended += 1;
            }
            told = told.and(said);
        }
        let mut files = self.asks.described.files.clone();
        let left_out = self.asks.described.withheld.clone();
        files.retain(|path, _| !left_out.contains_key(path));
        let unread = self.asks.described.to_read.iter();
        let unread = unread.filter(|path| !read.contains(path) && files.remove(*path).is_some());
        let unread = unread.count();
        // One that didn't end may be the one that would have found it.
        let all = (unended == 0).then_some(readers.len());
        let unread = (unread > 0).then(|| {
            let files = plural(unread, "file");
            let why = match (unended, readers.len()) {
                (0, _) => String::new(),
                (_, 1) => format!(": {} didn't finish", self.by),
                (n, of) => format!(": {n} of {of} readers didn't finish"),
            };
            format!("{files} not checked{why}")
        });
        if !told.ended {
            return Err(format!(
                "{}'s answer isn't what it was asked for: it has no JSON line of what it found",
                self.by
            ));
        }
        let described = self.asks.described;
        let held = Files {
            held: described.held,
        };
        let mut dropped = told.dropped();
        let (mut found, mut elsewhere) = (Vec::new(), 0);
        for one in &told.report.findings {
            match held.comments(std::slice::from_ref(one), &self.by) {
                Ok(comments) => found.extend(comments),
                Err(_) => elsewhere += 1,
            }
        }
        if elsewhere > 0 {
            let words = plural(elsewhere, "problem");
            dropped.push(format!("{words} with no line of the change to show"));
        }
        let added = held.add(found, &self.file, self.branch.as_deref())?;
        let (asked, unsure) = settled(told.report.asked, all);
        if unsure > 0 {
            dropped.push(format!(
                "{} asked for that not every reader looked for",
                plural(unsure, "thing")
            ));
        }
        let asked = AskedFor::of(&asked, &held, &self.by, self.from);
        let some = self.wanted.part.is_some() || self.wanted.piece;
        let left = asked.as_ref().filter(|_| !some);
        let left = left.map_or(0, |asked| asked.left().count());
        let mut words = said(&self.by, &self.wanted.name, (added, left));
        if let Some(unread) = &unread {
            let _ = write!(words, " · {unread}");
        }
        if !dropped.is_empty() {
            let _ = write!(words, " · not used: {}", dropped.join(", "));
        }
        if !left_out.is_empty() {
            let what: Vec<LeftOut> = left_out.values().copied().collect();
            let _ = write!(words, " · {} left out", LeftOut::words(&what).join(", "));
        }
        dropped.extend(unread);
        let mut took = self.took;
        took.read = Some((described.lines, described.shares.len()));
        let ran = Ran {
            what: self.wanted.name,
            part: self.wanted.part.and_then(|part| part.title),
            by: self.by,
            at: review::timestamp(SystemTime::now()),
            took: Some(took),
            files,
            left_out,
            dropped,
        };
        let kept = self.subject.keep_checked(Some(ran), asked, some);
        Ok(Taken {
            words,
            failure: kept
                .err()
                .map(|why| format!("that it was checked isn't kept: {why}")),
        })
    }
}

/// `claude checked for everything: 2 problems · 1 thing asked for isn't done`.
fn said(by: &str, what: &str, (added, left): (Added, usize)) -> String {
    let before = added.again + added.done;
    let found = match (added.new, before) {
        (0, 0) => None,
        (0, _) => Some("no new problems".to_owned()),
        (new, 0) => Some(plural(new, "problem")),
        (new, before) => Some(format!("{}, {before} known before", plural(new, "problem"))),
    };
    let left = (left > 0).then(|| {
        let isnt = if left == 1 { "isn't" } else { "aren't" };
        format!("{} asked for {isnt} done", plural(left, "thing"))
    });
    let both: Vec<String> = found.into_iter().chain(left).collect();
    let found = if both.is_empty() {
        "nothing to report".to_owned()
    } else {
        both.join(" · ")
    };
    format!("{by} checked for {what}: {found}")
}

/// What several readers of a change, each of some of its files, answer of
/// what was asked for: one is missing only where each of the `readers` says
/// that it is, and never where one of them didn't finish, which is `None`.
/// And how many are left out, as only some do.
fn settled(all: Vec<Answered>, readers: Option<usize>) -> (Vec<Answered>, usize) {
    let mut out: Vec<(Answered, usize)> = Vec::new();
    for one in all {
        let same = |of: &&mut (Answered, usize)| of.0.asked.eq_ignore_ascii_case(&one.asked);
        let Some((was, times)) = out.iter_mut().find(same) else {
            out.push((one, 1));
            continue;
        };
        *times += 1;
        if one.answer > was.answer {
            *was = one;
        }
    }
    let all = out.len();
    let everyone = |times: usize| readers.is_some_and(|readers| times >= readers);
    out.retain(|(one, times)| one.answer != Answer::Missing || everyone(*times));
    let unsure = all - out.len();
    (out.into_iter().map(|(one, _)| one).collect(), unsure)
}

/// What an answer reports, found in it wherever its JSON is.
#[derive(Debug, Default)]
struct Told {
    report: Report,
    /// It said that it reports something, or nothing.
    ended: bool,
    /// How many problems, and other things, have a part missing.
    unfinished: usize,
}

impl Told {
    fn read(text: &str) -> Self {
        let mut out = Self::default();
        let mut rest = text.as_bytes();
        while let Some(start) = rest.iter().position(|&b| b == b'{') {
            rest = &rest[start..];
            let object = rest[1..].trim_ascii_start().starts_with(b"\"");
            let end = object.then(|| closing(rest)).flatten();
            let value = end.and_then(|end| json::parse(&rest[..end]).ok());
            let taken = value.is_some_and(|value| out.take(&value));
            rest = &rest[if taken { end.unwrap_or(1) } else { 1 }..];
        }
        out
    }

    /// Takes `value` if it's something reported.
    fn take(&mut self, value: &Value) -> bool {
        if let Some(Value::Array(all)) = value.get("findings") {
            self.ended = true;
            for of in all {
                self.take(of);
            }
            return true;
        }
        let (asked, found) = (value.get("asked").is_some(), value.get("check").is_some());
        if !asked && !found {
            return false;
        }
        self.ended = true;
        let value = finding::tidied(value);
        let at = self.report.findings.len() + 1;
        let read = if asked {
            finding::answered(&value).map(|of| self.report.asked.push(of))
        } else {
            finding::given(at, &value).map(|of| self.report.findings.push(of))
        };
        self.unfinished += usize::from(read.is_err());
        true
    }

    fn and(mut self, other: Self) -> Self {
        self.report.findings.extend(other.report.findings);
        self.report.asked.extend(other.report.asked);
        self.ended |= other.ended;
        self.unfinished += other.unfinished;
        self
    }

    fn dropped(&self) -> Vec<String> {
        let n = self.unfinished;
        let words = format!("{} with a part missing", plural(n, "line"));
        (n > 0).then_some(words).into_iter().collect()
    }
}

#[cfg(test)]
mod tests;
