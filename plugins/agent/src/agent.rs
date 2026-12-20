//! The agents an ask can go to and their recipes: the arguments that keep
//! each one read-only, which the recipe enforces rather than the prompt
//! asks for. The recipes target the current release of each CLI, with no
//! version checks; a release that breaks one gets the recipe fixed here. A
//! custom command is the user's, flags and all.

use std::collections::VecDeque;
use std::io::{BufRead as _, BufReader, Read, Write as _};
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use rustix::process::{Pid, Signal, WaitId, WaitIdOptions};
use serde_json::{Value, json};

use crate::reads::{Reads, without_at};
use crate::server::{FAILED, Failure, LOGGED_OUT, Out, UNAVAILABLE};
use crate::took::{Took, Used};

/// How long each of `doctor`'s probes may take: `--version`, and asking
/// whether it's logged in. dffy waits longer for the whole `doctor`, so a
/// probe that doesn't answer is said in its own row.
const PROBE_TIMEOUT: Duration = Duration::from_secs(2);

/// How long asking an agent's CLI whether it's logged in may take, after
/// an ask failed.
const AUTH_TIMEOUT: Duration = Duration::from_secs(5);

/// How long after an agent failed as its service is busy it's asked again.
const BUSY_WAIT: Duration = Duration::from_secs(20);

/// What an agent says within this long goes to dffy together.
const TOGETHER: Duration = Duration::from_millis(200);

/// The most bytes of what an agent says that dffy is handed before the
/// answer.
const MAX_SAID: usize = 1 << 20;

/// A built-in agent: how it's run so it only reads, and how what it prints
/// is read. To add one, follow "Add an agent recipe" in docs/design.md.
struct Recipe {
    /// Its program on `PATH`, and its `name` in `initialize`.
    name: &'static str,
    args: &'static [&'static str],
    /// The flag that names the model to run.
    model_flag: &'static str,
    /// The flag that holds it to an ask's `turns`, for a CLI that has one.
    /// It's left out of `doctor`'s check of the flags, as Claude's help
    /// doesn't list it.
    turns_flag: Option<&'static str>,
    /// The arguments that have it think this hard.
    effort: fn(&str) -> [String; 2],
    /// The flag that names the worktree after `args`, for a CLI that
    /// doesn't take it from its directory alone.
    worktree_flag: Option<&'static str>,
    /// The flag that names, last, a directory to read besides its own, for
    /// a CLI that reads nothing elsewhere.
    beside_flag: Option<&'static str>,
    /// Its arguments, besides, for an ask about what a stranger may have
    /// written: what of the user's own setup reaches out of the recipe is
    /// turned off.
    untrusted: &'static [&'static str],
    /// What such an ask's agent may still do, as the user is told before
    /// one: `can read your other files`.
    still: &'static str,
    /// How its replies are labeled; `None` for none.
    mark: Option<&'static str>,
    /// What the recipe allows, for `doctor`.
    said: &'static str,
    /// `said` in a few words, for `dffy doctor`'s row of the agent.
    brief: &'static str,
    login: Login,
    /// What to run to log in, as a failed ask says it.
    log_in: &'static str,
    /// Reads one event of its stdout into the stream, the answer or failure
    /// included, by whatever rule the CLI's output needs, and the files it
    /// read: the progress to show, if any.
    event: fn(&mut Stream, &Value) -> Option<&'static str>,
}

/// How a failed run tells it isn't logged in.
enum Login {
    /// Its CLI's status command, which exits 1 when it isn't.
    Status(&'static [&'static str]),
    /// stderr lines holding one of these, as its start prints them.
    Stderr(&'static [&'static str]),
}

/// The built-in agents, in the order `initialize` lists them.
static RECIPES: [Recipe; 3] = [
    Recipe {
        name: "claude",
        // Only the tools that read and search: `--tools` leaves MCP
        // servers' tools, so they're denied apart and only the flag's
        // servers load, none; user settings only, so the reviewed
        // repository's hooks don't run. Its words come as they're
        // written, and whole after.
        args: &[
            "-p",
            "--verbose",
            "--output-format",
            "stream-json",
            "--include-partial-messages",
            "--tools",
            "Read,Grep,Glob",
            "--disallowedTools",
            "mcp__*",
            "--strict-mcp-config",
            "--setting-sources",
            "user",
            "--no-session-persistence",
            "--permission-mode",
            "dontAsk",
        ],
        model_flag: "--model",
        turns_flag: Some("--max-turns"),
        effort: |effort| ["--effort".to_owned(), effort.to_owned()],
        worktree_flag: None,
        beside_flag: Some("--add-dir"),
        untrusted: &[],
        still: "runs your own hooks",
        mark: None,
        said: "read-only: Read, Grep and Glob only, MCP tools denied, user settings only",
        brief: "read-only: Read, Grep, Glob",
        login: Login::Status(&["auth", "status"]),
        log_in: "claude auth login",
        event: claude_event,
    },
    Recipe {
        name: "codex",
        // Its shell in its read-only sandbox, which the OS holds to no
        // writes and no network, and web search off. The user's own setup
        // loads as in their normal use, MCP servers and hooks included,
        // which run outside the sandbox: not for what may be a stranger's,
        // nor the connectors of their account, nor the rules that let a
        // command out. Codex refuses to run outside a git repository, where
        // an ask's empty directory is, to keep its edits from files no one
        // can get back; this one makes none.
        args: &[
            "exec",
            "--json",
            "--sandbox",
            "read-only",
            "--ephemeral",
            "-c",
            "web_search=\"disabled\"",
            "--skip-git-repo-check",
        ],
        model_flag: "-m",
        turns_flag: None,
        effort: |effort| {
            let quoted = json!(effort);
            ["-c".to_owned(), format!("model_reasoning_effort={quoted}")]
        },
        worktree_flag: Some("-C"),
        // Its sandbox holds it to no writes, and lets it read anything.
        beside_flag: None,
        untrusted: &[
            "--ignore-user-config",
            "--ignore-rules",
            "--disable",
            "hooks",
            "--disable",
            "apps",
        ],
        still: "can read your other files",
        mark: Some("read-only sandbox"),
        said: "read-only sandbox: commands may run, no writes, no network, web search off",
        brief: "read-only sandbox",
        login: Login::Status(&["login", "status"]),
        log_in: "codex login",
        event: codex_event,
    },
    Recipe {
        name: "pi",
        // Only the tools that read and search, with no MCP servers, the
        // reviewed repository's trust-gated config ignored, and no network
        // but the model's. No OS sandbox: `read` reaches any path, and the
        // user's own extensions still load.
        args: &[
            "--mode",
            "json",
            "--no-session",
            "--tools",
            "read,grep,find,ls",
            "--no-mcp",
            "--no-approve",
            "--offline",
        ],
        model_flag: "--model",
        turns_flag: None,
        effort: |effort| ["--thinking".to_owned(), effort.to_owned()],
        worktree_flag: None,
        beside_flag: None,
        untrusted: &[],
        still: "can read your files, runs your extensions",
        mark: Some("read-only tools"),
        said: "read-only tools: read, grep, find and ls only, MCP off, \
               project config ignored, offline; no sandbox",
        brief: "read-only tools · no sandbox",
        login: Login::Stderr(&["No API key found", "No models available"]),
        log_in: "pi auth login <provider>",
        event: pi_event,
    },
];

/// How a review thread is handed to an agent run interactively, in its
/// normal mode with none of a recipe's flags, for Fix with agent in dffy:
/// its arguments, an item `{prompt}` being where dffy puts the thread's
/// prompt, or with `clipboard` none, dffy putting the prompt on the
/// clipboard for the user to paste.
struct Handoff {
    /// Its program on `PATH`, and its `name` in `initialize`.
    name: &'static str,
    args: &'static [&'static str],
    clipboard: bool,
}

/// The agents a thread can be handed to, in the order dffy picks the first
/// found. Amp has no recipe, as it has no read-only mode an ask could rely
/// on, and takes its first message only on stdin, which an interactive
/// session keeps for the user.
static HANDOFFS: [Handoff; 4] = [
    Handoff {
        name: "claude",
        args: &["{prompt}"],
        clipboard: false,
    },
    Handoff {
        name: "codex",
        args: &["{prompt}"],
        clipboard: false,
    },
    Handoff {
        name: "pi",
        args: &["{prompt}"],
        clipboard: false,
    },
    Handoff {
        name: "amp",
        args: &[],
        clipboard: true,
    },
];

/// What an agent is asked.
#[derive(Clone, Copy)]
pub(crate) struct Ask<'a> {
    pub prompt: &'a str,
    /// Where it runs.
    pub cwd: &'a Path,
    /// A directory it reads besides.
    pub beside: Option<&'a Path>,
    /// It's about what a stranger may have written.
    pub untrusted: bool,
    /// The most turns it may take, where its recipe can hold it to that.
    pub turns: Option<u64>,
}

/// An agent an ask can name.
pub(crate) struct Agent {
    name: &'static str,
    /// `None` for a custom command.
    recipe: Option<&'static Recipe>,
    /// Its program by absolute path, or why there's none.
    program: Result<PathBuf, String>,
    /// A custom command's arguments, or the model and the effort the config
    /// names, as the recipe's CLI takes them.
    args: Vec<String>,
    /// Those as the config names them: `sonnet · low`.
    with: Option<String>,
    mark: Option<&'static str>,
}

/// What dffy's config has for the plugin, as dffy passed it.
#[derive(Clone)]
struct Config {
    agent: Option<String>,
    model: Option<String>,
    effort: Option<String>,
}

impl Config {
    /// What `initialize`'s `params` have of it.
    fn of(params: &Value) -> Self {
        let value = |key: &str| {
            let value = params[key].as_str().map(str::trim);
            value.filter(|value| !value.is_empty()).map(str::to_owned)
        };
        Self {
            agent: value("agent"),
            model: value("model"),
            effort: value("effort"),
        }
    }
}

/// The agents found, as `initialize` looked for them.
pub(crate) struct Agents {
    list: Vec<Agent>,
    /// The agents a thread can be handed to that are on `PATH`, each with
    /// its program.
    handoffs: Vec<(&'static Handoff, PathBuf)>,
    config: Config,
}

impl Agents {
    /// [`Agents::find`] with the config that `initialize`'s `params` have.
    pub(crate) fn probe(params: &Value) -> Self {
        Self::find(Config::of(params))
    }

    /// Looks for each recipe's and handoff's program on `PATH`, and a
    /// custom command when the config's `agent` is one: a value with a
    /// space. Any other value names the default agent. Nothing is run.
    fn find(config: Config) -> Self {
        let custom = (config.agent.as_deref()).filter(|c| c.contains(char::is_whitespace));
        let mut list: Vec<Agent> = custom.map(custom_agent).into_iter().collect();
        list.extend(RECIPES.iter().map(|recipe| built_in(recipe, &config)));
        let handoffs = (HANDOFFS.iter())
            .filter_map(|handoff| Some((handoff, on_path(handoff.name)?)))
            .collect();
        Self {
            list,
            handoffs,
            config,
        }
    }

    /// `initialize`'s `handoffs`: how a thread is handed to each agent
    /// found, by its program's absolute path.
    pub(crate) fn handoffs(&self) -> Value {
        (self.handoffs.iter())
            .map(|(handoff, program)| {
                let mut said =
                    json!({"name": handoff.name, "program": program, "args": handoff.args});
                if handoff.clipboard {
                    said["prompt"] = json!("clipboard");
                }
                said
            })
            .collect()
    }

    fn ready(&self) -> impl Iterator<Item = &Agent> {
        self.list.iter().filter(|a| a.ready())
    }

    /// The agent an ask without a name goes to: a custom command, then the
    /// one the config names, then the first that can run.
    fn default(&self) -> Option<&'static str> {
        let named = self.config.agent.as_deref();
        self.ready()
            .find(|a| a.recipe.is_none())
            .or_else(|| self.ready().find(|a| Some(a.name) == named))
            .or_else(|| self.ready().next())
            .map(|a| a.name)
    }

    /// `initialize`'s `agents`: those that can run, with the default.
    pub(crate) fn listed(&self) -> Value {
        let default = self.default();
        self.ready()
            .map(|a| {
                let mut said = json!({
                    "name": a.name,
                    "default": Some(a.name) == default,
                    "mark": a.mark,
                    // A command of the user's is held to nothing.
                    "still": a.recipe.map_or("can do all you can", |recipe| recipe.still),
                });
                if let Some(with) = &a.with {
                    said["with"] = json!(with);
                }
                if a.recipe.is_some_and(|recipe| recipe.turns_flag.is_some()) {
                    said["turns"] = json!(true);
                }
                said
            })
            .collect()
    }

    pub(crate) fn get(&self, name: &str) -> Result<&Agent, Failure> {
        self.list.iter().find(|a| a.name == name).ok_or_else(|| {
            let ready: Vec<&str> = self.ready().map(|a| a.name).collect();
            let ready = if ready.is_empty() {
                "none is installed".to_owned()
            } else {
                ready.join(", ")
            };
            Failure::params(format!("no agent named {name}; {ready}"))
        })
    }

    /// For `dffy doctor`: each agent found, looked for again, what its
    /// `--version` says, how its recipe runs it, failed when its `--help`
    /// doesn't list one of the recipe's flags, and whether it's logged in. An agent not installed fails only when the config names it, or
    /// when no agent can answer. A name the config gives an agent without
    /// a recipe, which only Fix with agent starts, gets a row of its own.
    /// The agents are probed side by side, each probe for
    /// [`PROBE_TIMEOUT`] at most, and their rows kept in order.
    pub(crate) fn doctor(&self) -> Value {
        let fresh = Self::find(self.config.clone());
        let mut checks = Vec::new();
        if let Some(named) = fresh.config.agent.as_deref().filter(|c| {
            !c.contains(char::is_whitespace) && !fresh.list.iter().any(|a| a.name == *c)
        }) {
            let row = if !HANDOFFS.iter().any(|h| h.name == named) {
                let names: Vec<String> = (RECIPES.iter().map(|r| r.name.to_owned()))
                    .chain(
                        (HANDOFFS.iter())
                            .filter(|h| !RECIPES.iter().any(|r| r.name == h.name))
                            .map(|h| format!("{} (Fix with agent only)", h.name)),
                    )
                    .collect();
                check(
                    "agent",
                    false,
                    &format!(
                        "{named} names no agent: {}, or a command and its arguments",
                        names.join(", ")
                    ),
                )
            } else if fresh.handoffs.iter().any(|(h, _)| h.name == named) {
                let asks =
                    (fresh.default()).map_or_else(String::new, |d| format!("; asks go to {d}"));
                check(
                    "agent",
                    true,
                    &format!("{named} is used for Fix with agent only{asks}"),
                )
            } else {
                check(
                    "agent",
                    false,
                    &format!("{named} is used for Fix with agent only, and isn't installed"),
                )
            };
            checks.push(row);
        }
        let any_ready = fresh.ready().next().is_some();
        let configured = fresh.config.agent.as_deref();
        let rows: Vec<Vec<Value>> = std::thread::scope(|scope| {
            let probes: Vec<_> = (fresh.list.iter())
                .map(|agent| scope.spawn(move || agent.checks(configured, any_ready)))
                .collect();
            probes
                .into_iter()
                .map(|probe| probe.join().unwrap_or_default())
                .collect()
        });
        checks.extend(rows.into_iter().flatten());
        json!({ "checks": checks })
    }
}

fn check(name: &str, ok: bool, detail: &str) -> Value {
    json!({"name": name, "ok": ok, "detail": detail})
}

/// A check with the few words `dffy doctor` folds into the agent's row,
/// given only when they differ from `detail`.
fn check_brief(name: &str, ok: bool, detail: &str, brief: &str) -> Value {
    let mut check = check(name, ok, detail);
    if brief != detail {
        check["brief"] = json!(brief);
    }
    check
}

/// The version in what `--version` printed: its first word with a digit,
/// as `2.1.329` in `2.1.329 (Claude Code)` or `0.44.0` in
/// `codex-cli 0.44.0`.
fn version_number(said: &str) -> &str {
    said.split_whitespace()
        .find(|w| w.starts_with(|c: char| c.is_ascii_digit()))
        .unwrap_or(said)
}

/// The flags of the recipe and those `more` that `help`, its CLI's
/// `--help`, doesn't list.
fn unknown_flags<'a>(recipe: &'a Recipe, more: &'a [String], help: &str) -> Vec<&'a str> {
    let listed = |flag: &str| {
        help.match_indices(flag).any(|(at, _)| {
            let before = help[..at].chars().next_back();
            let after = help[at + flag.len()..].chars().next();
            let word = |c: char| c.is_alphanumeric() || c == '-' || c == '_';
            !before.is_some_and(word) && !after.is_some_and(word)
        })
    };
    let mut unknown: Vec<&str> = (recipe.args.iter().copied())
        .chain(recipe.worktree_flag)
        .chain(recipe.untrusted.iter().copied())
        .chain(recipe.beside_flag)
        .chain(more.iter().map(String::as_str))
        .filter(|arg| arg.starts_with('-') && !listed(arg))
        .collect();
    unknown.dedup();
    unknown
}

/// A probe that didn't answer in its time, and was killed.
#[derive(Debug, PartialEq, Eq)]
struct Late;

/// What a row says of `command`, a probe that didn't answer.
fn late(command: &str) -> String {
    format!("`{command}` didn't answer in {}s", PROBE_TIMEOUT.as_secs())
}

/// An absolute `PATH` entry's executable `name`: a relative entry would
/// let the reviewed repository supply the agent.
fn on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .find(|p| executable(p))
}

fn executable(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

fn built_in(recipe: &'static Recipe, config: &Config) -> Agent {
    let mut args = Vec::new();
    if let Some(model) = &config.model {
        args.extend([recipe.model_flag.to_owned(), model.clone()]);
    }
    if let Some(effort) = &config.effort {
        args.extend((recipe.effort)(effort));
    }
    let with = [&config.model, &config.effort];
    let with: Vec<&str> = with.into_iter().flatten().map(String::as_str).collect();
    Agent {
        name: recipe.name,
        recipe: Some(recipe),
        program: on_path(recipe.name).ok_or_else(|| "not installed".to_owned()),
        args,
        with: (!with.is_empty()).then(|| with.join(" · ")),
        mark: recipe.mark,
    }
}

/// The first line `program --version` prints, when it runs and succeeds.
fn version(program: &Path) -> Result<Option<String>, Late> {
    let ran = run_for(Command::new(program).arg("--version"), PROBE_TIMEOUT)?;
    Ok(ran
        .filter(|(status, _)| status.success())
        .and_then(|(_, out)| {
            out.lines()
                .map(str::trim)
                .find(|l| !l.is_empty())
                .map(str::to_owned)
        }))
}

/// What the CLI's `--help` prints for the recipe's command: after the
/// recipe's words before its first flag, as `codex exec`. `None` when it
/// doesn't run or prints nothing.
fn help(program: &Path, recipe: &Recipe) -> Result<Option<String>, Late> {
    let command = recipe.args.iter().take_while(|a| !a.starts_with('-'));
    let ran = run_for(
        Command::new(program).args(command).arg("--help"),
        PROBE_TIMEOUT,
    )?;
    Ok(ran.map(|(_, out)| out).filter(|out| !out.trim().is_empty()))
}

/// The configured command: its first word a name on `PATH` or an absolute
/// path, then its arguments, split at spaces, with no shell between.
fn custom_agent(command: &str) -> Agent {
    let mut words = command.split_whitespace().map(str::to_owned);
    let program = words.next().unwrap_or_default();
    let found = if program.contains('/') {
        let path = PathBuf::from(&program);
        if path.is_absolute() && executable(&path) {
            Ok(path)
        } else {
            Err(format!("{program} isn't an executable at an absolute path"))
        }
    } else {
        on_path(&program).ok_or_else(|| format!("{program} isn't on PATH"))
    };
    Agent {
        name: "custom",
        recipe: None,
        program: found,
        args: words.collect(),
        with: None,
        mark: Some("custom"),
    }
}

/// [`BUSY_WAIT`], or for the tests as long as they say.
fn busy_wait() -> Duration {
    let secs = std::env::var("DFFY_AGENT_BUSY_SECS").ok();
    let secs = secs.and_then(|secs| secs.parse().ok());
    secs.map_or(BUSY_WAIT, Duration::from_secs)
}

/// Whether `why`, what an agent's CLI failed with, is that its service is
/// overloaded or takes no more for the moment. A plan's limit that's used up
/// for hours isn't that.
fn is_busy(why: &str) -> bool {
    let why = why.to_lowercase();
    let says = [
        "overloaded",
        "rate limit",
        "rate_limit",
        "too many requests",
        "at capacity",
    ];
    // HTTP's for too many requests, and Anthropic's for overloaded.
    let mut words = why.split(|c: char| !c.is_alphanumeric());
    says.iter().any(|says| why.contains(says)) || words.any(|word| matches!(word, "429" | "529"))
}

/// Whether `why`, what an agent's CLI failed with, is that its service
/// doesn't take its login: HTTP's 401, by its number or its name.
fn is_unauthorized(why: &str) -> bool {
    let mut words = why.split(|c: char| !c.is_alphanumeric());
    words.any(|word| word == "401" || word.eq_ignore_ascii_case("unauthorized"))
}

fn kill_group(group: Pid) {
    // Gone already when it exited.
    rustix::process::kill_process_group(group, Signal::KILL).ok();
}

/// Runs `command` outside the worktree to its end, or kills it with its
/// group after `limit`: its status and stdout, `None` when it can't run.
fn run_for(command: &mut Command, limit: Duration) -> Result<Option<(ExitStatus, String)>, Late> {
    let Ok(child) = command
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
    else {
        return Ok(None);
    };
    let group = Pid::from_child(&child);
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || tx.send(child.wait_with_output()).ok());
    if let Ok(output) = rx.recv_timeout(limit) {
        return Ok(output.ok().map(|output| {
            (
                output.status,
                String::from_utf8_lossy(&output.stdout).into_owned(),
            )
        }));
    }
    kill_group(group);
    Err(Late)
}

/// What a run's stderr said, read to its end.
#[derive(Default)]
struct Stderr {
    /// Why it failed: its first line that starts with `error:`, as a usage
    /// error's does with a hint and the usage after it, else its last line
    /// that isn't blank.
    reason: Option<String>,
    /// Whether a line holds one of the recipe's logged-out words.
    logged_out: bool,
}

fn read_stderr(stream: impl Read, logged_out: &[&str]) -> Stderr {
    let (mut error, mut last, mut out) = (None, None, false);
    for line in BufReader::new(stream).split(b'\n') {
        let Ok(line) = line else { break };
        let line = String::from_utf8_lossy(line.trim_ascii());
        if line.is_empty() {
            continue;
        }
        out = out || logged_out.iter().any(|words| line.contains(words));
        let line: String = line.chars().take(200).collect();
        if error.is_none() && line.to_ascii_lowercase().starts_with("error:") {
            error = Some(line.clone());
        }
        last = Some(line);
    }
    Stderr {
        reason: error.or(last),
        logged_out: out,
    }
}

impl Agent {
    fn ready(&self) -> bool {
        self.program.is_ok()
    }

    fn log_in(&self) -> String {
        let how = self.recipe.map_or("", |r| r.log_in);
        format!("{} isn't logged in; run `{how}`", self.name)
    }

    /// Whether its CLI's status command says it's logged in, asked for
    /// `limit` at most; `None` when it didn't say, and for an agent without
    /// one.
    fn logged_in(&self, limit: Duration) -> Result<Option<bool>, Late> {
        let (Ok(program), Some(Login::Status(args))) =
            (&self.program, self.recipe.map(|r| &r.login))
        else {
            return Ok(None);
        };
        let ran = run_for(Command::new(program).args(*args), limit)?;
        Ok(ran.and_then(|(status, _)| match status.code() {
            Some(0) => Some(true),
            Some(1) => Some(false),
            _ => None,
        }))
    }

    /// `doctor`'s rows for it: why it can't run, a custom command as it
    /// runs, or a recipe's version, recipe and login, the probes side by
    /// side.
    fn checks(&self, configured: Option<&str>, any_ready: bool) -> Vec<Value> {
        let program = match &self.program {
            Ok(program) => program,
            Err(why) => {
                // Only news while another agent can answer and the config
                // doesn't ask for this one.
                let wanted = self.recipe.is_none() || configured == Some(self.name) || !any_ready;
                if wanted {
                    return vec![check(self.name, false, why)];
                }
                let mut note = check(self.name, true, why);
                note["info"] = json!(true);
                return vec![note];
            }
        };
        let Some(recipe) = self.recipe else {
            let command = std::iter::once(program.display().to_string())
                .chain(self.args.iter().cloned())
                .collect::<Vec<_>>()
                .join(" ");
            return vec![check(self.name, true, &command)];
        };
        std::thread::scope(|scope| {
            // A CLI that only says so as a run fails has no check here.
            let auth = match recipe.login {
                Login::Status(args) => Some((args, scope.spawn(|| self.logged_in(PROBE_TIMEOUT)))),
                Login::Stderr(_) => None,
            };
            let help = scope.spawn(|| help(program, recipe));
            let version = match version(program) {
                Ok(Some(said)) => check_brief(self.name, true, &said, version_number(&said)),
                Ok(None) => check(self.name, false, "--version failed"),
                Err(Late) => check(self.name, false, &late(&format!("{} --version", self.name))),
            };
            let name = format!("{} recipe", self.name);
            // Help that couldn't be read says nothing against the recipe.
            let unknown = match help.join() {
                Ok(Ok(Some(help))) => unknown_flags(recipe, &self.args, &help).join(", "),
                _ => String::new(),
            };
            let recipe = if unknown.is_empty() {
                check_brief(&name, true, recipe.said, recipe.brief)
            } else {
                let detail = format!("doesn't know {unknown}: upgrade {}", self.name);
                check(&name, false, &detail)
            };
            let mut rows = vec![version, recipe];
            if let Some((args, probe)) = auth {
                let name = format!("{} auth", self.name);
                rows.push(match probe.join() {
                    Ok(Ok(Some(true))) => check(&name, true, "logged in"),
                    Ok(Ok(Some(false))) => check(&name, false, &self.log_in()),
                    Ok(Err(Late)) => check(
                        &name,
                        false,
                        &late(&format!("{} {}", self.name, args.join(" "))),
                    ),
                    Ok(Ok(None)) | Err(_) => {
                        check(&name, false, "its CLI didn't say whether it's logged in")
                    }
                });
            }
            rows
        })
    }

    /// Asks the agent `ask`, its prompt on its stdin, telling dffy what it's
    /// doing and saying as it goes: `{text, suggestion?, read, took}`. One
    /// whose service is busy is asked again, once. What a failure took is
    /// its data's `took`.
    pub(crate) fn ask(&self, ask: &Ask, out: &Out) -> Result<Value, Failure> {
        let mut took = Took::new();
        let mut answer = self.ask_once(ask, out, &mut took);
        let busy = |of: &Failure| of.code == FAILED && is_busy(&of.message);
        if self.recipe.is_some() && answer.as_ref().is_err_and(busy) {
            out.progress("waiting…");
            if out.wait(busy_wait()) {
                answer = self.ask_once(ask, out, &mut took);
            }
        }
        let took = took.value();
        if took.is_null() {
            return answer;
        }
        match answer {
            Ok(mut said) => {
                said["took"] = took;
                Ok(said)
            }
            Err(failure) => Err(Failure {
                data: json!({ "took": took }),
                ..failure
            }),
        }
    }

    /// [`Agent::ask`], running its program once.
    fn ask_once(&self, ask: &Ask, out: &Out, took: &mut Took) -> Result<Value, Failure> {
        let Ask {
            prompt,
            cwd,
            beside,
            untrusted,
            turns,
        } = *ask;
        let program = self
            .program
            .as_ref()
            .map_err(|why| Failure::new(UNAVAILABLE, format!("{}: {why}", self.name)))?;
        let mut command = Command::new(program);
        match self.recipe {
            Some(recipe) => {
                command.args(recipe.args);
                if untrusted {
                    command.args(recipe.untrusted);
                }
                command.args(&self.args);
                if let (Some(flag), Some(turns)) = (recipe.turns_flag, turns) {
                    command.arg(flag).arg(turns.to_string());
                }
                if let Some(flag) = recipe.worktree_flag {
                    command.arg(flag).arg(cwd);
                }
                if let (Some(flag), Some(beside)) = (recipe.beside_flag, beside) {
                    command.arg(flag).arg(beside);
                }
            }
            None => {
                command.args(&self.args);
            }
        }
        // The user's own hooks run in it: dffy's leaves the prompt out of
        // what the user asked for, as they didn't type it.
        command.current_dir(cwd).env("DFFY_ASK", "1");
        let (status, stream, stderr) = self.run(&mut command, prompt.to_owned(), out)?;
        took.ran(stream.first, stream.used);
        // The server answers it as cancelled; asking whether it's logged in
        // would only delay that.
        if out.cancelled() {
            return Err(Failure::new(FAILED, "cancelled"));
        }
        let ended = || match status.code() {
            _ if status.success() => "it answered nothing".to_owned(),
            Some(code) => format!("exited with status {code}"),
            None => "was killed".to_owned(),
        };
        let answer = match self.recipe {
            None if status.success() && !stream.text.trim().is_empty() => Ok(stream.text),
            None if status.success() => Err(ended()),
            None => Err(stderr.reason.unwrap_or_else(ended)),
            // What it said on the way is all there is of the answer.
            Some(_) if stream.out_of_turns => Ok(stream.last.unwrap_or_default()),
            Some(_) => match (stream.failure, stream.answer) {
                (Some(failure), _) => Err(failure),
                (None, Some(answer)) => Ok(answer),
                (None, None) => Err(stream.error.or(stderr.reason).unwrap_or_else(ended)),
            },
        };
        match answer {
            Ok(answer) => {
                let (text, suggestion) = split_suggestion(&answer);
                let mut said = json!({ "text": text });
                if let Some(suggestion) = suggestion {
                    said["suggestion"] = json!(suggestion);
                }
                if stream.out_of_turns {
                    said["stopped"] = json!("turns");
                }
                // What a command of the user's read isn't known, which isn't
                // to say that it read nothing.
                said["read"] = json!(self.recipe.map(|_| stream.reads.files(cwd, beside)));
                Ok(said)
            }
            // A login that expired is still one to its CLI's status.
            Err(why)
                if stderr.logged_out
                    || self.recipe.is_some() && is_unauthorized(&why)
                    || self.logged_in(AUTH_TIMEOUT) == Ok(Some(false)) =>
            {
                Err(Failure::new(LOGGED_OUT, self.log_in()))
            }
            Err(why) => Err(Failure::new(FAILED, format!("{} failed: {why}", self.name))),
        }
    }

    /// Runs `command` in a process group of its own, which a cancel kills,
    /// with `input` on its stdin: its status, what its stdout said, and what
    /// its stderr did.
    fn run(
        &self,
        command: &mut Command,
        input: String,
        out: &Out,
    ) -> Result<(ExitStatus, Stream, Stderr), Failure> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0)
            .spawn()
            .map_err(|e| Failure::new(FAILED, format!("can't run {}: {e}", self.name)))?;
        let group = Pid::from_child(&child);
        if !out.started(group) {
            kill_group(group);
        }
        let (Some(mut stdin), Some(stdout), Some(stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            kill_group(group);
            child.wait().ok();
            return Err(Failure::new(FAILED, "no pipes"));
        };
        // Apart from the reading, so a prompt larger than the pipe can't
        // wait on an agent that waits to be read.
        let writer = std::thread::spawn(move || {
            // An agent that exits without reading it all says why itself.
            stdin.write_all(input.as_bytes()).ok();
        });
        let logged_out = match self.recipe.map(|r| &r.login) {
            Some(Login::Stderr(words)) => *words,
            _ => &[][..],
        };
        let stderr_said = std::thread::spawn(move || read_stderr(stderr, logged_out));
        let stream = std::thread::scope(|scope| {
            let (words, spoken) = mpsc::channel();
            // Apart from the reading, which waits on the agent.
            scope.spawn(move || hand_over(&spoken, out));
            let mut stream = Stream::new(self.recipe);
            if self.recipe.is_none() {
                stream.say("thinking…", out);
            }
            for line in BufReader::new(stdout).split(b'\n') {
                let Ok(line) = line else { break };
                stream.line(&line, out);
                for text in stream.words.drain(..) {
                    words.send(text).ok();
                }
            }
            stream.broke_off();
            for text in stream.words.drain(..) {
                words.send(text).ok();
            }
            stream
        });
        // Reaped only once nothing can signal its group: until then the
        // exited leader keeps the group's id from being reused.
        let exited = WaitIdOptions::EXITED | WaitIdOptions::NOWAIT;
        while let Err(rustix::io::Errno::INTR) = rustix::process::waitid(WaitId::Pid(group), exited)
        {
        }
        out.ended();
        kill_group(group);
        let status = child
            .wait()
            .map_err(|e| Failure::new(FAILED, format!("{} vanished: {e}", self.name)))?;
        writer.join().ok();
        Ok((status, stream, stderr_said.join().unwrap_or_default()))
    }
}

/// Hands dffy what an agent says, a message or a line at a time from
/// `spoken`: what comes within [`TOGETHER`] at once, and the last as soon
/// as there's no more, as the answer waits for that.
fn hand_over(spoken: &mpsc::Receiver<String>, out: &Out) {
    let mut left = MAX_SAID;
    while let Ok(mut said) = spoken.recv() {
        let until = Instant::now() + TOGETHER;
        while let Ok(more) = spoken.recv_timeout(until.saturating_duration_since(Instant::now())) {
            said.push_str(&more);
        }
        if said.len() > left {
            let fits = (0..=left).rev().find(|&at| said.is_char_boundary(at));
            said.truncate(fits.unwrap_or_default());
            left = 0;
        }
        left = left.saturating_sub(said.len());
        if !said.is_empty() {
            out.said(&said);
        }
    }
}

/// What an agent's stdout said, read as it comes.
struct Stream {
    /// `None` for a custom command.
    recipe: Option<&'static Recipe>,
    /// The progress said last.
    said: &'static str,
    /// A custom command's whole output.
    text: String,
    /// The answer, as the recipe's events give it.
    answer: Option<String>,
    /// A failure that ends the run, whatever the answer.
    failure: Option<String>,
    /// An error said on the way, the failure when no answer came.
    error: Option<String>,
    /// What it said, still to hand over, and when it said something first.
    words: Vec<String>,
    first: Option<Instant>,
    /// What it's writing, for a CLI that streams its words.
    writing: Writing,
    /// The last message it wrote.
    last: Option<String>,
    /// It was stopped at the ask's turns.
    out_of_turns: bool,
    reads: Reads,
    /// What it used, as the recipe's events give it.
    used: Used,
}

/// The words of a block of a message as they're written, each line handed
/// over once it's whole, before the message is.
#[derive(Default)]
struct Writing {
    /// Of the block being written: all of it so far, and how many bytes of
    /// that are handed over.
    text: String,
    handed: usize,
    /// The blocks written whole that their message hasn't come with yet.
    whole: VecDeque<String>,
}

impl Stream {
    fn new(recipe: Option<&'static Recipe>) -> Self {
        Self {
            recipe,
            said: "",
            text: String::new(),
            answer: None,
            failure: None,
            error: None,
            words: Vec::new(),
            first: None,
            writing: Writing::default(),
            last: None,
            out_of_turns: false,
            reads: Reads::default(),
            used: Used::default(),
        }
    }

    /// The agent wrote the message `text`, all of a block of it. What of it
    /// was handed over as it was written isn't again.
    fn spoke(&mut self, text: &str) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        self.last = Some(text.to_owned());
        let writing = &mut self.writing;
        let mut rest = text;
        if let Some(written) = writing.whole.pop_front() {
            if written.trim() == text {
                return;
            }
        } else if let Some(after) = text.strip_prefix(writing.text[..writing.handed].trim_start())
            && !writing.text.is_empty()
        {
            // It came whole before its block ended.
            rest = after;
            writing.text.clear();
            writing.handed = 0;
        }
        self.hand_over(format!("{}\n\n", rest.trim()));
    }

    /// The agent wrote `more` of a block of a message: the lines that's
    /// made whole are handed over.
    fn wrote(&mut self, more: &str) {
        let writing = &mut self.writing;
        writing.text.push_str(more);
        let Some(end) = writing.text[writing.handed..].rfind('\n') else {
            return;
        };
        let end = writing.handed + end + 1;
        let lines = writing.text[writing.handed..end].to_owned();
        writing.handed = end;
        self.hand_over(lines);
    }

    /// The block being written ended: the rest of it is handed over.
    fn wrote_all(&mut self) {
        let writing = &mut self.writing;
        if writing.text.trim().is_empty() {
            writing.text.clear();
            writing.handed = 0;
            return;
        }
        let text = std::mem::take(&mut writing.text);
        let rest = format!(
            "{}\n\n",
            text[std::mem::take(&mut writing.handed)..].trim_end()
        );
        self.last = Some(text.trim().to_owned());
        self.writing.whole.push_back(text);
        self.hand_over(rest);
    }

    /// The stream ended: what was being written broke off, and goes as it
    /// is, for whoever reads it to count what it can't read.
    fn broke_off(&mut self) {
        let writing = std::mem::take(&mut self.writing);
        let rest = writing.text[writing.handed..].trim_end();
        if !rest.trim().is_empty() {
            self.hand_over(format!("{rest}\n\n"));
        }
    }

    fn hand_over(&mut self, words: String) {
        self.first.get_or_insert_with(Instant::now);
        self.words.push(words);
    }

    fn say(&mut self, progress: &'static str, out: &Out) {
        if progress != self.said {
            out.progress(progress);
            self.said = progress;
        }
    }

    /// Takes one line: an event of the recipe's JSON lines, or a line of a
    /// custom command's reply.
    fn line(&mut self, line: &[u8], out: &Out) {
        let Some(recipe) = self.recipe else {
            let line = format!("{}\n", String::from_utf8_lossy(line));
            self.text.push_str(&line);
            self.hand_over(line);
            self.say("writing…", out);
            return;
        };
        // Not an event: a warning printed to stdout.
        let Ok(event) = serde_json::from_slice::<Value>(line) else {
            return;
        };
        if let Some(progress) = (recipe.event)(self, &event) {
            self.say(progress, out);
        }
    }
}

fn text(v: &Value) -> Option<String> {
    v.as_str().map(str::to_owned)
}

/// How many tokens `usage` says under these `keys`; `None` when it has not
/// the first.
fn tokens(usage: &Value, keys: &[&str]) -> Option<u64> {
    let (first, more) = keys.split_first()?;
    let more = more.iter().filter_map(|key| usage[*key].as_u64());
    Some(usage[*first].as_u64()? + more.sum::<u64>())
}

/// Claude's stream-json: the answer is the final `result` event, a failure
/// when it's marked an error, which says what all of the run used, but for
/// one that ran out of the ask's turns, which keeps what it said. Its words
/// come as they're written, and each message again whole. It read the files
/// its Read tool gave.
fn claude_event(stream: &mut Stream, event: &Value) -> Option<&'static str> {
    let content = event["message"]["content"].as_array();
    let blocks = |kind: &'static str| {
        let content = content.into_iter().flatten();
        content.filter(move |c| c["type"] == kind)
    };
    match event["type"].as_str().unwrap_or_default() {
        "system" => {
            // An API key, not a login: `oauth` is a subscription's.
            if event["subtype"] == "init" {
                let source = event["apiKeySource"].as_str();
                let keys = ["user", "project", "org", "temporary"];
                stream.used.api_key = source.map(|of| keys.contains(&of));
            }
            Some("starting…")
        }
        "stream_event" => {
            let event = &event["event"];
            match event["type"].as_str().unwrap_or_default() {
                "content_block_delta" => match event["delta"]["type"].as_str() {
                    Some("text_delta") => {
                        stream.wrote(event["delta"]["text"].as_str().unwrap_or_default());
                        Some("writing…")
                    }
                    Some("thinking_delta") => Some("thinking…"),
                    _ => None,
                },
                "content_block_stop" => {
                    stream.wrote_all();
                    None
                }
                _ => None,
            }
        }
        "user" => {
            for result in blocks("tool_result") {
                let id = result["tool_use_id"].as_str().unwrap_or_default();
                stream.reads.answered(id, result["is_error"] == true);
            }
            None
        }
        "assistant" => {
            for call in blocks("tool_use").filter(|call| call["name"] == "Read") {
                if let (Some(id), Some(path)) =
                    (call["id"].as_str(), call["input"]["file_path"].as_str())
                {
                    stream.reads.called(id, path);
                }
            }
            for said in blocks("text") {
                stream.spoke(said["text"].as_str().unwrap_or_default());
            }
            let has = |kind| blocks(kind).next().is_some();
            if has("text") {
                Some("writing…")
            } else if has("thinking") {
                Some("thinking…")
            } else {
                None
            }
        }
        "result" => {
            let sent = [
                "input_tokens",
                "cache_creation_input_tokens",
                "cache_read_input_tokens",
            ];
            stream.used = Used {
                turns: event["num_turns"].as_u64(),
                sent: tokens(&event["usage"], &sent),
                wrote: tokens(&event["usage"], &["output_tokens"]),
                usd: event["total_cost_usd"].as_f64(),
                api_key: stream.used.api_key,
            };
            let result = text(&event["result"]);
            if event["subtype"] == "error_max_turns" {
                stream.out_of_turns = true;
            } else if event["is_error"] == true {
                stream.failure =
                    Some(result.unwrap_or_else(|| {
                        event["subtype"].as_str().unwrap_or("an error").to_owned()
                    }));
            } else {
                stream.answer = result;
            }
            None
        }
        _ => None,
    }
}

/// Codex's JSONL: the answer is the last completed agent message; a failed
/// turn fails the run whatever came before, and an error event does when
/// no answer came. It read the files that its commands printed. Its one turn
/// is all of the run, so how often its model answered isn't known, nor is
/// the cost.
fn codex_event(stream: &mut Stream, event: &Value) -> Option<&'static str> {
    match event["type"].as_str().unwrap_or_default() {
        "thread.started" => Some("starting…"),
        "turn.started" => Some("thinking…"),
        kind @ ("item.started" | "item.updated" | "item.completed") => {
            let item = &event["item"];
            match item["type"].as_str().unwrap_or_default() {
                "reasoning" => Some("thinking…"),
                "command_execution" => {
                    if kind == "item.completed"
                        && item["exit_code"] == 0
                        && let Some(command) = item["command"].as_str()
                    {
                        stream.reads.ran(command);
                    }
                    Some("running a command…")
                }
                "agent_message" => {
                    if kind == "item.completed" {
                        stream.answer = text(&item["text"]);
                        stream.spoke(item["text"].as_str().unwrap_or_default());
                    }
                    Some("writing…")
                }
                _ => None,
            }
        }
        "turn.completed" => {
            stream.used.sent = tokens(&event["usage"], &["input_tokens"]);
            stream.used.wrote = tokens(&event["usage"], &["output_tokens"]);
            None
        }
        "turn.failed" => {
            stream.failure = Some(
                text(&event["error"]["message"]).unwrap_or_else(|| "its turn failed".to_owned()),
            );
            None
        }
        "error" => {
            stream.error = text(&event["message"]);
            None
        }
        _ => None,
    }
}

/// Pi's JSON mode, which exits 0 whatever happened: the last assistant
/// message decides, as Pi retries a failed one itself. One that stopped on
/// an error, an abort or the length limit is a failure; any other is the
/// answer, its text blocks joined. Its words come as they're written, and
/// each message again whole. It read the files its `read` tool gave. Each
/// says what it used; one without a price costs nothing by that, which
/// isn't known then.
fn pi_event(stream: &mut Stream, event: &Value) -> Option<&'static str> {
    match event["type"].as_str().unwrap_or_default() {
        "session" => Some("starting…"),
        "message_update" => {
            let update = &event["assistantMessageEvent"];
            match update["type"].as_str().unwrap_or_default() {
                "thinking_start" | "thinking_delta" => Some("thinking…"),
                "text_start" => Some("writing…"),
                "text_delta" => {
                    stream.wrote(update["delta"].as_str().unwrap_or_default());
                    Some("writing…")
                }
                "text_end" => {
                    stream.wrote_all();
                    None
                }
                _ => None,
            }
        }
        "tool_execution_start" => Some(match event["toolName"].as_str() {
            Some("read") => {
                if let (Some(id), Some(path)) =
                    (event["toolCallId"].as_str(), event["args"]["path"].as_str())
                {
                    stream.reads.called(id, without_at(path));
                }
                "reading…"
            }
            _ => "searching…",
        }),
        "tool_execution_end" => {
            let id = event["toolCallId"].as_str().unwrap_or_default();
            stream.reads.answered(id, event["isError"] == true);
            None
        }
        "message_end" if event["message"]["role"] == "assistant" => {
            let message = &event["message"];
            let usage = &message["usage"];
            let add = |to: &mut Option<u64>, keys: &[&str]| {
                if let Some(more) = tokens(usage, keys) {
                    *to = Some(to.unwrap_or(0) + more);
                }
            };
            add(&mut stream.used.sent, &["input", "cacheRead", "cacheWrite"]);
            add(&mut stream.used.wrote, &["output"]);
            stream.used.turns = Some(stream.used.turns.unwrap_or(0) + 1);
            if let Some(usd) = usage["cost"]["total"].as_f64().filter(|usd| *usd > 0.0) {
                stream.used.usd = Some(stream.used.usd.unwrap_or(0.0) + usd);
            }
            let stop = message["stopReason"].as_str().unwrap_or_default();
            if let "error" | "aborted" | "length" = stop {
                stream.answer = None;
                stream.failure = Some(
                    text(&message["errorMessage"]).unwrap_or_else(|| format!("it stopped: {stop}")),
                );
            } else {
                let blocks: Vec<&str> = (message["content"].as_array().into_iter().flatten())
                    .filter(|c| c["type"] == "text")
                    .filter_map(|c| c["text"].as_str())
                    .collect();
                for block in &blocks {
                    stream.spoke(block);
                }
                let answer = blocks.join("\n");
                stream.failure = None;
                stream.answer = (!answer.trim().is_empty()).then_some(answer);
            }
            // What was written of one that failed isn't part of the next,
            // which Pi writes again if it tries again.
            stream.writing = Writing::default();
            None
        }
        _ => None,
    }
}

/// A fence's backticks, at most three spaces in, and what follows them.
fn fence(line: &str) -> Option<(usize, &str)> {
    let rest = line.trim_start_matches(' ');
    if line.len() - rest.len() > 3 {
        return None;
    }
    let ticks = rest.len() - rest.trim_start_matches('`').len();
    (ticks >= 3).then(|| (ticks, &rest[ticks..]))
}

/// The answer's last ```` ```suggestion ```` block taken out of its text:
/// the text without it, trimmed, and the block's lines without a final
/// line break. The block is closed by a fence at least as long as the one
/// that opened it, and a fence inside another block opens nothing.
fn split_suggestion(answer: &str) -> (String, Option<String>) {
    let lines: Vec<&str> = answer.lines().collect();
    let mut block = None;
    let mut i = 0;
    while i < lines.len() {
        let Some((ticks, info)) = fence(lines[i]).filter(|(_, info)| !info.contains('`')) else {
            i += 1;
            continue;
        };
        let close = (i + 1..lines.len()).find(|&j| {
            fence(lines[j]).is_some_and(|(n, rest)| n >= ticks && rest.trim().is_empty())
        });
        let Some(close) = close else { break };
        if info.trim() == "suggestion" {
            block = Some((i, close));
        }
        i = close + 1;
    }
    let Some((open, close)) = block else {
        return (answer.trim().to_owned(), None);
    };
    let text = lines[..open]
        .iter()
        .chain(&lines[close + 1..])
        .copied()
        .collect::<Vec<_>>()
        .join("\n");
    (
        text.trim().to_owned(),
        Some(lines[open + 1..close].join("\n")),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fence_in_another_block_opens_no_suggestion() {
        let answer = "Like this:\n\n````md\n```suggestion\nnot this\n```\n````\n\nDone.";
        assert_eq!(split_suggestion(answer), (answer.to_owned(), None));
    }

    #[test]
    fn the_last_suggestion_is_the_one_taken() {
        let answer = "First:\n```suggestion\na\n```\nBetter:\n```suggestion\nb\n```";
        assert_eq!(
            split_suggestion(answer),
            (
                "First:\n```suggestion\na\n```\nBetter:".to_owned(),
                Some("b".to_owned())
            )
        );
    }

    #[test]
    fn an_empty_suggestion_removes_the_lines() {
        assert_eq!(
            split_suggestion("Drop it.\n```suggestion\n```"),
            ("Drop it.".to_owned(), Some(String::new()))
        );
    }
}
