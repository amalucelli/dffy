//! The plugin's side of dffy's review plugin protocol: JSON-RPC 2.0 over
//! stdin and stdout, one message a line, for as long as dffy keeps the
//! process. Each request is handled on a thread of its own, so a dry run
//! answers while a `prepare` imports; a `post` waits for the imports still
//! running and holds the next ones back. While dffy shows a review and you
//! aren't idle, a watcher asks GitHub about it on its own cadence and
//! pushes what changed. Another does for the review's checks, while dffy
//! shows those.

use std::collections::HashMap;
use std::io::{BufRead as _, Write as _};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard, PoisonError, RwLock};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::github::Checks;

/// The protocol this speaks, which `initialize` must name.
pub(crate) const PROTOCOL: u64 = 1;

/// JSON-RPC's codes for what the request itself got wrong.
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;
/// The protocol's code for a request dffy cancelled.
const CANCELLED: i64 = -32800;

/// How often the review dffy shows is asked about while you're there.
const CHECK_EVERY: Duration = Duration::from_secs(60);

/// How often a review's checks are asked about for each request that takes:
/// while some run, and once none does.
const RUNNING_EVERY: Duration = Duration::from_secs(20);
const SETTLED_EVERY: Duration = Duration::from_secs(60);

/// How often they're asked about at the least, and when little is left of
/// the rate limit.
const SELDOM: Duration = Duration::from_secs(10 * 60);

/// How soon a review's checks are asked about again when dffy shows them
/// again.
const SHOWN_AGAIN: Duration = Duration::from_secs(10);

/// Why a request failed: what to say, with what was done before it, and
/// the JSON-RPC code.
pub(crate) struct Failure {
    pub message: String,
    pub data: Option<Value>,
    pub code: i64,
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self {
            message,
            data: None,
            code: 1,
        }
    }
}

impl Failure {
    pub(crate) fn params(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            data: None,
            code: INVALID_PARAMS,
        }
    }
}

/// A request being handled: where its notifications go, whether it was
/// cancelled, and whether it was answered early.
pub(crate) struct Out {
    id: Value,
    cancelled: Arc<AtomicBool>,
    answered: AtomicBool,
}

impl Out {
    /// The review's session, as soon as its commits are in the clone.
    pub(crate) fn session(&self, session: &Value) {
        notify("session", &json!({"request": self.id, "session": session}));
    }

    /// How far it got: `100/312`.
    pub(crate) fn progress(&self, progress: &str) {
        notify(
            "progress",
            &json!({"request": self.id, "progress": progress}),
        );
    }

    /// Has dffy write `ops` to the review's comments file, in the
    /// vocabulary of `dffy comments apply`, all or none, before it reads
    /// anything this request says after.
    pub(crate) fn apply(&self, ops: &[Value]) {
        if !ops.is_empty() {
            notify("comments/apply", &json!({"request": self.id, "ops": ops}));
        }
    }

    /// `Err` once dffy cancelled the request; work stops at the next one.
    pub(crate) fn go_on(&self) -> Result<(), String> {
        if self.cancelled.load(Ordering::Relaxed) {
            return Err("cancelled".to_owned());
        }
        Ok(())
    }

    /// Answers now, for work that goes on after it without dffy waiting.
    pub(crate) fn answer(&self, result: &Value) {
        if !self.answered.swap(true, Ordering::Relaxed) {
            write(&json!({"jsonrpc": "2.0", "id": self.id, "result": result}));
        }
    }
}

static STDOUT: Mutex<()> = Mutex::new(());

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One message, a line, whole: handlers write from threads of their own.
fn write(message: &Value) {
    let _guard = lock(&STDOUT);
    let mut stdout = std::io::stdout().lock();
    // dffy may be gone, and the work goes on.
    writeln!(stdout, "{message}").ok();
    stdout.flush().ok();
}

fn notify(method: &str, params: &Value) {
    write(&json!({"jsonrpc": "2.0", "method": method, "params": params}));
}

/// `post` waits for this alone; imports share it.
static POSTING: RwLock<()> = RwLock::new(());

/// Holds the lane a request runs in: a `post` alone, imports side by side.
pub(crate) fn exclusive() -> std::sync::RwLockWriteGuard<'static, ()> {
    POSTING.write().unwrap_or_else(PoisonError::into_inner)
}

/// An import's share of the lane, which also holds the watcher back.
pub(crate) struct Importing(
    #[expect(dead_code, reason = "held")] std::sync::RwLockReadGuard<'static, ()>,
);

pub(crate) fn importing() -> Importing {
    IMPORTS.fetch_add(1, Ordering::Relaxed);
    Importing(POSTING.read().unwrap_or_else(PoisonError::into_inner))
}

impl Drop for Importing {
    fn drop(&mut self) {
        IMPORTS.fetch_sub(1, Ordering::Relaxed);
    }
}

static IMPORTS: AtomicUsize = AtomicUsize::new(0);

/// What the watcher knows of the review dffy shows.
#[derive(Default)]
struct Watch {
    review: Option<u64>,
    idle: bool,
    /// When it next asks GitHub.
    due: Option<Instant>,
    /// The head it last said the review is on, when not the session's.
    moved: Option<String>,
    /// The import it last said the review changed since, as in
    /// [`Looked::changed`].
    changed: Option<String>,
    /// Why it last failed, said once until that changes.
    failed: Option<String>,
    checks: WatchChecks,
}

/// What the checks' watcher knows.
#[derive(Default)]
struct WatchChecks {
    /// The review whose checks dffy shows.
    review: Option<u64>,
    /// When it next asks GitHub.
    due: Option<Instant>,
    /// What it last said of them since dffy asked.
    said: Option<Value>,
    /// The review it last asked about, and when.
    asked: Option<(u64, Instant)>,
}

static WATCH: LazyLock<(Mutex<Watch>, Condvar)> = LazyLock::new(Default::default);

/// Says the review's head on GitHub isn't the session's, as a warm
/// `prepare` finds it, unless that was said already.
pub(crate) fn moved(pr: u64, head: &str) {
    let mut watch = lock(&WATCH.0);
    if watch.review == Some(pr) && watch.moved.as_deref() == Some(head) {
        return;
    }
    if watch.review == Some(pr) {
        watch.moved = Some(head.to_owned());
    }
    notify("head/moved", &json!({"id": pr.to_string(), "head": head}));
}

/// What the watcher finds when it asks about `pr`: its head on GitHub,
/// and whether that isn't the session's.
pub(crate) struct Looked {
    pub head: String,
    pub moved: bool,
    /// Once the review changed since its comments were imported, when GitHub
    /// had it last changed at that import: another import may come between two
    /// looks, and a change since that one is to be said too.
    pub changed: Option<String>,
}

/// Asks about the review dffy shows every [`CHECK_EVERY`], and as soon as
/// you're back from idle, pushing what changed since it last said; it
/// waits while you're idle, while nothing is shown, and while an import
/// runs.
fn watcher(look: fn(u64) -> Result<Looked, String>) {
    let state = &WATCH.0;
    loop {
        let (mut watch, pr) = wait_until_due(|watch| watch.review.zip(watch.due));
        watch.due = Some(Instant::now() + CHECK_EVERY);
        if IMPORTS.load(Ordering::Relaxed) > 0 {
            continue;
        }
        drop(watch);
        let looked = look(pr);
        let mut watch = lock(state);
        if watch.review != Some(pr) {
            continue;
        }
        match looked {
            Ok(looked) => {
                watch.failed = None;
                let moved = looked.moved.then(|| looked.head.clone());
                if moved != watch.moved {
                    watch.moved = moved;
                    notify(
                        "head/moved",
                        &json!({"id": pr.to_string(), "head": looked.head}),
                    );
                }
                if looked.changed.is_some() && looked.changed != watch.changed {
                    notify("comments/changed", &json!({"id": pr.to_string()}));
                }
                watch.changed = looked.changed;
            }
            Err(e) if watch.failed.as_ref() != Some(&e) => {
                notify(
                    "log",
                    &json!({"message": format!("checking #{pr} failed: {e}")}),
                );
                watch.failed = Some(e);
            }
            Err(_) => {}
        }
    }
}

/// Waits until what `next` names is due: a review, and when to ask about
/// it. Never while you're idle.
fn wait_until_due(next: fn(&Watch) -> Option<(u64, Instant)>) -> (MutexGuard<'static, Watch>, u64) {
    let (state, wake) = &*WATCH;
    let mut watch = lock(state);
    loop {
        match next(&watch) {
            Some((pr, due)) if !watch.idle => {
                let now = Instant::now();
                if now >= due {
                    return (watch, pr);
                }
                watch = wake
                    .wait_timeout(watch, due - now)
                    .unwrap_or_else(PoisonError::into_inner)
                    .0;
            }
            _ => watch = wake.wait(watch).unwrap_or_else(PoisonError::into_inner),
        }
    }
}

/// Asks about the checks of the review whose checks dffy shows, at
/// [`checks_every`]'s pace and as soon as you're back from idle, pushing
/// what it last said once that's another.
fn checks_watcher(ask: fn(u64) -> Checks) {
    let state = &WATCH.0;
    loop {
        let (mut watch, pr) = wait_until_due(|watch| watch.checks.review.zip(watch.checks.due));
        let now = Instant::now();
        watch.checks.asked = Some((pr, now));
        watch.checks.due = Some(now + SELDOM);
        drop(watch);
        let checks = ask(pr);
        let mut watch = lock(state);
        let watch = &mut watch.checks;
        if watch.review != Some(pr) {
            continue;
        }
        let next = Instant::now() + checks_every(&checks);
        // One due meanwhile stays, as when you came back from idle.
        watch.due = watch.due.map(|due| due.min(next));
        let mut said = checks.said;
        said["id"] = json!(pr.to_string());
        if watch.said.as_ref() != Some(&said) {
            notify("checks/changed", &said);
            watch.said = Some(said);
        }
    }
}

/// How long after `checks` they're asked about again.
fn checks_every(checks: &Checks) -> Duration {
    let every = if checks.running {
        RUNNING_EVERY
    } else {
        SETTLED_EVERY
    };
    if checks.low {
        SELDOM
    } else {
        every.saturating_mul(checks.requests).min(SELDOM)
    }
}

/// A notification from dffy; `false` for `exit`.
fn heard(method: &str, params: &Value, cancels: &Mutex<HashMap<String, Arc<AtomicBool>>>) -> bool {
    let (state, wake) = &*WATCH;
    match method {
        "$/cancelRequest" => {
            if let Some(flag) = lock(cancels).get(&params["id"].to_string()) {
                flag.store(true, Ordering::Relaxed);
            }
        }
        "watch" => {
            let review = params["id"].as_str().and_then(|id| id.parse().ok());
            let mut watch = lock(state);
            if watch.review != review {
                *watch = Watch {
                    review,
                    idle: watch.idle,
                    due: Some(Instant::now() + CHECK_EVERY),
                    checks: std::mem::take(&mut watch.checks),
                    ..Watch::default()
                };
                wake.notify_all();
            }
        }
        "checks/watch" => {
            let review = params["id"].as_str().and_then(|id| id.parse().ok());
            let checks = &mut lock(state).checks;
            if checks.review != review {
                let now = Instant::now();
                let again = (checks.asked.filter(|(pr, _)| Some(*pr) == review))
                    .map_or(now, |(_, at)| now.max(at + SHOWN_AGAIN));
                *checks = WatchChecks {
                    review,
                    due: Some(again),
                    said: None,
                    asked: checks.asked,
                };
                wake.notify_all();
            }
        }
        "idle/changed" => {
            let idle = params["idle"] == true;
            let mut watch = lock(state);
            if watch.idle && !idle {
                watch.due = Some(Instant::now());
                watch.checks.due = Some(Instant::now());
            }
            watch.idle = idle;
            wake.notify_all();
        }
        "exit" => return false,
        _ => {}
    }
    true
}

/// What a handler is given: the method and its params, with the request's
/// [`Out`].
pub(crate) type Handler = fn(&str, &Value, &Out) -> Option<Result<Value, Failure>>;

/// Serves dffy on stdin and stdout until it says `exit` or closes stdin.
/// `initialize` answers with `describe`'s fields; `handle` answers every
/// other request, `None` for a method it doesn't have. `look` is the
/// watcher's question, and `checks` the checks' watcher's.
pub(crate) fn serve(
    describe: fn() -> Value,
    handle: Handler,
    look: fn(u64) -> Result<Looked, String>,
    checks: fn(u64) -> Checks,
) {
    let spawn = |name: &str| std::thread::Builder::new().name(name.to_owned());
    spawn("watch").spawn(move || watcher(look)).ok();
    spawn("checks").spawn(move || checks_watcher(checks)).ok();
    let cancels: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>> = Arc::default();
    let running = Arc::new((Mutex::new(0_usize), Condvar::new()));
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            write(&json!({"jsonrpc": "2.0", "id": null,
                "error": {"code": -32700, "message": "not JSON"}}));
            continue;
        };
        let method = message["method"].as_str().unwrap_or_default().to_owned();
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        let Some(id) = message.get("id").cloned() else {
            if heard(&method, &params, &cancels) {
                continue;
            }
            return;
        };
        match method.as_str() {
            "initialize" => {
                let answer = initialize(&params, describe);
                respond(&id, answer);
                continue;
            }
            // Answered once every request still running is.
            "shutdown" => {
                let (count, done) = &*running;
                let mut count = lock(count);
                while *count > 0 {
                    count = done.wait(count).unwrap_or_else(PoisonError::into_inner);
                }
                respond(&id, Ok(Value::Null));
                continue;
            }
            _ => {}
        }
        let flag = Arc::new(AtomicBool::new(false));
        lock(&cancels).insert(id.to_string(), Arc::clone(&flag));
        *lock(&running.0) += 1;
        let (cancels, running) = (Arc::clone(&cancels), Arc::clone(&running));
        std::thread::spawn(move || {
            let out = Out {
                id: id.clone(),
                cancelled: flag,
                answered: AtomicBool::new(false),
            };
            let answer = handle(&method, &params, &out).unwrap_or_else(|| {
                Err(Failure {
                    message: format!("dffy-review-github has no {method}"),
                    data: None,
                    code: METHOD_NOT_FOUND,
                })
            });
            let answer = answer.map_err(|failure| {
                if out.cancelled.load(Ordering::Relaxed) {
                    Failure {
                        message: "cancelled".to_owned(),
                        data: failure.data,
                        code: CANCELLED,
                    }
                } else {
                    failure
                }
            });
            match answer {
                Ok(_) if out.answered.load(Ordering::Relaxed) => {}
                answer => respond(&id, answer),
            }
            lock(&cancels).remove(&id.to_string());
            let (count, done) = &*running;
            *lock(count) -= 1;
            done.notify_all();
        });
    }
}

fn initialize(params: &Value, describe: fn() -> Value) -> Result<Value, Failure> {
    match params["protocol"].as_u64() {
        Some(PROTOCOL) => {}
        asked => {
            let asked = asked.map_or_else(|| "none".to_owned(), |p| p.to_string());
            return Err(Failure::params(format!(
                "dffy-review-github speaks review protocol {PROTOCOL}, and dffy asked for \
                 {asked}; install the dffy-review-github that matches your dffy"
            )));
        }
    }
    let mut answer = describe();
    answer["protocol"] = json!(PROTOCOL);
    answer["capabilities"] = json!({"watch": true, "checks": true});
    Ok(answer)
}

fn respond(id: &Value, answer: Result<Value, Failure>) {
    write(&match answer {
        Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}),
        Err(Failure {
            message,
            data,
            code,
        }) => {
            let mut error = json!({"code": code, "message": message});
            if let Some(data) = data {
                error["data"] = data;
            }
            json!({"jsonrpc": "2.0", "id": id, "error": error})
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks that run are asked about more often than those that ended,
    /// less often the more requests that takes, and seldom once little is
    /// left of the rate limit.
    #[test]
    fn checks_are_asked_about_at_a_pace_that_spares_the_rate_limit() {
        let every = |running, requests, low| {
            let checks = Checks {
                said: Value::Null,
                running,
                requests,
                low,
            };
            checks_every(&checks).as_secs()
        };
        assert_eq!(every(true, 1, false), 20);
        assert_eq!(every(false, 1, false), 60);
        assert_eq!(every(true, 3, false), 60);
        assert_eq!(every(false, 100, false), 600);
        assert_eq!(every(true, 1, true), 600);
        let limited = Checks::failed("You have exceeded a secondary rate limit");
        assert_eq!(checks_every(&limited).as_secs(), 600);
    }
}
