//! Checks: the user's own commands for a repository, such as its build,
//! tests and lint, run on the code a diff shows to say whether it passes
//! them. They come from git's config, `dffy.check`, and never from a file
//! of the working tree ([`Repo::trusted_config`]), so a branch under review
//! can't name one. Running them still runs the branch's code, so the user
//! is asked first ([`Ready`]).
//!
//! A result says which code it's of ([`Code`]) and is kept with it. It
//! holds while the diff's new side is that code, and again once it's that
//! again; on any other, the check hasn't run since the code changed.
//!
//! A frontend shows and runs them so, with one [`Checks`]:
//!
//! 1. [`Checks::reading`] when it opens on them, and each time its list of
//!    changes is read again. It gives a [`Reading`] for a thread of its
//!    own, and what that read goes to [`Checks::show`].
//! 2. [`Checks::listed`] is the checks to list, and [`Checks::state`] what
//!    to say of each. [`Checks::unsettle`] once the code may be other code,
//!    until it's read again.
//! 3. On the key that runs them, [`Checks::ready`]: why they can't run, a
//!    [`Go`], or an [`Ask`] to put to the user, whose yes makes one.
//! 4. [`Checks::start`] with it. What happens from there comes as [`Said`],
//!    on other threads, for [`Checks::said`]. After [`Said::Over`] it reads
//!    again, as in step 1, as a check may have changed the code itself.
//! 5. [`Checks::stop`] on the key that stops them. Dropping the [`Checks`]
//!    stops them too, and so does dffy's end, however it ends.

mod code;
mod command;
mod kept;
mod run;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use dffy_core::git::{Repo, Snapshot};

use self::code::Code;
pub(crate) use self::command::Check;
use self::kept::Agreed;
pub(crate) use self::run::{COMMAND, Outcome, Output, serve};
use self::run::{Launch, Stop};
use crate::ours::Ours;
use crate::review;

/// The setting that names them, in git's config.
pub(crate) const SETTING: &str = "dffy.check";

/// How long after one [`Said::Wrote`] the next may come.
const WROTE: Duration = Duration::from_millis(100);

/// The checks of a repository.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Configured {
    pub checks: Vec<Check>,
    /// The config files that could name some and aren't asked, as they're
    /// in the working tree.
    pub left_out: Vec<PathBuf>,
}

impl Configured {
    /// The checks git's config names for `repo` now.
    pub(crate) fn read(repo: &Repo) -> Result<Self, String> {
        // Two paths compared outside git.
        if repo.git_dir().is_none() {
            return Ok(Self::default());
        }
        let config = (repo.trusted_config(SETTING))
            .map_err(|e| format!("can't read git's config for {SETTING}: {e}"))?;
        Ok(Self {
            checks: command::parse(&config.values),
            left_out: config.left_out,
        })
    }

    #[cfg(test)]
    pub(crate) fn parse(values: &[&str], left_out: &[&str]) -> Self {
        let values: Vec<_> = values.iter().map(|v| (*v).into()).collect();
        Self {
            checks: command::parse(&values),
            left_out: left_out.iter().map(PathBuf::from).collect(),
        }
    }
}

/// What a check came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Ran {
    /// [`Check::command`].
    pub command: String,
    pub outcome: Outcome,
    pub took: Duration,
    /// When it ended, RFC 3339.
    pub at: String,
    pub output: Output,
    /// What it ran on; `None` when the code changed as it ran.
    code: Option<Code>,
}

/// What a run needs from outside the repository.
#[derive(Clone)]
pub(crate) struct Setup {
    launch: Launch,
    /// The state directory, where it's kept what the user agreed to and
    /// which results are this dffy's own.
    state: Option<PathBuf>,
}

impl Setup {
    pub(crate) fn new(state: Option<&Path>) -> Self {
        Self {
            launch: run::launch(),
            state: state.map(Path::to_owned),
        }
    }

    fn agreed(&self) -> Option<PathBuf> {
        Some(self.state.as_ref()?.join("checks.json"))
    }
}

/// [`Checks::reading`]'s work.
pub(crate) struct Reading {
    repo: Repo,
    /// The diff's sides, `None` outside git.
    sides: Option<[Snapshot; 2]>,
    setup: Setup,
}

/// What [`Reading::read`] found.
pub(crate) struct Look {
    /// The checks, or why they can't be read.
    checks: Result<Vec<Check>, String>,
    sides: Option<[Snapshot; 2]>,
    /// The working tree's root, or why they can't run there.
    root: Result<PathBuf, String>,
    /// The code the diff shows; `None` when it can't be told.
    code: Option<Code>,
    kept: Vec<Ran>,
    /// Why there's less than there should be.
    failures: Vec<String>,
    agreed: Agreed,
    /// The user agreed to run all of them.
    all_agreed: bool,
}

impl Reading {
    /// It scans the working tree, as listing uncommitted changes does,
    /// unless there are no checks.
    pub(crate) fn read(self) -> Look {
        let Self { repo, sides, setup } = self;
        let checks = Configured::read(&repo).map(|configured| configured.checks);
        let mut look = Look {
            checks: checks.clone(),
            sides,
            root: Err("there are no checks".to_owned()),
            code: None,
            kept: Vec::new(),
            failures: checks.as_ref().err().cloned().into_iter().collect(),
            agreed: Agreed::new(&repo, setup.agreed().as_deref()),
            all_agreed: false,
        };
        let Some(checks) = checks.ok().filter(|checks| !checks.is_empty()) else {
            return look;
        };
        look.all_agreed = look.agreed.all(&checks);
        look.root = code::root(&repo, sides);
        if let Some([_, new]) = sides {
            match Code::of(&repo, new) {
                Ok(code) => look.code = Some(code),
                Err(e) => (look.failures).push(format!("can't tell what the checks ran on: {e}")),
            }
        }
        match kept::results(&repo, &Ours::of(&repo, setup.state.as_deref())) {
            Ok(kept) => look.kept = kept,
            Err(e) => look.failures.push(e),
        }
        (look.kept).retain(|ran| checks.iter().any(|check| check.command == ran.command));
        look
    }
}

/// Whether the checks may run now, and what it takes.
pub(crate) enum Ready {
    Go(Go),
    Ask(Ask),
}

/// The checks to ask the user about: some of them, or the repository, are
/// new to them.
#[derive(Debug)]
pub(crate) struct Ask(Go);

impl Ask {
    /// Where they run.
    pub(crate) fn root(&self) -> &Path {
        &self.0.root
    }

    pub(crate) fn checks(&self) -> &[Check] {
        &self.0.checks
    }

    /// The user said yes, to just these.
    pub(crate) fn yes(self) -> Go {
        Go {
            newly: true,
            ..self.0
        }
    }
}

/// The user's leave to run these checks.
#[derive(Debug)]
pub(crate) struct Go {
    root: PathBuf,
    checks: Vec<Check>,
    sides: Option<[Snapshot; 2]>,
    agreed: Agreed,
    /// The user just agreed, which is to be kept.
    newly: bool,
}

/// What happened in a run.
#[derive(Debug)]
pub(crate) enum Said {
    /// The check at this index of the run's started.
    Started(usize, Instant),
    /// It printed something; not said of everything it prints.
    Wrote,
    /// It ended.
    Ended(Box<Ran>),
    /// Something couldn't be kept, for this reason.
    Unkept(String),
    /// The run is over, or couldn't start, for this reason.
    Over(Result<(), String>),
}

/// What to say of a check.
#[derive(Debug)]
pub(crate) enum State<'a> {
    /// It hasn't run, as far as dffy knows.
    NotRun,
    /// Its turn is to come in the run going.
    Waiting,
    /// Since when, and the last line it printed, which may hold anything.
    Running(Instant, String),
    /// What it came to on the code the diff shows.
    Ran(&'a Ran),
    /// It hasn't run since the code changed; what it came to before.
    Old(&'a Ran),
    /// What it came to, until it's read whether that's of the code the diff
    /// shows.
    Unsure(&'a Ran),
}

/// A repository's checks, what they came to, and the run going.
pub(crate) struct Checks {
    setup: Setup,
    look: Option<Look>,
    /// The code is still what it was as that was read, as far as dffy
    /// knows.
    settled: bool,
    reading: Pending,
    run: Option<Run>,
    /// What each check came to last in this dffy, if it ran.
    ran: Vec<Ran>,
}

/// Whether a [`Reading`] is out.
#[derive(PartialEq, Eq)]
enum Pending {
    None,
    Out,
    /// And what it reads may have changed since.
    Again,
}

struct Run {
    checks: Vec<Check>,
    /// The check running, or the last to.
    at: Option<(usize, Instant)>,
    /// How many ended.
    ended: usize,
    /// The last line the one running printed.
    line: Arc<Mutex<String>>,
    stop: Arc<Stop>,
}

impl Checks {
    pub(crate) fn new(setup: Setup) -> Self {
        Self {
            setup,
            look: None,
            settled: false,
            reading: Pending::None,
            run: None,
            ran: Vec::new(),
        }
    }

    /// What to read, on another thread, for the diff of `sides` in `repo`.
    /// `None` while that's under way already; [`Checks::show`] then says to
    /// read again.
    pub(crate) fn reading(&mut self, repo: &Repo, sides: Option<[Snapshot; 2]>) -> Option<Reading> {
        self.settled = false;
        if self.reading != Pending::None {
            self.reading = Pending::Again;
            return None;
        }
        self.reading = Pending::Out;
        Some(Reading {
            repo: repo.without_object_cache(),
            sides,
            setup: self.setup.clone(),
        })
    }

    /// Takes what was read: what to say of it, and whether to read again
    /// as what it reads changed meanwhile.
    pub(crate) fn show(&mut self, mut look: Look) -> (Vec<String>, bool) {
        let failures = std::mem::take(&mut look.failures);
        self.look = Some(look);
        let again = std::mem::replace(&mut self.reading, Pending::None) == Pending::Again;
        self.settled = !again;
        (failures, again)
    }

    /// The code may be other code now: what they came to isn't said of it
    /// before it's read again.
    pub(crate) fn unsettle(&mut self) {
        self.settled = false;
    }

    /// Whether they were read.
    pub(crate) fn read(&self) -> bool {
        self.look.is_some()
    }

    /// Whether what they say is so now.
    #[cfg(test)]
    fn known(&self) -> bool {
        self.read() && self.settled
    }

    pub(crate) fn listed(&self) -> &[Check] {
        let checks = self
            .look
            .as_ref()
            .and_then(|look| look.checks.as_ref().ok());
        checks.map_or(&[], Vec::as_slice)
    }

    /// What to say of `check`. While one runs, its time and its last line
    /// are its as of now: a frontend that shows them wakes itself to, once
    /// a second or so.
    pub(crate) fn state(&self, check: &Check) -> State<'_> {
        if let Some(run) = &self.run
            && let Some(i) = run.checks.iter().position(|c| c.command == check.command)
        {
            match run.at {
                Some((at, since)) if i == at && i == run.ended => {
                    let line = run.line.lock().unwrap_or_else(PoisonError::into_inner);
                    return State::Running(since, line.clone());
                }
                _ if i >= run.ended => return State::Waiting,
                _ => {}
            }
        }
        let code = self.look.as_ref().and_then(|look| look.code.as_ref());
        let kept = self.look.iter().flat_map(|look| &look.kept);
        // This dffy's last, so that of two as new, its own is taken.
        let results = || (kept.clone().chain(&self.ran)).filter(|r| r.command == check.command);
        // One that was stopped says nothing beside one that wasn't.
        let last = |of: &dyn Fn(&&Ran) -> bool| {
            let ended = |ran: &&Ran| of(ran) && ran.outcome != Outcome::Stopped;
            let ended = results().filter(ended).max_by_key(|ran| &ran.at);
            ended.or_else(|| results().filter(of).max_by_key(|ran| &ran.at))
        };
        let Some(any) = last(&|_| true) else {
            return State::NotRun;
        };
        if !self.settled {
            return State::Unsure(any);
        }
        let current = last(&|ran| code.is_some() && ran.code.as_ref() == code);
        current.map_or(State::Old(any), State::Ran)
    }

    /// Whether the checks may run now; why not, if they can't.
    pub(crate) fn ready(&self) -> Result<Ready, String> {
        let look = (self.look.as_ref()).ok_or("the checks aren't read yet")?;
        if self.busy() {
            return Err("the checks are running already".to_owned());
        }
        let checks = look.checks.clone()?;
        if checks.is_empty() {
            return Err(format!(
                "none set up: git config --add {SETTING} 'test: …' adds one"
            ));
        }
        let go = Go {
            root: look.root.clone()?,
            checks,
            sides: look.sides,
            agreed: look.agreed.clone(),
            newly: false,
        };
        Ok(if look.all_agreed {
            Ready::Go(go)
        } else {
            Ready::Ask(Ask(go))
        })
    }

    /// Runs the checks of `go` one after another in `repo`'s working tree.
    /// What happens goes to `tell`, on threads of the run's.
    pub(crate) fn start(
        &mut self,
        go: Go,
        repo: &Repo,
        tell: impl Fn(Said) + Send + Sync + 'static,
    ) -> Result<(), String> {
        if self.busy() {
            return Err("the checks are running already".to_owned());
        }
        if let Some(look) = self.look.as_mut().filter(|_| go.newly) {
            look.all_agreed = look.checks.as_ref() == Ok(&go.checks);
        }
        let run = Run {
            checks: go.checks.clone(),
            at: None,
            ended: 0,
            line: Arc::default(),
            stop: Arc::default(),
        };
        let runner = Runner {
            go,
            repo: repo.without_object_cache(),
            ours: Ours::of(repo, self.setup.state.as_deref()),
            launch: Arc::clone(&self.setup.launch),
            line: Arc::clone(&run.line),
            stop: Arc::clone(&run.stop),
            tell: Arc::new(tell),
        };
        std::thread::Builder::new()
            .name("dffy-checks".into())
            .spawn(move || runner.run())
            .map_err(|e| format!("couldn't start the checks: {e}"))?;
        self.run = Some(run);
        Ok(())
    }

    /// Takes what a run said, and gives what to say of it, if anything.
    pub(crate) fn said(&mut self, said: Said) -> Option<String> {
        let run = self.run.as_mut()?;
        match said {
            Said::Started(at, since) => {
                run.at = Some((at, since));
                None
            }
            Said::Wrote => None,
            Said::Ended(ran) => {
                run.ended += 1;
                // One that was stopped leaves what it came to before.
                let stopped = ran.outcome == Outcome::Stopped;
                self.ran.retain(|r| {
                    r.command != ran.command || (stopped && r.outcome != Outcome::Stopped)
                });
                self.ran.push(*ran);
                None
            }
            Said::Unkept(why) => Some(why),
            Said::Over(Err(why)) => {
                self.run = None;
                Some(format!("the checks didn't run: {why}"))
            }
            Said::Over(Ok(())) => {
                let run = self.run.take()?;
                Some(self.summary(&run))
            }
        }
    }

    /// What came of `run`, which is over: `3 checks passed`.
    fn summary(&self, run: &Run) -> String {
        let ended = &run.checks[..run.ended];
        let failed: Vec<String> = (ended.iter())
            .filter_map(|check| {
                let ran = self.ran.iter().rfind(|r| r.command == check.command)?;
                (ran.outcome != Outcome::Passed)
                    .then(|| format!("{} {}", check.name, ran.outcome.words()))
            })
            .collect();
        match (&failed[..], ended) {
            ([], _) if ended.len() < run.checks.len() => "stopped the checks".to_owned(),
            ([], [one]) => format!("{} passed", one.name),
            ([], all) => format!("{} checks passed", all.len()),
            (failed, _) => failed.join(", "),
        }
    }

    /// Stops the run going, if any: the check running, with everything it
    /// started, and those after it. [`Said::Over`] follows, at once or after
    /// the moment a check gets to end by itself.
    pub(crate) fn stop(&mut self) {
        if let Some(run) = &self.run {
            run.stop.stop();
        }
    }

    /// Whether a run is going.
    pub(crate) fn busy(&self) -> bool {
        self.run.is_some()
    }
}

impl Drop for Checks {
    fn drop(&mut self) {
        self.stop();
    }
}

/// A run, on its thread.
struct Runner {
    go: Go,
    repo: Repo,
    ours: Ours,
    launch: Launch,
    line: Arc<Mutex<String>>,
    stop: Arc<Stop>,
    tell: Arc<dyn Fn(Said) + Send + Sync>,
}

impl Runner {
    fn run(self) {
        let over = self.checks();
        (self.tell)(Said::Over(over));
    }

    fn checks(&self) -> Result<(), String> {
        let _running = kept::one_run(&self.repo)?;
        // The user may have checked out something else since it was read.
        code::root(&self.repo, self.go.sides)?;
        if self.go.newly
            && let Err(e) = self.go.agreed.keep(&self.go.checks)
        {
            (self.tell)(Said::Unkept(format!("that you agreed isn't kept: {e}")));
        }
        let code = || Code::of(&self.repo, Snapshot::Worktree).ok();
        let mut before = code();
        for (i, check) in self.go.checks.iter().enumerate() {
            if self.stop.stopped() {
                break;
            }
            let started = Instant::now();
            (self.line.lock().unwrap_or_else(PoisonError::into_inner)).clear();
            (self.tell)(Said::Started(i, started));
            let (outcome, output) = self.check(check);
            let took = started.elapsed();
            let after = code();
            let ran = Ran {
                command: check.command.clone(),
                outcome,
                took,
                at: review::timestamp(SystemTime::now()),
                output,
                code: after.clone().filter(|_| before == after),
            };
            before = after;
            // One stopped leaves what it came to before.
            if ran.outcome != Outcome::Stopped
                && let Err(e) = kept::keep(&self.repo, &self.ours, &ran)
            {
                let why = format!("what {} came to isn't kept: {e}", check.name);
                (self.tell)(Said::Unkept(why));
            }
            (self.tell)(Said::Ended(Box::new(ran)));
        }
        Ok(())
    }

    fn check(&self, check: &Check) -> (Outcome, Output) {
        let words = match &check.words {
            Ok(words) => words,
            Err(why) => return (Outcome::CouldntStart(why.clone()), Output::default()),
        };
        let (tell, line) = (Arc::clone(&self.tell), Arc::clone(&self.line));
        let mut told: Option<Instant> = None;
        run::run(
            (self.launch)(),
            (words, &self.go.root),
            &self.stop,
            move |last| {
                *line.lock().unwrap_or_else(PoisonError::into_inner) = last;
                if told.is_none_or(|told| told.elapsed() >= WROTE) {
                    told = Some(Instant::now());
                    tell(Said::Wrote);
                }
            },
        )
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) use tests::pass_in;
