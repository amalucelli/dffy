//! The agent plugin (experimental): `dffy-agent`, which asks a
//! coding agent the user already runs about a review thread and hands back
//! its answer, for dffy to write as the agent's reply, and says how to
//! start each agent on a thread for Fix with agent. One long-lived process
//! per viewer, a [`Plugin`], started on the first ask or handoff, or by
//! `dffy doctor`, and never as dffy starts, speaking JSON-RPC 2.0 over its
//! stdin and stdout through an [`rpc::Client`]; docs/plugin-protocols.md has the
//! messages. dffy names no agent: what it runs is what the plugin says.
//!
//! Its `initialize` answer isn't kept in the disk cache: the agents it
//! lists are the ones installed now, which a cached answer would hide.

use std::ffi::OsString;
use std::fmt::Write as _;
use std::io;
#[cfg(test)]
use std::os::unix::process::CommandExt as _;
use std::path::{Component, Path, PathBuf};
#[cfg(test)]
use std::process::Command;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use super::Program;
use super::json::{self, Value};
use super::review::{self, Check};
use super::rpc::{self, Pending};
use crate::copy::{ChangeCopy, Dir};

/// The program, found as review plugins are.
pub(crate) const PROGRAM: &str = "dffy-agent";

/// [`PROGRAM`] is this, then [`NAME`], the plugin's name in the `plugins`
/// setting.
pub(crate) const PREFIX: &str = "dffy-";
pub(crate) const NAME: &str = "agent";

/// The argument a handoff's prompt takes the place of.
const PROMPT: &str = "{prompt}";

/// The protocol version, sent in `initialize` and named in its answer; a
/// plugin of another version is refused.
pub(crate) const PROTOCOL: usize = 1;

/// The plugin, where [`super::find`] finds it.
pub(crate) fn find() -> Option<Program> {
    super::find(PREFIX, NAME)
}

/// Why [`find`] finds no plugin: the `plugins` setting leaves it out, or
/// it isn't installed.
pub(crate) fn missing() -> String {
    if super::allowed(NAME) {
        format!("{PROGRAM} isn't installed")
    } else {
        format!("{PROGRAM} is off in plugins")
    }
}

/// How long `close` waits for the plugin to exit: it kills the asks still
/// running first, each in a process group of its own.
const GRACE: Duration = Duration::from_millis(500);

/// How long the plugin's `doctor` may take: it probes the agents' versions
/// and logins side by side, each probe for 2 seconds at most, so one that
/// doesn't answer is said in its own row before this runs out.
const DOCTOR_TIMEOUT: Duration = Duration::from_secs(3);

#[cfg(test)]
impl From<Vec<Agent>> for Ready {
    fn from(agents: Vec<Agent>) -> Self {
        Self {
            agents,
            outdated: None,
        }
    }
}

/// One of the agents `initialize` lists: those that can run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Agent {
    /// `claude`, `codex` or `custom`: lowercase letters, digits, `-` and
    /// `_`, as a mention names it.
    pub name: String,
    pub default: bool,
    /// How its replies are labeled, as `read-only sandbox`.
    pub mark: Option<String>,
    /// What it may still do as it reads what a stranger may have written,
    /// as `can read your other files`.
    pub still: Option<String>,
    /// What of the config it's run with, as `sonnet · low`.
    pub with: Option<String>,
}

/// What dffy's config has for the plugin, which is handed it unread.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Settings {
    pub agent: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
}

/// What an ask used, as far as its agent's program says.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Used {
    /// How long it took to say something, in milliseconds.
    pub first_ms: Option<usize>,
    /// How often its model answered.
    pub turns: Option<usize>,
    /// The tokens it was sent and wrote.
    pub tokens: Option<usize>,
    /// In millionths of a dollar.
    pub cost: Option<usize>,
    /// It ran on an API key, so `cost` is what that key is charged.
    pub api_key: bool,
}

impl Used {
    /// Of an answer's `took`, or a failure's.
    fn decode(took: &Value) -> Self {
        let number = |key| took.get(key).and_then(Value::as_usize);
        let sent = number("sent_tokens");
        Self {
            first_ms: number("first_ms"),
            turns: number("turns"),
            tokens: sent.zip(number("wrote_tokens")).map(|(a, b)| a + b),
            cost: match took.get("usd") {
                Some(Value::Number(usd)) => Value::Number((usd * 1e6).round()).as_usize(),
                _ => None,
            },
            api_key: took.get("api_key") == Some(&Value::Bool(true)),
        }
    }
}

/// What's known of the plugin once it has initialized.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Ready {
    pub agents: Vec<Agent>,
    /// That it's older than this dffy, which asks for more than it can do.
    pub outdated: Option<String>,
}

/// How a thread is handed to an agent `initialize` lists: run
/// interactively, as the user runs it, on the thread's prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Handoff {
    pub name: String,
    /// Absolute.
    pub program: PathBuf,
    /// Its arguments: one that's [`PROMPT`] is where the prompt goes.
    pub args: Vec<String>,
    /// The prompt goes on the clipboard for the user to paste, as the
    /// agent takes its first message from them.
    pub clipboard: bool,
}

impl Handoff {
    fn decode(value: &Value) -> Result<Self, String> {
        let name = text(value, "name").unwrap_or_default();
        super::check_name(&name).map_err(|e| format!("a handoff's name: {e}"))?;
        let program = PathBuf::from(text(value, "program").unwrap_or_default());
        if !program.is_absolute() {
            return Err(format!("{name}'s program isn't an absolute path"));
        }
        let args = match value.get("args") {
            None => Vec::new(),
            Some(args) => (args.as_array())
                .and_then(|args| args.iter().map(|a| a.as_str().map(str::to_owned)).collect())
                .ok_or_else(|| format!("{name}'s args aren't text"))?,
        };
        let clipboard = match value.get("prompt") {
            None | Some(Value::Null) => false,
            Some(Value::String(at)) if at == "clipboard" => true,
            Some(at) => {
                let at = at.as_str().unwrap_or("not text");
                return Err(format!(
                    "{name}'s prompt is {at}, and dffy knows only clipboard"
                ));
            }
        };
        if !clipboard && !args.iter().any(|a| a == PROMPT) {
            return Err(format!(
                "{name}'s handoff takes no prompt: no {PROMPT} argument, and not on the clipboard"
            ));
        }
        Ok(Self {
            name,
            program,
            args,
            clipboard,
        })
    }

    /// Its program and arguments, `prompt` in place of [`PROMPT`].
    pub(crate) fn command(&self, prompt: &str) -> Vec<OsString> {
        std::iter::once(self.program.clone().into_os_string())
            .chain(
                self.args
                    .iter()
                    .map(|arg| OsString::from(if arg == PROMPT { prompt } else { arg.as_str() })),
            )
            .collect()
    }
}

/// What `initialize` says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Init {
    /// Its version, if it says.
    version: Option<String>,
    pub agents: Vec<Agent>,
    /// The agents a thread can be handed to, in the order the first is the
    /// default; some answer no ask.
    pub handoffs: Vec<Handoff>,
    /// An ask may name a directory to read beside its own, and say that
    /// what it's about may be a stranger's.
    beside: bool,
    untrusted: bool,
    /// It hands over all that an agent says, as it says it.
    said: bool,
    /// The agents it can hold to an ask's turns, by name.
    turns: Vec<String>,
}

impl Init {
    fn decode(result: &Value) -> Result<Self, String> {
        match result.get("protocol").map(Value::as_usize) {
            Some(Some(PROTOCOL)) => {}
            Some(Some(other)) => {
                return Err(format!(
                    "it speaks agent protocol {other}, and dffy speaks {PROTOCOL}"
                ));
            }
            _ => return Err("its initialize names no protocol".to_owned()),
        }
        let listed = (result.get("agents").and_then(Value::as_array))
            .ok_or("its initialize lists no agents")?;
        let agents = listed
            .iter()
            .map(|agent| {
                let name = text(agent, "name").unwrap_or_default();
                super::check_name(&name).map_err(|e| format!("an agent's name: {e}"))?;
                let mark = match agent.get("mark") {
                    None | Some(Value::Null) => None,
                    Some(mark) => Some(
                        (mark.as_str())
                            .filter(|m| printable(m, 60))
                            .ok_or_else(|| {
                                format!("{name}'s mark isn't 1 to 60 printable characters")
                            })?
                            .to_owned(),
                    ),
                };
                Ok(Agent {
                    default: agent.get("default") == Some(&Value::Bool(true)),
                    name,
                    mark,
                    still: text(agent, "still").filter(|still| printable(still, 60)),
                    with: text(agent, "with").filter(|with| printable(with, 60)),
                })
            })
            .collect::<Result<_, String>>()?;
        let handoffs = match result.get("handoffs") {
            None | Some(Value::Null) => Vec::new(),
            Some(listed) => (listed.as_array())
                .ok_or("its handoffs aren't a list")?
                .iter()
                .map(Handoff::decode)
                .collect::<Result<_, String>>()?,
        };
        let capabilities = result.get("capabilities");
        let can = |what| capabilities.and_then(|of| of.get(what)) == Some(&Value::Bool(true));
        let turns = listed
            .iter()
            .filter(|agent| agent.get("turns") == Some(&Value::Bool(true)));
        Ok(Self {
            version: text(result, "version").filter(|version| printable(version, 40)),
            turns: turns.filter_map(|agent| text(agent, "name")).collect(),
            agents,
            handoffs,
            beside: can("beside"),
            untrusted: can("untrusted"),
            said: can("said"),
        })
    }

    fn ready(&self) -> Ready {
        let old = !(self.beside && self.untrusted);
        let version = self.version.as_ref();
        let version = version.map_or_else(String::new, |version| format!(" {version}"));
        Ready {
            agents: self.agents.clone(),
            outdated: old.then(|| format!("{PROGRAM}{version} is older than this dffy: update it")),
        }
    }

    /// The agent a thread is handed to: the one `config`, the config's
    /// `agent`, names, else the first listed. A command of the user's in
    /// `config`, a value with a space, takes no thread, so the first does.
    pub(crate) fn handoff(&self, config: Option<&str>) -> Result<&Handoff, String> {
        let named = config
            .map(str::trim)
            .filter(|c| !c.contains(char::is_whitespace));
        let Some(name) = named else {
            return self.handoffs.first().ok_or_else(|| {
                format!("{PROGRAM} lists no agent to hand the thread to; dffy doctor says why")
            });
        };
        self.handoffs.iter().find(|h| h.name == name).ok_or_else(|| {
            let listed: Vec<&str> = self.handoffs.iter().map(|h| h.name.as_str()).collect();
            if listed.is_empty() {
                format!(
                    "no agent named {name} to hand the thread to; {PROGRAM} lists none, dffy doctor says why"
                )
            } else {
                format!(
                    "no agent named {name} to hand the thread to; {}",
                    listed.join(", ")
                )
            }
        })
    }

    /// The agent `name` names, or the default one without a name.
    pub(crate) fn pick(&self, name: Option<&str>) -> Result<&Agent, String> {
        let Some(name) = name else {
            return (self.agents.iter().find(|a| a.default))
                .or_else(|| self.agents.first())
                .ok_or_else(|| "no agent can answer; dffy doctor says why".to_owned());
        };
        self.agents.iter().find(|a| a.name == name).ok_or_else(|| {
            let names: Vec<&str> = self.agents.iter().map(|a| a.name.as_str()).collect();
            if names.is_empty() {
                format!("no agent named {name}; none can answer, dffy doctor says why")
            } else {
                format!("no agent named {name}; {}", names.join(", "))
            }
        })
    }
}

/// `text` is 1 to `most` characters, none of them a control character.
fn printable(text: &str, most: usize) -> bool {
    !text.trim().is_empty() && text.chars().count() <= most && !text.contains(char::is_control)
}

fn text(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::to_owned)
}

/// Where an ask's agent runs, which it may read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Cwd {
    /// The working tree the plugin was started in.
    Worktree,
    /// An empty directory of the ask's own, removed once it ends: for a
    /// prompt about files the working tree has in another version, which
    /// the agent must not take for them.
    Empty,
}

/// Where an ask's agent runs: a [`Cwd`], or a copy of the change it's asked
/// about, which the ask drops once it ends.
#[derive(Debug)]
pub(crate) enum Place {
    Cwd(Cwd),
    /// The working tree, with this directory to read too.
    Beside(PathBuf),
    Copy(ChangeCopy),
}

impl From<Cwd> for Place {
    fn from(cwd: Cwd) -> Self {
        Self::Cwd(cwd)
    }
}

impl From<ChangeCopy> for Place {
    fn from(copy: ChangeCopy) -> Self {
        Self::Copy(copy)
    }
}

impl Place {
    /// The directory beside it to read too.
    fn beside(&self) -> Option<PathBuf> {
        match self {
            Self::Beside(dir) => Some(dir.clone()),
            Self::Cwd(_) | Self::Copy(_) => None,
        }
    }

    /// Its directory, when that's not the working tree.
    fn dir(self) -> io::Result<Option<Arc<Dir>>> {
        match self {
            Self::Cwd(Cwd::Worktree) | Self::Beside(_) => Ok(None),
            Self::Cwd(Cwd::Empty) => Dir::new().map(|dir| Some(Arc::new(dir))),
            Self::Copy(copy) => Ok(Some(copy.into_dir())),
        }
    }
}

/// What dffy asks the plugin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Request {
    /// `prompt` to the agent `agent` names, or without one to the default
    /// agent.
    Ask {
        agent: Option<String>,
        prompt: String,
        ends: Ends,
    },
    Doctor,
}

/// What a prompt ends with, by whether the plugin hands over what an agent
/// says on the way ([`Heard::Said`]): only then is the answer more than its
/// last message.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Ends {
    pub heard: &'static str,
    pub unheard: &'static str,
    /// The most turns the agent may take, and what the prompt says of that
    /// before its end. Only an agent that the plugin can hold to them gets
    /// them, and only from a plugin that hands over what it says, as one
    /// stopped there gives no last message.
    pub turns: Option<(usize, &'static str)>,
}

impl Request {
    fn method(&self) -> &'static str {
        match self {
            Self::Ask { .. } => "ask",
            Self::Doctor => "doctor",
        }
    }
}

/// An agent's answer: its text, and the lines it proposes in place of the
/// commented ones, when it does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Answer {
    pub text: String,
    pub suggestion: Option<String>,
}

/// What a request says, in order; [`Said::Answered`] ends an ask and
/// [`Said::Checks`] a doctor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Said {
    /// The agent an ask went to, before anything else of it.
    Asking(Agent),
    /// What the agent is doing: `thinking…`.
    Progress(String),
    Answered(Result<Answer, String>),
    Checks(Result<Vec<Check>, String>),
    /// The plugin isn't found: nothing was asked.
    NotInstalled,
}

/// What comes of an ask besides what it says ([`Said`]), for whoever wants
/// that too ([`Plugin::ask_in`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Heard {
    /// What the agent said since the last of these: whole lines, which make
    /// up all it said one after the other. The last may be its answer. It's
    /// text that may hold anything.
    Said(String),
    /// The files it read, as paths in the directory it ran in, or whole ones
    /// in the one beside that, sorted: once, just before its answer. `None`
    /// when that isn't known, which isn't to say that it read none.
    Read(Option<Vec<String>>),
    /// What it used: once, before its answer or its failure, if the plugin
    /// says.
    Used(Used),
    /// It was stopped at the ask's turns, before it said all it would: just
    /// before its answer, which is then what it said until then.
    OutOfTurns,
}

/// The most bytes of [`Heard::Said`] taken from one ask.
pub(crate) const MAX_SAID: usize = 1 << 20;

/// A running agent plugin: one process, started again when it crashes,
/// that answers requests. Requests made before it has initialized wait for
/// it. Cloning shares the process.
#[derive(Clone)]
pub(crate) struct Plugin(rpc::Client<Init, State, Ask>);

/// A request made, to cancel: it still ends, saying it was cancelled.
pub(crate) type Run = rpc::Run<Init, State, Ask>;

type Shared = rpc::Shared<Init, State, Ask>;
type Guard<'a> = rpc::Guard<'a, Init, State, Ask>;

const KIND: rpc::Kind<Init, State, Ask> = rpc::Kind {
    thread: "dffy-agent",
    protocol: PROTOCOL,
    init_params,
    grace: GRACE,
    restarts: true,
    initialized: |_, result| Init::decode(result),
    answered,
    notified,
    failed: |mut pending, why| pending.request.end(Err(why)),
};

/// What dffy keeps of the plugin, under its client's lock.
pub(crate) struct State {
    /// Passed in `initialize` as they are.
    config: Settings,
    /// The working tree an ask's agent reads, absolute.
    cwd: String,
}

/// A request, waiting for its answer.
pub(crate) struct Ask {
    method: &'static str,
    deliver: Box<dyn FnMut(Said) + Send>,
    hear: Box<dyn FnMut(Heard) + Send>,
    /// How many bytes of [`Heard::Said`] there have been.
    said: usize,
    /// Where its agent runs, when that isn't the working tree: kept until
    /// the request ends.
    dir: Option<Arc<Dir>>,
    /// The directory it reads beside that.
    beside: Option<PathBuf>,
}

impl Ask {
    /// Ends the request with what `outcome` says: an ask's answer, or a
    /// doctor's checks, read from `outcome`'s result.
    fn end(&mut self, outcome: Result<&Value, String>) {
        if let Ok(result) = outcome {
            if result.get("stopped").and_then(Value::as_str) == Some("turns") {
                (self.hear)(Heard::OutOfTurns);
            }
            let files = files_read(result, self.beside.as_deref());
            (self.hear)(Heard::Read(files));
        }
        let said = match self.method {
            "doctor" => Said::Checks(outcome.and_then(review::checks)),
            _ => Said::Answered(outcome.and_then(answer)),
        };
        (self.deliver)(said);
    }
}

fn init_params(state: &State) -> String {
    let Settings {
        agent,
        model,
        effort,
    } = &state.config;
    let mut out = String::new();
    for (key, value) in [("agent", agent), ("model", model), ("effort", effort)] {
        if let Some(value) = value {
            let _ = write!(out, ",\"{key}\":");
            json::string(&mut out, value);
        }
    }
    out
}

/// The files an `ask` result says its agent read, as paths in the directory
/// it ran in, and whole ones in the directory `beside`, each once; `None`
/// when it doesn't say.
fn files_read(result: &Value, beside: Option<&Path>) -> Option<Vec<String>> {
    let inside = |path: &&str| {
        let path = Path::new(path);
        let there = beside.and_then(|dir| path.strip_prefix(dir).ok());
        let mut parts = there.unwrap_or(path).components().peekable();
        parts.peek().is_some() && parts.all(|part| matches!(part, Component::Normal(_)))
    };
    let files = result.get("read")?.as_array()?.iter();
    let mut files: Vec<String> = (files.filter_map(Value::as_str))
        .filter(inside)
        .map(str::to_owned)
        .collect();
    files.sort_unstable();
    files.dedup();
    Some(files)
}

/// An `ask` result: its text, and its suggestion when it has one.
fn answer(result: &Value) -> Result<Answer, String> {
    let text = text(result, "text").ok_or("its answer has no text")?;
    let suggestion = match result.get("suggestion") {
        None | Some(Value::Null) => None,
        Some(suggestion) => Some(
            suggestion
                .as_str()
                .ok_or("its suggestion isn't text")?
                .to_owned(),
        ),
    };
    Ok(Answer { text, suggestion })
}

impl Plugin {
    /// Starts `program` detached from the terminal, in `root`, the working
    /// tree its agents read, or where dffy runs, with the `config` for it.
    pub(crate) fn start(
        program: &Program,
        root: Option<&Path>,
        config: Settings,
    ) -> io::Result<Self> {
        let cwd = root.map(|r| r.to_string_lossy().into_owned());
        Self::spawn(
            rpc::detached(program, root),
            State {
                config,
                cwd: cwd.unwrap_or_default(),
            },
        )
    }

    fn spawn(command: rpc::MakeCommand, state: State) -> io::Result<Self> {
        rpc::Client::spawn(PROGRAM.to_owned(), command, None, KIND, state).map(Self)
    }

    /// Hands what's known of the plugin to `ready` once it has initialized,
    /// or why it can't: now, if it has.
    pub(crate) fn on_ready(&self, ready: impl FnOnce(Result<Ready, String>) + Send + 'static) {
        (self.0).on_ready(move |init| ready(init.map(Init::ready)));
    }

    /// [`Plugin::on_ready`], for what waits to know: for as long as
    /// [`Plugin::on_handoff`] does.
    pub(crate) fn on_listed(&self, ready: impl FnOnce(Result<Ready, String>) + Send + 'static) {
        self.when_ready(|init| Ok(init.ready()), ready);
    }

    /// Initialized, and not since exited.
    pub(crate) fn ready(&self) -> bool {
        self.0.lock().ready()
    }

    /// Hands `ready` the agent a thread goes to, picked with `config`, the
    /// config's `agent`, as [`Init::handoff`] picks, once the plugin has
    /// initialized, or why there's none: now, if it has, else from a thread
    /// of its own, which says so when `initialize` doesn't answer in
    /// [`rpc::DESCRIBE_TIMEOUT`] and drops an answer after that.
    pub(crate) fn on_handoff(
        &self,
        config: Option<String>,
        ready: impl FnOnce(Result<Handoff, String>) + Send + 'static,
    ) {
        self.when_ready(move |i| i.handoff(config.as_deref()).cloned(), ready);
    }

    /// Hands `ready` what `read` makes of `initialize`'s answer once the
    /// plugin has initialized, or why there's none, as
    /// [`Plugin::on_handoff`] does.
    fn when_ready<T: Send + 'static>(
        &self,
        read: impl FnOnce(&Init) -> Result<T, String> + Send + 'static,
        ready: impl FnOnce(Result<T, String>) + Send + 'static,
    ) {
        let (tx, rx) = mpsc::channel();
        (self.0).on_ready(move |init| {
            tx.send(init.and_then(read)).ok();
        });
        if let Ok(to) = rx.try_recv() {
            return ready(to);
        }
        std::thread::spawn(move || {
            let to = match rx.recv_timeout(rpc::DESCRIBE_TIMEOUT) {
                Ok(to) => to,
                Err(mpsc::RecvTimeoutError::Timeout) => Err(format!(
                    "{PROGRAM}'s initialize didn't answer in {}s",
                    rpc::DESCRIBE_TIMEOUT.as_secs()
                )),
                // Closed, as dffy quits.
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            };
            ready(to);
        });
    }

    /// Sends `request`, and each thing it says to `deliver` from a thread of
    /// the plugin's; `deliver` mustn't call back into the plugin. An ask
    /// names its agent once the plugin has initialized, which decides the
    /// default, and ends at once when no listed agent has that name; it
    /// waits for that as a handoff does ([`Plugin::on_handoff`]), and ends
    /// saying so when `initialize` doesn't answer in time.
    pub(crate) fn request(
        &self,
        request: &Request,
        deliver: impl FnMut(Said) + Send + 'static,
    ) -> Run {
        self.request_in(Cwd::Worktree, request, deliver)
    }

    /// [`Plugin::request`], an ask's agent running in `cwd`.
    pub(crate) fn request_in(
        &self,
        cwd: Cwd,
        request: &Request,
        deliver: impl FnMut(Said) + Send + 'static,
    ) -> Run {
        self.ask_in(cwd, request, |_| {}, deliver)
    }

    /// [`Plugin::request`], an ask's agent running in `place`, which is
    /// dropped once the ask ends if it's a copy. `hear` gets what the agent
    /// says and reads on the way, and mustn't call back into the plugin
    /// either.
    pub(crate) fn ask_in(
        &self,
        place: impl Into<Place>,
        request: &Request,
        hear: impl FnMut(Heard) + Send + 'static,
        deliver: impl FnMut(Said) + Send + 'static,
    ) -> Run {
        let place = place.into();
        let beside = place.beside();
        let asked = request.clone();
        let named = beside.clone();
        let params = move |shared: &Shared, id: u64| {
            let mut inner = shared.lock();
            let Request::Ask {
                agent,
                prompt,
                ends,
            } = &asked
            else {
                return Some("{}".to_owned());
            };
            let picked = (inner.init.as_ref())
                .ok_or_else(|| "it hasn't initialized".to_owned())
                .and_then(|init| Ok((init, init.pick(agent.as_deref()).cloned()?)))
                .and_then(|(init, agent)| {
                    let dir = place.dir();
                    let can = (init.beside, init.untrusted);
                    let end = if init.said { ends.heard } else { ends.unheard };
                    let held = init.said && init.turns.contains(&agent.name);
                    let turns = ends.turns.filter(|_| held);
                    dir.map(|dir| (agent, dir, can, (end, turns)))
                        .map_err(|e| format!("no empty directory for the agent: {e}"))
                });
            match picked {
                Ok((agent, dir, (takes_beside, takes_untrusted), (end, turns))) => {
                    let mut params = String::from("{\"agent\":");
                    json::string(&mut params, &agent.name);
                    params.push_str(",\"prompt\":");
                    let said = turns.map_or("", |(_, said)| said);
                    json::string(&mut params, &format!("{prompt}{said}{end}"));
                    params.push_str(",\"cwd\":");
                    let dir_path = (dir.as_ref()).map(|dir| dir.path().to_string_lossy());
                    json::string(&mut params, dir_path.as_deref().unwrap_or(&inner.kind.cwd));
                    if let Some(beside) = named.as_ref().filter(|_| takes_beside) {
                        params.push_str(",\"beside\":");
                        json::string(&mut params, &beside.to_string_lossy());
                    }
                    // What isn't the working tree's may be anyone's.
                    if dir.is_some() && takes_untrusted {
                        params.push_str(",\"untrusted\":true");
                    }
                    if let Some((turns, _)) = turns {
                        let _ = write!(params, ",\"turns\":{turns}");
                    }
                    params.push('}');
                    if let Some(pending) = inner.pending.get_mut(&id) {
                        pending.request.dir = dir;
                        (pending.request.deliver)(Said::Asking(agent));
                    }
                    Some(params)
                }
                Err(why) => {
                    if let Some(mut pending) = inner.pending.remove(&id) {
                        pending.request.end(Err(why));
                    }
                    None
                }
            }
        };
        let ask = Ask {
            method: request.method(),
            deliver: Box::new(deliver),
            hear: Box::new(hear),
            said: 0,
            dir: None,
            beside,
        };
        let run = self.0.request(request.method(), ask, params);
        if matches!(request, Request::Ask { .. }) && !self.ready() {
            let waiting = run.clone();
            self.when_ready(
                |_| Ok(()),
                move |ready| {
                    if let Err(why) = ready {
                        waiting.give_up(why);
                    }
                },
            );
        }
        run
    }

    /// Asks the plugin to shut down, which stops every ask still running,
    /// waits a moment for it to exit, then kills it with whatever it
    /// started.
    pub(crate) fn close(&self) {
        self.0.close();
        // dffy may exit before anything else drops them.
        for pending in self.0.lock().pending.values_mut() {
            pending.request.dir = None;
        }
    }

    /// Has a panic close the plugin as [`Plugin::close`] does, before the
    /// panic hook's kill, which misses the agents it runs: each is in a
    /// process group of its own.
    pub(crate) fn close_on_panic(&self) {
        self.0.shut_down_on_panic();
    }
}

/// A response to `pending`'s request, which it ends.
fn answered(shared: &Shared, inner: Guard<'_>, mut pending: Pending<Ask>, value: &Value) {
    drop(inner);
    let error = value.get("error").and_then(|error| error.get("data"));
    let took = value.get("result").or(error).and_then(|of| of.get("took"));
    if let Some(took) = took {
        (pending.request.hear)(Heard::Used(Used::decode(took)));
    }
    let method = pending.request.method;
    let outcome = match (value.get("result"), value.get("error")) {
        (_, Some(error)) if *error != Value::Null => {
            Err(rpc::error_message(shared.name(), method, error))
        }
        (Some(result), _) => Ok(result),
        (None, _) => Err(format!(
            "{} {method}: an answer without a result",
            shared.name()
        )),
    };
    pending.request.end(outcome);
}

/// A notification from the plugin: an ask's progress, a few printable
/// words, which dffy shows as they are, or what its agent says.
fn notified(_: &Shared, mut inner: Guard<'_>, method: &str, params: &Value) {
    let request = params.get("request").and_then(rpc::request_id);
    let Some(pending) = request
        .and_then(|id| inner.pending.get_mut(&id))
        .filter(|p| !p.ended)
    else {
        return;
    };
    let ask = &mut pending.request;
    match method {
        "progress" => {
            if let Some(progress) = text(params, "progress").filter(|p| printable(p, 40)) {
                (ask.deliver)(Said::Progress(progress));
            }
        }
        "said" => {
            if let Some(mut said) = text(params, "text") {
                // What there's room for of a longer one, so that whoever
                // hears as much as there may be knows that there's more.
                let most = said.len().min(MAX_SAID - ask.said);
                let fits = (0..=most).rev().find(|&at| said.is_char_boundary(at));
                said.truncate(fits.unwrap_or_default());
                ask.said += said.len();
                if !said.is_empty() {
                    (ask.hear)(Heard::Said(said));
                }
            }
        }
        _ => {}
    }
}

/// The plugin's checks of the agents, for `dffy doctor`: a process of its
/// own, which probes them again, with the `config` for it.
pub(crate) fn doctor(program: &Program, config: Settings) -> Result<Vec<Check>, String> {
    let plugin =
        Plugin::start(program, None, config).map_err(|e| format!("couldn't start it: {e}"))?;
    let (tx, rx) = mpsc::channel();
    plugin.request(&Request::Doctor, move |said| {
        tx.send(said).ok();
    });
    let until = Instant::now() + DOCTOR_TIMEOUT;
    let checks = loop {
        match rx.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok(Said::Checks(checks)) => break checks,
            Ok(_) => {}
            Err(_) => {
                break Err(format!(
                    "its doctor didn't answer in {}s",
                    DOCTOR_TIMEOUT.as_secs()
                ));
            }
        }
    };
    plugin.close();
    checks
}

#[cfg(test)]
mod tests;
