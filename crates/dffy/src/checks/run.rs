//! Running one check to its end, in a process of dffy's own between the two:
//! `dffy __check <program> <args>…`.
//!
//! That process leaves the terminal's session, so a check that asks for a
//! password fails instead of drawing over the viewer, and starts the check
//! in a process group of its own. It ends that group with the check, or
//! once its stdin closes, which is dffy stopping the check or going away,
//! killed or crashed as may be.
//!
//! Its stdin is that lifeline, its stdout says how the check ended, in one
//! line, and its stderr is the check's output, both streams. The check
//! itself has no stdin.

use std::ffi::{OsStr, OsString};
use std::io::{self, Read, Write as _};
use std::os::fd::AsFd as _;
use std::os::unix::process::{CommandExt as _, ExitStatusExt as _};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::time::{Duration, Instant};

use rustix::process::{Pid, Signal};

/// The first argument that makes `dffy` run a check in its place.
pub(crate) const COMMAND: &str = "__check";

/// How long a check asked to end has to, before it's killed: test runners
/// end the tests they run in process groups of their own.
const GRACE: Duration = Duration::from_secs(2);

/// How often a check asked to end is looked at.
const POLL: Duration = Duration::from_millis(10);

/// How much of a check's output is kept, its end.
pub(super) const KEPT: usize = 64 << 10;

/// How long after a check's end its output is read for, when something it
/// started and that left its group holds it open.
const DRAIN: Duration = Duration::from_secs(1);

/// How far back the last line of a check's output is looked for.
const LAST_LINE: usize = 4 << 10;

/// How a check ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Outcome {
    Passed,
    /// With this status.
    Failed(i32),
    /// By this signal, which nobody here sent.
    Killed(i32),
    /// The user stopped it.
    Stopped,
    /// Why.
    CouldntStart(String),
}

impl Outcome {
    /// `failed with status 1`.
    pub(crate) fn words(&self) -> String {
        match self {
            Self::Passed => "passed".to_owned(),
            Self::Failed(status) => format!("failed with status {status}"),
            Self::Killed(signal) => format!("was killed by signal {signal}"),
            Self::Stopped => "was stopped".to_owned(),
            Self::CouldntStart(why) => format!("couldn't start: {why}"),
        }
    }

    /// The line `dffy __check` says it in.
    fn line(&self) -> String {
        match self {
            Self::Passed | Self::Stopped => "exited 0\n".to_owned(),
            Self::Failed(status) => format!("exited {status}\n"),
            Self::Killed(signal) => format!("killed {signal}\n"),
            Self::CouldntStart(why) => format!("failed {}\n", why.replace('\n', " ")),
        }
    }

    fn read(line: &str) -> Option<Self> {
        let (how, what) = line.strip_suffix('\n')?.split_once(' ')?;
        match how {
            "exited" => what.parse().ok().map(|status| match status {
                0 => Self::Passed,
                status => Self::Failed(status),
            }),
            "killed" => what.parse().ok().map(Self::Killed),
            "failed" => Some(Self::CouldntStart(what.to_owned())),
            _ => None,
        }
    }
}

/// The end of what a check printed, whatever it printed: a frontend escapes
/// it as it draws it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Output {
    pub text: String,
    /// There was more before it.
    pub cut: bool,
}

/// `dffy __check <program> <args>…`.
pub(crate) fn serve(mut args: impl Iterator<Item = OsString>) -> ExitCode {
    let Some(program) = args.next() else {
        return ExitCode::from(2);
    };
    let _ = rustix::process::setsid();
    let outcome = match start(&program, args).and_then(to_its_end) {
        // Its lifeline went: nobody asks how it ended.
        Ok(None) => return ExitCode::SUCCESS,
        Ok(Some(outcome)) => outcome,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let program = Path::new(&program);
            let on_path = program.components().count() == 1;
            let nowhere = if on_path { "on PATH" } else { "there" };
            Outcome::CouldntStart(format!("{} isn't {nowhere}", program.display()))
        }
        Err(e) => Outcome::CouldntStart(e.to_string()),
    };
    let mut out = io::stdout();
    out.write_all(outcome.line().as_bytes()).ok();
    out.flush().ok();
    ExitCode::SUCCESS
}

fn start(program: &OsStr, args: impl Iterator<Item = OsString>) -> io::Result<Child> {
    let output = || io::stderr().as_fd().try_clone_to_owned().map(Stdio::from);
    Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(output()?)
        .stderr(output()?)
        .process_group(0)
        .spawn()
}

/// Waits for `check` to end, and ends what it started; `None` once stdin
/// closes, which ends it.
fn to_its_end(mut check: Child) -> io::Result<Option<Outcome>> {
    let group = Pid::from_child(&check);
    let stopped = Arc::new(AtomicBool::new(false));
    let stopping = Arc::clone(&stopped);
    let lifeline = std::thread::Builder::new().spawn(move || {
        io::copy(&mut io::stdin(), &mut io::sink()).ok();
        stopping.store(true, Ordering::Relaxed);
        end_group(group);
    });
    if lifeline.is_err() {
        end_group(group);
    }
    let status = check.wait()?;
    // What it left running, or what's left of it once stopped.
    end_group(group);
    lifeline?;
    if stopped.load(Ordering::Relaxed) {
        return Ok(None);
    }
    Ok(Some(match (status.code(), status.signal()) {
        (Some(0), _) => Outcome::Passed,
        (Some(code), _) => Outcome::Failed(code),
        (None, signal) => Outcome::Killed(signal.unwrap_or_default()),
    }))
}

/// Asks the processes of `group` to end, then makes them. The group's id
/// stays its own while it has any.
fn end_group(group: Pid) {
    let asked = Instant::now();
    rustix::process::kill_process_group(group, Signal::TERM).ok();
    while rustix::process::test_kill_process_group(group).is_ok() {
        if asked.elapsed() > GRACE {
            rustix::process::kill_process_group(group, Signal::KILL).ok();
            return;
        }
        std::thread::sleep(POLL);
    }
}

/// Makes the `dffy __check` a check runs in.
pub(super) type Launch = Arc<dyn Fn() -> io::Result<Command> + Send + Sync>;

pub(super) fn launch() -> Launch {
    Arc::new(|| {
        let mut command = Command::new(std::env::current_exe()?);
        command.arg(COMMAND);
        Ok(command)
    })
}

/// Stops a run from another thread.
#[derive(Default)]
pub(super) struct Stop(Mutex<Stopping>);

#[derive(Default)]
struct Stopping {
    stopped: bool,
    /// The running check's, which closes as it's dropped.
    lifeline: Option<ChildStdin>,
}

impl Stop {
    fn lock(&self) -> MutexGuard<'_, Stopping> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn stop(&self) {
        let mut stopping = self.lock();
        stopping.stopped = true;
        stopping.lifeline = None;
    }

    pub(super) fn stopped(&self) -> bool {
        self.lock().stopped
    }

    fn started(&self, lifeline: Option<ChildStdin>) {
        let mut stopping = self.lock();
        stopping.lifeline = lifeline.filter(|_| !stopping.stopped);
    }
}

/// The end of what's read so far.
#[derive(Default)]
struct Tail {
    bytes: Vec<u8>,
    cut: bool,
    /// What comes after isn't the check's: something it left running
    /// prints it.
    over: bool,
}

impl Tail {
    fn push(&mut self, bytes: &[u8]) {
        self.bytes.extend_from_slice(bytes);
        // Moved twice a byte at most, however much is printed.
        if self.bytes.len() > 2 * KEPT {
            self.trim();
        }
    }

    fn trim(&mut self) {
        if let Some(over) = self.bytes.len().checked_sub(KEPT).filter(|&n| n > 0) {
            self.bytes.drain(..over);
            self.cut = true;
        }
    }

    /// The last line that isn't blank.
    fn last_line(&self) -> String {
        let end = &self.bytes[self.bytes.len().saturating_sub(LAST_LINE)..];
        let last = (end.split(|b| matches!(b, b'\n' | b'\r')).rev())
            .map(<[u8]>::trim_ascii)
            .find(|line| !line.is_empty());
        String::from_utf8_lossy(last.unwrap_or_default()).into_owned()
    }

    fn output(&mut self) -> Output {
        self.trim();
        let mut kept = &self.bytes[..];
        // What's left of the line it was cut in says nothing.
        if self.cut
            && let Some(end) = kept.iter().position(|&b| b == b'\n')
        {
            kept = &kept[end + 1..];
        }
        Output {
            text: String::from_utf8_lossy(kept).into_owned(),
            cut: self.cut,
        }
    }
}

/// Runs the check `words` names, in `root`, in the process `launched`, to
/// its end or until it's stopped. `wrote` is given the last line it printed
/// each time it prints more, on a thread of its own.
pub(super) fn run(
    launched: io::Result<Command>,
    (words, root): (&[String], &Path),
    stop: &Stop,
    mut wrote: impl FnMut(String) + Send + 'static,
) -> (Outcome, Output) {
    let couldnt = |e: io::Error| (Outcome::CouldntStart(e.to_string()), Output::default());
    let spawned = launched.and_then(|mut command| {
        command
            .args(words)
            .current_dir(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
    });
    let mut child = match spawned {
        Ok(child) => child,
        Err(e) => return couldnt(e),
    };
    stop.started(child.stdin.take());
    let tail = Arc::new(Mutex::new(Tail::default()));
    let (reading, read) = mpsc::channel::<()>();
    let output = (child.stderr.take()).ok_or_else(|| io::Error::other("no pipes"));
    let reader = output.and_then(|mut output| {
        let tail = Arc::clone(&tail);
        std::thread::Builder::new()
            .name("dffy-check-out".into())
            .spawn(move || {
                // Dropped at its end, which says so.
                let _reading = reading;
                let mut buf = vec![0; 16 << 10];
                loop {
                    let n = match output.read(&mut buf) {
                        Ok(0) => return,
                        Ok(n) => n,
                        Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                        Err(_) => return,
                    };
                    // Held until that's said, so nothing is once the check
                    // is over.
                    let mut tail = tail.lock().unwrap_or_else(PoisonError::into_inner);
                    if !tail.over {
                        tail.push(&buf[..n]);
                        wrote(tail.last_line());
                    }
                }
            })
    });
    if reader.is_err() {
        stop.lock().lifeline = None;
    }
    let mut said = String::new();
    if let Some(mut status) = child.stdout.take() {
        status.read_to_string(&mut said).ok();
    }
    child.wait().ok();
    stop.lock().lifeline = None;
    read.recv_timeout(DRAIN).ok();
    if let Err(e) = reader {
        return couldnt(e);
    }
    let outcome = Outcome::read(&said).unwrap_or_else(|| {
        if stop.stopped() {
            Outcome::Stopped
        } else {
            // Its process went without a word.
            Outcome::Killed(Signal::KILL.as_raw())
        }
    });
    let mut tail = tail.lock().unwrap_or_else(PoisonError::into_inner);
    tail.over = true;
    (outcome, tail.output())
}
