//! The built binary end to end, as dffy runs it: a session over stdin and
//! stdout, JSON-RPC a line, with stub `claude`, `codex`, `pi` and custom agent
//! programs on a PATH of their own that log their arguments, directory and
//! stdin, and print canned answers. The environment is emptied but for
//! PATH, HOME and the stubs' directory, so the user's agents never run.
#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "fixture helpers fail the test at the step that broke"
)]

use std::fs;
use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

const WAIT: Duration = Duration::from_secs(30);

const CLAUDE_ARGS: [&str; 15] = [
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
];

/// The agent protocol's messages, shared with dffy's own tests. The
/// programs in them are under `@BIN@`, the PATH directory they're found
/// in, which is `bin` here.
fn messages(bin: &Path) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/dffy/tests/fixtures/agent-protocol/messages.json");
    let text = fs::read_to_string(path).expect("the protocol's messages");
    let text = text
        .replace("@BIN@", bin.to_str().expect("utf-8"))
        .replace("@VERSION@", env!("CARGO_PKG_VERSION"));
    serde_json::from_str(&text).expect("JSON")
}

struct Fixture {
    dir: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("temp dir");
        for sub in [
            "bin",
            "stub/claude",
            "stub/codex",
            "stub/pi",
            "stub/my-agent",
            "work",
        ] {
            fs::create_dir_all(dir.path().join(sub)).expect("dir");
        }
        Self { dir }
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.dir.path().join(rel)
    }

    /// The worktree an ask runs in, as the plugin sees it.
    fn work(&self) -> PathBuf {
        self.path("work").canonicalize().expect("canonical")
    }

    fn put(&self, rel: &str, contents: &str) {
        fs::write(self.path(rel), contents).expect("written");
    }

    fn read(&self, rel: &str) -> String {
        fs::read_to_string(self.path(rel)).unwrap_or_else(|_| panic!("{rel} wasn't written"))
    }

    /// Puts `script` on PATH as `name`.
    fn install(&self, name: &str, script: &str) -> &Self {
        let path = self.path(&format!("bin/{name}"));
        fs::write(&path, script).expect("stub");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod");
        self
    }

    fn claude(&self) -> &Self {
        self.install("claude", include_str!("fixtures/stubs/claude.sh"))
    }

    fn codex(&self) -> &Self {
        self.install("codex", include_str!("fixtures/stubs/codex.sh"))
    }

    fn pi(&self) -> &Self {
        self.install("pi", include_str!("fixtures/stubs/pi.sh"))
    }

    fn amp(&self) -> &Self {
        self.install("amp", include_str!("fixtures/stubs/amp.sh"))
    }

    /// `name`'s stub by its absolute path, as `initialize` names it.
    fn bin(&self, name: &str) -> String {
        self.path(&format!("bin/{name}"))
            .to_str()
            .expect("utf-8")
            .to_owned()
    }

    fn start(&self) -> Session {
        self.start_waiting("0")
    }

    /// A session that waits this many seconds to ask a busy agent again.
    fn start_waiting(&self, secs: &str) -> Session {
        let mut child = Command::new(env!("CARGO_BIN_EXE_dffy-agent"))
            .env_clear()
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", self.path("bin").display()),
            )
            .env("HOME", self.dir.path())
            .env("STUB", self.path("stub"))
            .env("DFFY_AGENT_BUSY_SECS", secs)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("runs");
        let stdin = child.stdin.take().expect("stdin");
        let stdout = child.stdout.take().expect("stdout");
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                let message = serde_json::from_str(&line)
                    .unwrap_or_else(|_| panic!("a message isn't JSON: {line}"));
                if tx.send(message).is_err() {
                    break;
                }
            }
        });
        Session {
            child,
            stdin,
            said: rx,
            next_id: 0,
        }
    }

    /// A session, initialized with `agent` as dffy's config has it.
    fn session(&self, agent: Option<&str>) -> (Session, Value) {
        let mut session = self.start();
        let mut params = json!({"protocol": 1, "client": {"name": "dffy", "version": "0.3.0"}});
        if let Some(agent) = agent {
            params["agent"] = json!(agent);
        }
        let (_, init) = session.call("initialize", &params);
        (session, init.expect("initialized"))
    }

    fn ask(&self, agent: &str, prompt: &str) -> (Vec<Value>, Result<Value, Value>) {
        let (mut session, _) = self.session(None);
        let answer = session.call(
            "ask",
            &json!({"agent": agent, "prompt": prompt, "cwd": self.work()}),
        );
        session.close();
        answer
    }
}

struct Session {
    child: Child,
    stdin: ChildStdin,
    said: mpsc::Receiver<Value>,
    next_id: u64,
}

impl Session {
    fn send(&mut self, message: &Value) {
        writeln!(self.stdin, "{message}").expect("sent");
    }

    fn next(&self) -> Value {
        self.said.recv_timeout(WAIT).expect("an answer in time")
    }

    /// Sends `method`, returning its id.
    fn request(&mut self, method: &str, params: &Value) -> u64 {
        self.next_id += 1;
        let id = self.next_id;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        id
    }

    /// [`Session::whole`] without what it took, which is another each time.
    fn answer(&self, id: u64) -> (Vec<Value>, Result<Value, Value>) {
        let (notes, mut answer) = self.whole(id);
        let (Ok(of) | Err(of)) = &mut answer;
        if let Value::Object(of) = of {
            of.remove("took");
            of.remove("data");
        }
        (notes, answer)
    }

    /// The notifications before request `id`'s answer, then the answer: its
    /// result, or its error.
    fn whole(&self, id: u64) -> (Vec<Value>, Result<Value, Value>) {
        let mut notes = Vec::new();
        loop {
            let message = self.next();
            if message["id"] == id {
                return (
                    notes,
                    match message.get("error") {
                        Some(error) => Err(error.clone()),
                        None => Ok(message["result"].clone()),
                    },
                );
            }
            notes.push(message);
        }
    }

    fn call(&mut self, method: &str, params: &Value) -> (Vec<Value>, Result<Value, Value>) {
        let id = self.request(method, params);
        self.answer(id)
    }

    fn notify(&mut self, method: &str, params: &Value) {
        self.send(&json!({"jsonrpc": "2.0", "method": method, "params": params}));
    }

    fn close(mut self) {
        let (_, done) = self.call("shutdown", &Value::Null);
        assert_eq!(done, Ok(Value::Null));
        self.notify("exit", &Value::Null);
        assert!(self.child.wait().expect("exits").success());
    }
}

/// The progress texts among `notes`, each for request `id`.
fn progress(notes: &[Value], id: u64) -> Vec<String> {
    notes
        .iter()
        .filter(|n| n["method"] == "progress")
        .map(|n| {
            assert_eq!(n["params"]["request"], id, "{n}");
            n["params"]["progress"]
                .as_str()
                .expect("progress text")
                .to_owned()
        })
        .collect()
}

/// The agent's words among `notes`, each for request `id`.
fn said(notes: &[Value], id: u64) -> String {
    let said = notes.iter().filter(|n| n["method"] == "said").map(|n| {
        assert_eq!(n["params"]["request"], id, "{n}");
        n["params"]["text"].as_str().expect("text")
    });
    said.collect()
}

fn lines(text: &str) -> Vec<&str> {
    text.lines().collect()
}

fn alive(pid: &str) -> bool {
    Command::new("kill")
        .args(["-0", pid])
        .stderr(Stdio::null())
        .status()
        .expect("kill runs")
        .success()
}

/// `initialize` lists the agents found that an ask can go to, and apart
/// from them how a thread is handed to each agent found that runs
/// interactively: Claude Code on its prompt as an argument, Amp, which no
/// ask goes to, with its first message on the clipboard.
#[test]
fn initialize_lists_the_agents_and_the_handoffs_found() {
    let f = Fixture::new();
    f.claude().amp();
    let (session, init) = f.session(None);
    session.close();
    assert_eq!(
        init,
        json!({"protocol": 1, "version": env!("CARGO_PKG_VERSION"),
        "capabilities": {"beside": true, "untrusted": true, "said": true},
        "agents": [{"name": "claude", "default": true, "mark": null,
            "still": "runs your own hooks", "turns": true}],
        "handoffs": [
            {"name": "claude", "program": f.bin("claude"), "args": ["{prompt}"]},
            {"name": "amp", "program": f.bin("amp"), "args": [], "prompt": "clipboard"},
        ]})
    );
}

#[test]
fn initialize_refuses_another_protocol() {
    let f = Fixture::new();
    let mut session = f.start();
    let (_, init) = session.call("initialize", &json!({"protocol": 2}));
    session.close();
    let error = init.expect_err("refused");
    assert_eq!(error["code"], -32602);
    assert_eq!(
        error["message"],
        "dffy-agent speaks agent protocol 1, and dffy asked for 2; \
         install the dffy-agent that matches your dffy"
    );
}

/// The protocol's messages, as dffy's tests hold dffy to them.
#[test]
fn the_plugin_says_what_the_protocol_fixtures_say() {
    let f = Fixture::new();
    let m = messages(&f.path("bin"));
    f.claude().codex().amp();
    f.put(
        "stub/claude/answer.jsonl",
        include_str!("fixtures/claude-suggestion.jsonl"),
    );
    let mut session = f.start();
    let (_, init) = session.call("initialize", &m["initialize"]["params"]);
    assert_eq!(init, Ok(m["initialize"]["result"].clone()));

    let id = session.request("ask", &m["ask"]["params"]);
    let (notes, answer) = session.answer(id);
    assert_eq!(answer, Ok(m["ask"]["result"].clone()));
    assert_eq!(json!(progress(&notes, id)), m["ask"]["progress"]);
    assert_eq!(json!(said(&notes, id)), m["ask"]["said"]);

    let (_, doctor) = session.call("doctor", &m["doctor"]["params"]);
    assert_eq!(doctor, Ok(m["doctor"]["result"].clone()));

    let (_, unknown) = session.call("ask", &m["unknownAgent"]["params"]);
    assert_eq!(unknown, Err(m["unknownAgent"]["error"].clone()));

    f.put(
        "stub/claude/answer.jsonl",
        include_str!("fixtures/claude-error.jsonl"),
    );
    f.put("stub/claude/logged-out", "");
    let (_, logged_out) = session.call("ask", &m["notLoggedIn"]["params"]);
    assert_eq!(logged_out, Err(m["notLoggedIn"]["error"].clone()));

    fs::remove_file(f.path("stub/claude/logged-out")).expect("logged in");
    f.put("stub/claude/sleep", "");
    let id = session.request("ask", &m["cancelled"]["params"]);
    let start = Instant::now();
    while !f.path("stub/claude/pids").exists() {
        assert!(start.elapsed() < WAIT, "claude didn't start");
        std::thread::sleep(Duration::from_millis(5));
    }
    session.notify("$/cancelRequest", &json!({"id": id}));
    let (_, cancelled) = session.answer(id);
    assert_eq!(cancelled, Err(m["cancelled"]["error"].clone()));
    session.close();
}

#[test]
fn claude_answers_through_its_read_only_recipe_with_the_prompt_on_stdin() {
    let f = Fixture::new();
    f.claude();
    f.put(
        "stub/claude/answer.jsonl",
        include_str!("fixtures/claude-answer.jsonl"),
    );
    let (notes, answer) = f.ask("claude", "Can this overflow?\n");
    assert_eq!(
        answer,
        Ok(json!({"text": "It can overflow when both are near `u32::MAX`.", "read": []}))
    );
    assert_eq!(progress(&notes, 2), ["starting…", "thinking…", "writing…"]);
    assert_eq!(lines(&f.read("stub/claude/args")), CLAUDE_ARGS);
    assert_eq!(f.read("stub/claude/stdin"), "Can this overflow?\n");
    assert_eq!(
        f.read("stub/claude/cwd").trim_end(),
        f.work().to_str().expect("utf-8")
    );
}

/// An ask's `turns` holds Claude to that many with a flag its help doesn't
/// list, so `doctor` doesn't ask for it. Codex and Pi have no such cap, and
/// say so in `initialize`. One stopped at the cap answers what it read, its
/// last words, and that it was stopped: no failure.
#[test]
fn an_ask_holds_claude_to_its_turns() {
    let f = reading("claude", include_str!("fixtures/claude-capped.jsonl"));
    f.claude().codex();
    f.put(
        "stub/codex/answer.jsonl",
        include_str!("fixtures/codex-answer.jsonl"),
    );
    let (mut session, init) = f.session(None);
    let turns: Vec<(&str, &Value)> = (init["agents"].as_array().expect("agents").iter())
        .map(|agent| (agent["name"].as_str().expect("named"), &agent["turns"]))
        .collect();
    assert_eq!(turns, [("claude", &json!(true)), ("codex", &Value::Null)]);
    let ask = |agent: &str| json!({"agent": agent, "prompt": "Why?", "cwd": f.work(), "turns": 20});
    let (_, answer) = session.call("ask", &ask("claude"));
    let m = messages(&f.path("bin"));
    assert_eq!(answer, Ok(m["outOfTurns"]["result"].clone()));
    let args = f.read("stub/claude/args");
    assert_eq!(lines(&args)[CLAUDE_ARGS.len()..], ["--max-turns", "20"]);
    let (_, answer) = session.call("ask", &ask("codex"));
    assert!(answer.is_ok_and(|said| said.get("stopped").is_none()));
    assert!(!f.read("stub/codex/args").contains("turns"));
    let (_, doctor) = session.call("doctor", &json!({}));
    session.close();
    let checks = doctor.expect("checks")["checks"].clone();
    let mut rows = checks.as_array().expect("a list").iter();
    let recipe = rows.find(|check| check["name"] == "claude recipe");
    assert_eq!(recipe.expect("a row")["ok"], true, "{checks}");
}

/// The user's hooks run in an ask too, and dffy's must tell its prompt from
/// one the user typed.
#[test]
fn an_ask_is_marked_as_dffys_own() {
    let f = Fixture::new();
    f.claude();
    f.put(
        "stub/claude/answer.jsonl",
        include_str!("fixtures/claude-answer.jsonl"),
    );
    f.ask("claude", "Can this overflow?").1.expect("answered");
    assert_eq!(f.read("stub/claude/ask"), "1\n");
}

#[test]
fn a_suggestion_block_becomes_the_suggestion_and_leaves_the_text() {
    let f = Fixture::new();
    f.claude();
    f.put(
        "stub/claude/answer.jsonl",
        include_str!("fixtures/claude-suggestion.jsonl"),
    );
    let (_, answer) = f.ask("claude", "Can this overflow?");
    assert_eq!(
        answer,
        Ok(json!({"text": "Yes: `x + y` overflows past `u32::MAX`.",
            "suggestion": "let total = x\n    .checked_add(y)?;", "read": []}))
    );
}

#[test]
fn codex_answers_with_its_last_message_through_its_read_only_recipe() {
    let f = Fixture::new();
    f.codex();
    f.put(
        "stub/codex/answer.jsonl",
        include_str!("fixtures/codex-answer.jsonl"),
    );
    let (notes, answer) = f.ask("codex", "Can this overflow?\n");
    assert_eq!(
        answer,
        Ok(json!({"text": "It can overflow; `checked_add` says so.", "read": []}))
    );
    assert_eq!(progress(&notes, 2), ["starting…", "thinking…", "writing…"]);
    let work = f.work();
    let work = work.to_str().expect("utf-8");
    assert_eq!(
        lines(&f.read("stub/codex/args")),
        [
            "exec",
            "--json",
            "--sandbox",
            "read-only",
            "--ephemeral",
            "-c",
            "web_search=\"disabled\"",
            "--skip-git-repo-check",
            "-C",
            work,
        ]
    );
    assert_eq!(f.read("stub/codex/stdin"), "Can this overflow?\n");
    assert_eq!(f.read("stub/codex/cwd").trim_end(), work);
}

#[test]
fn pi_answers_with_its_last_message_through_its_read_only_recipe() {
    let f = Fixture::new();
    f.pi();
    f.put(
        "stub/pi/answer.jsonl",
        include_str!("fixtures/pi-answer.jsonl"),
    );
    let (notes, answer) = f.ask("pi", "Can this overflow?\n");
    assert_eq!(
        answer,
        Ok(json!({"text": "It can overflow when both are near `u32::MAX`.", "read": []}))
    );
    assert_eq!(
        progress(&notes, 2),
        [
            "starting…",
            "thinking…",
            "reading…",
            "searching…",
            "writing…"
        ]
    );
    assert_eq!(
        lines(&f.read("stub/pi/args")),
        [
            "--mode",
            "json",
            "--no-session",
            "--tools",
            "read,grep,find,ls",
            "--no-mcp",
            "--no-approve",
            "--offline",
        ]
    );
    assert_eq!(f.read("stub/pi/stdin"), "Can this overflow?\n");
    assert_eq!(
        f.read("stub/pi/cwd").trim_end(),
        f.work().to_str().expect("utf-8")
    );
}

/// What dffy asks of what it has to say itself: a prompt of hundreds of
/// kilobytes, in an empty directory outside any repository. The JSON it's
/// answered with comes back as it is, fence and words around it included,
/// with nothing in it taken for a suggestion.
#[test]
fn a_long_ask_outside_a_repository_gives_back_fenced_json_whole() {
    let f = Fixture::new();
    f.codex();
    f.put(
        "stub/codex/answer.jsonl",
        include_str!("fixtures/codex-fenced.jsonl"),
    );
    let prompt = "x".repeat((256 << 10) - 1) + "\n";
    let (_, answer) = f.ask("codex", &prompt);
    let m = messages(&f.path("bin"));
    assert_eq!(answer, Ok(m["fenced"]["result"].clone()));
    assert_eq!(f.read("stub/codex/stdin"), prompt);
    let left = fs::read_dir(f.work()).expect("the directory");
    assert_eq!(left.count(), 0, "nothing is written there");
}

/// What an agent says is handed over while it goes on, what it says at once
/// together, and the last of it before the answer, however soon that is: a
/// message of its own each, or for a command of the user's each line.
#[test]
fn an_agents_words_come_while_it_goes_on() {
    for (agent, events, first, words) in [
        (
            "claude",
            include_str!("fixtures/claude-reads.jsonl"),
            6,
            ["Let me look.\n\n", "It's fine.\n\n"],
        ),
        (
            "codex",
            include_str!("fixtures/codex-answer.jsonl"),
            4,
            [
                "Looking at it.\n\n",
                "It can overflow; `checked_add` says so.\n\n",
            ],
        ),
        (
            "pi",
            include_str!("fixtures/pi-answer.jsonl"),
            20,
            [
                "Let me read it.\n\n",
                "It can overflow when both are near `u32::MAX`.\n\n",
            ],
        ),
        (
            "custom",
            "Looking.\n\n- at it\nIt's fine.",
            3,
            ["Looking.\n\n- at it\n", "It's fine.\n"],
        ),
    ] {
        let f = Fixture::new();
        f.claude()
            .codex()
            .pi()
            .install("my-agent", include_str!("fixtures/stubs/my-agent.sh"));
        let (stub, ending) = match agent {
            "custom" => ("my-agent", "txt"),
            agent => (agent, "jsonl"),
        };
        let lines: Vec<&str> = events.split_inclusive('\n').collect();
        let (now, later) = lines.split_at(first);
        f.put(&format!("stub/{stub}/answer.{ending}"), &now.concat());
        f.put(&format!("stub/{stub}/rest.{ending}"), &later.concat());
        let gate = format!("stub/{stub}/gate");
        f.put(&gate, "");
        let (mut session, _) = f.session(Some("my-agent --fast"));
        let id = session.request(
            "ask",
            &json!({"agent": agent, "prompt": "Why?", "cwd": f.work()}),
        );
        let mut notes = Vec::new();
        while said(&notes, id).is_empty() {
            notes.push(session.next());
        }
        assert_eq!(said(&notes, id), words[0], "{agent}");
        fs::remove_file(f.path(&gate)).expect("open the gate");
        let (notes, answer) = session.answer(id);
        session.close();
        assert_eq!(said(&notes, id), words[1], "{agent}");
        // It ran in the directory it was given, which is in no repository.
        assert_eq!(
            f.read(&format!("stub/{stub}/cwd")).trim_end(),
            f.work().to_str().expect("utf-8")
        );
        let read = answer.expect("answered")["read"].clone();
        let unknown = if agent == "custom" {
            Value::Null
        } else {
            json!([])
        };
        assert_eq!(read, unknown, "{agent}");
    }
}

/// Of an agent whose stream has the words as they're written, each line is
/// handed over once it's whole, before its message ends, and the rest at
/// its end: all of it once, as when it comes whole.
#[test]
fn a_line_comes_once_its_written() {
    let text = "{\"summary\":\"Sums no longer wrap.\"}\n{\"decision\":{\"stake\":\"API\",\"says\":\"Sums that don't fit fail now.\",\"proof\":[{\"path\":\"src/sum.rs\",\"lines\":\"2\"}]}}\n{\"done\":true}";
    let (first, _) = text.split_at(text.rfind('\n').expect("lines") + 1);
    for (agent, events, before) in [
        ("claude", include_str!("fixtures/claude-streamed.jsonl"), 9),
        ("pi", include_str!("fixtures/pi-streamed.jsonl"), 8),
    ] {
        let f = Fixture::new();
        f.claude().pi();
        let lines: Vec<&str> = events.split_inclusive('\n').collect();
        let (now, later) = lines.split_at(before);
        f.put(&format!("stub/{agent}/answer.jsonl"), &now.concat());
        f.put(&format!("stub/{agent}/rest.jsonl"), &later.concat());
        let gate = format!("stub/{agent}/gate");
        f.put(&gate, "");
        let (mut session, _) = f.session(None);
        let id = session.request(
            "ask",
            &json!({"agent": agent, "prompt": "Why?", "cwd": f.work()}),
        );
        let mut notes = Vec::new();
        while said(&notes, id).len() < first.len() {
            notes.push(session.next());
        }
        assert_eq!(said(&notes, id), first, "{agent}: mid-message");
        fs::remove_file(f.path(&gate)).expect("open the gate");
        let (rest, answer) = session.answer(id);
        session.close();
        notes.extend(rest);
        assert_eq!(said(&notes, id), format!("{text}\n\n"), "{agent}");
        assert_eq!(answer.expect("answered")["text"], text, "{agent}");
    }
    let f = Fixture::new();
    f.claude();
    f.put(
        "stub/claude/answer.jsonl",
        include_str!("fixtures/claude-streamed.jsonl"),
    );
    f.ask("claude", "Why?").1.expect("answered");
    let args = f.read("stub/claude/args");
    assert!(
        lines(&args).contains(&"--include-partial-messages"),
        "{args}"
    );
}

/// A line that breaks off as the agent's stream ends is handed over as it
/// is, for dffy to count what it can't read rather than miss it.
#[test]
fn a_line_that_breaks_off_is_handed_over() {
    let f = Fixture::new();
    f.claude();
    let events = include_str!("fixtures/claude-streamed.jsonl");
    let cut: Vec<&str> = events.split_inclusive('\n').take(8).collect();
    f.put("stub/claude/answer.jsonl", &cut.concat());
    let (notes, answer) = f.ask("claude", "Why?");
    let said = said(&notes, 2);
    assert!(
        said.ends_with("{\"decision\":{\"stake\":\"API\",\n\n"),
        "{said:?}"
    );
    assert!(answer.is_err(), "no answer came");
}

/// Words past the first MiB aren't handed over. The answer is whole.
#[test]
fn an_agents_words_end_after_a_while() {
    let f = Fixture::new();
    f.codex();
    let long = "é".repeat(1 << 20);
    let item = json!({"id": "item_0", "type": "agent_message", "text": long});
    let event = json!({"type": "item.completed", "item": item}).to_string();
    f.put("stub/codex/answer.jsonl", &format!("{event}\n{event}\n"));
    let (notes, answer) = f.ask("codex", "Why?");
    assert_eq!(said(&notes, 2).len(), 1 << 20);
    assert_eq!(answer, Ok(json!({"text": long, "read": []})));
}

/// `agent` printing `events`, of a run in a directory laid out as dffy's
/// copy of a change, with a link that leads out of it.
fn reading(agent: &str, events: &str) -> Fixture {
    let f = Fixture::new();
    for dir in ["work/src", "work/dffy/diff/src"] {
        fs::create_dir_all(f.path(dir)).expect("dir");
    }
    for file in ["lib", "sum", "searched", "refused", "unanswered"] {
        f.put(&format!("work/src/{file}.rs"), "fn sum() {}\n");
    }
    f.put("work/dffy/diff/src/sum.rs.diff", "+fn sum() {}\n");
    std::os::unix::fs::symlink("/bin/sh", f.path("work/link.rs")).expect("link");
    let work = f.work();
    let events = events.replace("@WORK@", work.to_str().expect("utf-8"));
    f.put(&format!("stub/{agent}/answer.jsonl"), &events);
    f
}

/// The files an agent opened come with its answer, each once, as paths in
/// the directory it ran in: those its reading tool gave it, or for Codex a
/// command that printed them. What it searched, what it couldn't read and
/// what's elsewhere isn't among them.
#[test]
fn an_answer_says_which_files_the_agent_read() {
    for (agent, events) in [
        ("claude", include_str!("fixtures/claude-reads.jsonl")),
        ("codex", include_str!("fixtures/codex-reads.jsonl")),
        ("pi", include_str!("fixtures/pi-reads.jsonl")),
    ] {
        let f = reading(agent, events);
        f.claude().codex().pi();
        let (_, answer) = f.ask(agent, "Is it fine?");
        let m = messages(&f.path("bin"));
        assert_eq!(answer, Ok(m["reads"]["result"].clone()), "{agent}");
    }
}

/// Asks `agent` in the worktree with the directory `beside` to read too,
/// about what may be a stranger's.
fn ask_beside(f: &Fixture, agent: &str, beside: &Path) -> Result<Value, Value> {
    let (mut session, _) = f.session(None);
    let params = json!({"agent": agent, "prompt": "Why?", "cwd": f.work(),
        "beside": beside, "untrusted": true});
    let (_, answer) = session.call("ask", &params);
    session.close();
    answer
}

/// A directory beside the one an agent runs in is one it may read, by its
/// CLI's flag where it takes one, and what it read there is said by its
/// whole path.
#[test]
fn an_agent_reads_a_directory_beside_its_own() {
    let f = Fixture::new();
    f.claude();
    for dir in ["beside", "elsewhere"] {
        fs::create_dir(f.path(dir)).expect("dir");
        f.put(&format!("{dir}/1.diff"), "+fn sum() {}\n");
    }
    f.put("work/sum.rs", "fn sum() {}\n");
    let beside = f.path("beside").canonicalize().expect("canonical");
    let events = ["beside/1.diff", "elsewhere/1.diff", "work/sum.rs"].map(|file| {
        let file = f.path(file).canonicalize().expect("there");
        let call =
            json!({"type": "tool_use", "id": file, "name": "Read", "input": {"file_path": file}});
        let result = json!({"type": "tool_result", "tool_use_id": file});
        let call = json!({"type": "assistant", "message": {"content": [call]}});
        let result = json!({"type": "user", "message": {"content": [result]}});
        format!("{call}\n{result}\n")
    });
    let done = json!({"type": "result", "is_error": false, "result": "Fine."});
    f.put(
        "stub/claude/answer.jsonl",
        &format!("{}{done}\n", events.concat()),
    );
    let answer = ask_beside(&f, "claude", &beside);
    let diff = beside.join("1.diff");
    assert_eq!(
        answer,
        Ok(json!({"text": "Fine.", "read": [diff, "sum.rs"]}))
    );
    let args = f.read("stub/claude/args");
    let mut expected = CLAUDE_ARGS.to_vec();
    expected.extend(["--add-dir", beside.to_str().expect("utf-8")]);
    assert_eq!(lines(&args), expected);

    let gone = ask_beside(&f, "claude", &f.path("gone")).expect_err("refused");
    assert_eq!(gone["code"], -32602);
}

/// For an ask about what may be a stranger's, Codex loads none of the
/// user's MCP servers, hooks, connectors and rules, which would reach out of
/// its sandbox.
#[test]
fn codex_runs_alone_on_what_may_be_a_strangers() {
    let f = Fixture::new();
    f.codex();
    f.put(
        "stub/codex/answer.jsonl",
        include_str!("fixtures/codex-answer.jsonl"),
    );
    ask_beside(&f, "codex", &f.work()).expect("answered");
    let args = f.read("stub/codex/args");
    assert_eq!(
        lines(&args)[8..],
        [
            "--ignore-user-config",
            "--ignore-rules",
            "--disable",
            "hooks",
            "--disable",
            "apps",
            "-C",
            f.work().to_str().expect("utf-8"),
        ]
    );
}

/// What dffy asks to sum a diff up and judge it, a prompt as long as they
/// get, whose JSON comes back as it is.
#[test]
fn a_summary_comes_back_whole() {
    let f = Fixture::new();
    f.claude();
    f.put(
        "stub/claude/answer.jsonl",
        include_str!("fixtures/claude-summary.jsonl"),
    );
    let prompt = "x".repeat((256 << 10) - 1) + "\n";
    let (_, answer) = f.ask("claude", &prompt);
    let m = messages(&f.path("bin"));
    assert_eq!(answer, Ok(m["summary"]["result"].clone()));
    assert_eq!(f.read("stub/claude/stdin"), prompt);
}

/// An ask of `agent` as [`Fixture::ask`] makes it, answered whole.
fn ask_whole(f: &Fixture, agent: &str) -> (Vec<Value>, Result<Value, Value>) {
    let (mut session, _) = f.session(Some("my-agent --fast"));
    let params = json!({"agent": agent, "prompt": "Why?", "cwd": f.work()});
    let id = session.request("ask", &params);
    let answer = session.whole(id);
    session.close();
    answer
}

/// What an ask took comes with its answer: for how long and until its first
/// word by the plugin's clock, the rest as the agent's program says, and
/// nothing that it doesn't.
#[test]
fn an_answer_says_what_it_took() {
    let f = Fixture::new();
    f.claude()
        .codex()
        .pi()
        .install("my-agent", include_str!("fixtures/stubs/my-agent.sh"));
    f.put(
        "stub/claude/answer.jsonl",
        include_str!("fixtures/claude-took.jsonl"),
    );
    f.put(
        "stub/codex/answer.jsonl",
        include_str!("fixtures/codex-answer.jsonl"),
    );
    f.put(
        "stub/pi/answer.jsonl",
        include_str!("fixtures/pi-took.jsonl"),
    );
    f.put("stub/my-agent/answer.txt", "It's fine.\n");
    let claude = messages(&f.path("bin"))["took"]["result"]["took"].clone();
    for (agent, expected) in [
        ("claude", claude),
        ("codex", json!({"sent_tokens": 10, "wrote_tokens": 5})),
        (
            "pi",
            json!({"turns": 2, "sent_tokens": 24500, "wrote_tokens": 300, "usd": 0.75}),
        ),
        ("custom", json!({})),
    ] {
        let mut expected = expected;
        let mut took = ask_whole(&f, agent).1.expect("answered")["took"].clone();
        let mut clock = |key: &str| {
            let of = took.as_object_mut().expect("an object").remove(key);
            of.and_then(|ms| ms.as_u64())
        };
        let (ms, first) = (clock("ms").expect("known"), clock("first_ms").expect("so"));
        assert!(first <= ms && ms < 30_000, "{agent}: {first} {ms}");
        for key in ["ms", "first_ms"] {
            expected.as_object_mut().expect("an object").remove(key);
        }
        assert_eq!(took, expected, "{agent}");
    }
    // On an API key its cost is what the key is charged.
    f.put(
        "stub/claude/answer.jsonl",
        &include_str!("fixtures/claude-took.jsonl").replace("\"oauth\"", "\"user\""),
    );
    let took = ask_whole(&f, "claude").1.expect("answered")["took"].clone();
    assert_eq!(
        (&took["usd"], &took["api_key"]),
        (&json!(0.84), &json!(true))
    );
    // One that can't be run took nothing.
    fs::remove_file(f.path("bin/claude")).expect("gone");
    let error = ask_whole(&f, "claude").1.expect_err("not installed");
    assert_eq!(error["data"], Value::Null);
}

/// An agent whose service is busy is asked again, once, and what both took
/// is said, also of one that's busy still.
#[test]
fn a_busy_agent_is_asked_once_more() {
    let busy = include_str!("fixtures/claude-busy.jsonl");
    let fine = include_str!("fixtures/claude-took.jsonl");
    for (then, runs) in [(fine, 2), (busy, 2)] {
        let f = Fixture::new();
        f.claude();
        f.put("stub/claude/first.jsonl", busy);
        f.put("stub/claude/answer.jsonl", then);
        let (notes, answer) = ask_whole(&f, "claude");
        assert_eq!(lines(&f.read("stub/claude/runs")).len(), runs);
        let progress = progress(&notes, 2);
        assert!(progress.contains(&"waiting…".to_owned()), "{progress:?}");
        match answer {
            Ok(said) => {
                assert_eq!(said["text"], "It's fine.");
                let took = &said["took"];
                assert_eq!((&took["turns"], &took["usd"]), (&json!(21), &json!(0.84)));
            }
            Err(mut error) => {
                error["data"]["took"]["ms"] = json!(21000);
                assert_eq!(error, messages(&f.path("bin"))["took"]["error"]);
            }
        }
    }
    // What isn't about that isn't asked again, nor is a plan's limit.
    for why in ["it broke", "You've hit your limit · resets 3pm"] {
        let f = Fixture::new();
        f.claude();
        f.put(
            "stub/claude/answer.jsonl",
            &busy.replace("API Error: 529 Overloaded", why),
        );
        ask_whole(&f, "claude").1.expect_err("failed");
        assert_eq!(lines(&f.read("stub/claude/runs")).len(), 1, "{why}");
    }
}

/// One that's cancelled as it waits to ask again doesn't.
#[test]
fn an_ask_that_waits_is_cancelled() {
    let f = Fixture::new();
    f.claude();
    f.put(
        "stub/claude/answer.jsonl",
        include_str!("fixtures/claude-busy.jsonl"),
    );
    let mut session = f.start_waiting("30");
    session
        .call("initialize", &json!({"protocol": 1}))
        .1
        .expect("initialized");
    let params = json!({"agent": "claude", "prompt": "Why?", "cwd": f.work()});
    let id = session.request("ask", &params);
    while session.next()["params"]["progress"] != "waiting…" {}
    let start = Instant::now();
    session.notify("$/cancelRequest", &json!({"id": id}));
    let (_, answer) = session.answer(id);
    assert_eq!(answer, Err(json!({"code": -32800, "message": "cancelled"})));
    assert!(start.elapsed() < Duration::from_secs(10));
    assert_eq!(lines(&f.read("stub/claude/runs")).len(), 1);
    session.close();
}

/// The model and the effort that dffy's config names go to each agent by its
/// CLI's flags, and it's said to run with them, but for a command of the
/// user's.
#[test]
fn an_agent_runs_with_the_configs_model_and_effort() {
    let f = Fixture::new();
    f.claude()
        .codex()
        .pi()
        .install("my-agent", include_str!("fixtures/stubs/my-agent.sh"));
    for (agent, events) in [
        ("claude", include_str!("fixtures/claude-answer.jsonl")),
        ("codex", include_str!("fixtures/codex-answer.jsonl")),
        ("pi", include_str!("fixtures/pi-answer.jsonl")),
    ] {
        f.put(&format!("stub/{agent}/answer.jsonl"), events);
    }
    f.put("stub/my-agent/answer.txt", "It's fine.\n");
    let both = json!({"agent": "my-agent --fast", "model": "sonnet", "effort": " low "});
    let one = json!({"agent": "my-agent --fast", "effort": "low"});
    for (config, with, args) in [
        (
            both,
            "sonnet · low",
            [
                "--model sonnet --effort low",
                "-m sonnet -c model_reasoning_effort=\"low\"",
                "--model sonnet --thinking low",
            ],
        ),
        (
            one,
            "low",
            [
                "--effort low",
                "-c model_reasoning_effort=\"low\"",
                "--thinking low",
            ],
        ),
    ] {
        let mut session = f.start();
        let mut params = config;
        params["protocol"] = json!(1);
        let (_, init) = session.call("initialize", &params);
        let init = init.expect("initialized");
        let listed = init["agents"].as_array().expect("a list").iter();
        let said: Vec<&Value> = listed.map(|agent| &agent["with"]).collect();
        let with = json!(with);
        assert_eq!(said, [&Value::Null, &with, &with, &with]);
        for (agent, args) in ["claude", "codex", "pi"].into_iter().zip(args) {
            let params = json!({"agent": agent, "prompt": "Why?", "cwd": f.work()});
            session.call("ask", &params).1.expect("answered");
            let ran = lines(&f.read(&format!("stub/{agent}/args"))).join(" ");
            assert!(ran.contains(args), "{agent}: {ran}");
        }
        let params = json!({"agent": "custom", "prompt": "Why?", "cwd": f.work()});
        session.call("ask", &params).1.expect("answered");
        assert_eq!(lines(&f.read("stub/my-agent/args")), ["--fast"]);
        // `doctor` says when a CLI hasn't the flag for that.
        f.put("stub/claude/unknown", "--effort");
        let doctor = session.call("doctor", &json!({})).1.expect("checks");
        let detail = "doesn't know --effort: upgrade claude";
        assert!(doctor.to_string().contains(detail), "{doctor}");
        session.close();
    }
}

/// Its text blocks join, and a suggestion in them is taken out.
#[test]
fn pis_text_blocks_make_the_answer_and_its_suggestion() {
    let f = Fixture::new();
    f.pi();
    f.put(
        "stub/pi/answer.jsonl",
        include_str!("fixtures/pi-suggestion.jsonl"),
    );
    assert_eq!(
        f.ask("pi", "Can this overflow?").1,
        Ok(json!({"text": "Yes: `x + y` overflows past `u32::MAX`.",
            "suggestion": "let total = x\n    .checked_add(y)?;", "read": []}))
    );
}

/// Pi exits 0 whatever happened: its last message's stop reason says
/// whether it failed.
#[test]
fn pi_fails_when_its_last_message_stopped_on_an_error() {
    let f = Fixture::new();
    f.pi();
    f.put(
        "stub/pi/answer.jsonl",
        include_str!("fixtures/pi-error.jsonl"),
    );
    assert_eq!(
        f.ask("pi", "Why?").1,
        Err(json!({"code": 1, "message": "pi failed: 529 overloaded"}))
    );
}

/// Pi retries a failed message itself: a good one after it is the answer.
#[test]
fn pi_answers_after_an_error_it_retried() {
    let f = Fixture::new();
    f.pi();
    f.put(
        "stub/pi/answer.jsonl",
        include_str!("fixtures/pi-retried.jsonl"),
    );
    assert_eq!(
        f.ask("pi", "Why?").1,
        Ok(json!({"text": "It can overflow; `checked_add` says so.", "read": []}))
    );
}

/// Pi's login check needs a provider named, so it isn't run: a start
/// without a usable model says so on stderr, before any message.
#[test]
fn pi_without_a_key_says_how_to_log_in() {
    let f = Fixture::new();
    f.pi();
    f.put(
        "stub/pi/answer.jsonl",
        "{\"type\":\"session\",\"version\":3,\"id\":\"s\",\"timestamp\":\"2026-11-20T18:04:02.021Z\",\"cwd\":\"/work\"}\n",
    );
    f.put(
        "stub/pi/stderr",
        "No API key found for the selected model.\n\n\
         Use /login to log into a provider via OAuth or API key. See:\n  \
         /opt/pi/docs/providers.md\n  /opt/pi/docs/models.md\n",
    );
    f.put("stub/pi/status", "1");
    assert_eq!(
        f.ask("pi", "Why?").1,
        Err(json!({"code": 2,
            "message": "pi isn't logged in; run `pi auth login <provider>`"}))
    );
}

/// Found on PATH, Pi is listed whatever its version; `doctor` shows its
/// version and recipe, and no login check, which needs a provider named.
#[test]
fn pi_on_path_is_listed_with_its_mark() {
    let f = Fixture::new();
    f.pi();
    f.put("stub/pi/version", "0.0.1-dev");
    let (mut session, init) = f.session(None);
    let (_, doctor) = session.call("doctor", &json!({}));
    session.close();
    assert_eq!(
        init["agents"],
        json!([{"name": "pi", "default": true, "mark": "read-only tools",
            "still": "can read your files, runs your extensions"}])
    );
    assert_eq!(
        doctor.expect("checks")["checks"],
        json!([
            {"name": "claude", "ok": true, "info": true, "detail": "not installed"},
            {"name": "codex", "ok": true, "info": true, "detail": "not installed"},
            {"name": "pi", "ok": true, "detail": "0.0.1-dev"},
            {"name": "pi recipe", "ok": true,
                "detail": "read-only tools: read, grep, find and ls only, MCP off, \
                           project config ignored, offline; no sandbox",
                "brief": "read-only tools · no sandbox"},
        ])
    );
}

/// An agent that isn't installed is a note, not a failure, while another
/// one answers; one the config names is a failure.
#[test]
fn doctor_fails_an_agent_not_installed_only_when_its_wanted() {
    let f = Fixture::new();
    f.claude();
    for (agent, codex) in [
        (
            None,
            json!({"name": "codex", "ok": true, "info": true, "detail": "not installed"}),
        ),
        (
            Some("codex"),
            json!({"name": "codex", "ok": false, "detail": "not installed"}),
        ),
    ] {
        let (mut session, _) = f.session(agent);
        let (_, doctor) = session.call("doctor", &json!({}));
        session.close();
        assert_eq!(
            doctor.expect("checks")["checks"],
            json!([
                {"name": "claude", "ok": true, "detail": "2.1.329 (Claude Code)", "brief": "2.1.329"},
                {"name": "claude recipe", "ok": true,
                    "detail": "read-only: Read, Grep and Glob only, MCP tools denied, user settings only",
                    "brief": "read-only: Read, Grep, Glob"},
                {"name": "claude auth", "ok": true, "detail": "logged in"},
                codex,
                {"name": "pi", "ok": true, "info": true, "detail": "not installed"},
            ]),
            "{agent:?}"
        );
    }
}

/// The config may name an agent only Fix with agent starts, as Amp:
/// `doctor` passes it, noting no ask goes to it, and fails it while it
/// isn't installed, as it would an agent with a recipe.
#[test]
fn doctor_passes_an_agent_named_for_fix_with_agent_only() {
    let f = Fixture::new();
    f.claude();
    let agent_row = |f: &Fixture| {
        let (mut session, _) = f.session(Some("amp"));
        let (_, doctor) = session.call("doctor", &json!({}));
        session.close();
        doctor.expect("checks")["checks"][0].clone()
    };
    assert_eq!(
        agent_row(&f),
        json!({"name": "agent", "ok": false,
            "detail": "amp is used for Fix with agent only, and isn't installed"})
    );
    f.amp();
    assert_eq!(
        agent_row(&f),
        json!({"name": "agent", "ok": true,
            "detail": "amp is used for Fix with agent only; asks go to claude"})
    );
}

/// `doctor` probes the agents side by side, each probe for 2 seconds at
/// most: two agents that never answer cost one wait, not four, say so in
/// their rows, and leave the rows of the one that answers, all in order.
#[test]
fn doctor_probes_side_by_side_and_says_who_didnt_answer() {
    let f = Fixture::new();
    f.claude().codex().pi();
    f.put("stub/claude/slow", "30");
    f.put("stub/codex/slow", "30");
    let (mut session, _) = f.session(None);
    let start = Instant::now();
    let (_, doctor) = session.call("doctor", &json!({}));
    let took = start.elapsed();
    session.close();
    assert_eq!(
        doctor.expect("checks")["checks"],
        json!([
            {"name": "claude", "ok": false, "detail": "`claude --version` didn't answer in 2s"},
            {"name": "claude recipe", "ok": true,
                "detail": "read-only: Read, Grep and Glob only, MCP tools denied, user settings only",
                    "brief": "read-only: Read, Grep, Glob"},
            {"name": "claude auth", "ok": false, "detail": "`claude auth status` didn't answer in 2s"},
            {"name": "codex", "ok": false, "detail": "`codex --version` didn't answer in 2s"},
            {"name": "codex recipe", "ok": true,
                "detail": "read-only sandbox: commands may run, no writes, no network, web search off",
                "brief": "read-only sandbox"},
            {"name": "codex auth", "ok": false, "detail": "`codex login status` didn't answer in 2s"},
            {"name": "pi", "ok": true, "detail": "1.5.2"},
            {"name": "pi recipe", "ok": true,
                "detail": "read-only tools: read, grep, find and ls only, MCP off, \
                           project config ignored, offline; no sandbox",
                "brief": "read-only tools · no sandbox"},
        ])
    );
    // One after another, the four 2s probes would take 8s; the margin is for
    // a loaded test machine.
    assert!(took < Duration::from_secs(6), "took {took:?}");
}

/// The version only informs `doctor`: an agent on PATH is listed and runs
/// whatever its `--version` says.
#[test]
fn an_agent_on_path_runs_whatever_its_version() {
    let f = Fixture::new();
    f.codex();
    f.put("stub/codex/version", "dev");
    f.put(
        "stub/codex/answer.jsonl",
        include_str!("fixtures/codex-answer.jsonl"),
    );
    let (mut session, init) = f.session(None);
    assert_eq!(
        init["agents"],
        json!([{"name": "codex", "default": true, "mark": "read-only sandbox",
            "still": "can read your other files"}])
    );
    let (_, answer) = session.call(
        "ask",
        &json!({"agent": "codex", "prompt": "Why?", "cwd": f.work()}),
    );
    let (_, doctor) = session.call("doctor", &json!({}));
    session.close();
    assert_eq!(
        answer,
        Ok(json!({"text": "It can overflow; `checked_add` says so.", "read": []}))
    );
    assert_eq!(
        doctor.expect("checks")["checks"],
        json!([
            {"name": "claude", "ok": true, "info": true, "detail": "not installed"},
            {"name": "codex", "ok": true, "detail": "codex-cli dev"},
            {"name": "codex recipe", "ok": true,
                "detail": "read-only sandbox: commands may run, no writes, no network, web search off",
                "brief": "read-only sandbox"},
            {"name": "codex auth", "ok": true, "detail": "logged in"},
            {"name": "pi", "ok": true, "info": true, "detail": "not installed"},
        ])
    );
}

/// A CLI whose `--help` doesn't list one of its recipe's flags fails the
/// recipe's row, saying which: every ask would fail on it.
#[test]
fn doctor_fails_a_recipe_its_cli_doesnt_know() {
    let f = Fixture::new();
    f.codex();
    f.put("stub/codex/unknown", "--ephemeral");
    let (mut session, _) = f.session(None);
    let (_, doctor) = session.call("doctor", &json!({}));
    session.close();
    assert_eq!(
        doctor.expect("checks")["checks"][2],
        json!({"name": "codex recipe", "ok": false,
            "detail": "doesn't know --ephemeral: upgrade codex"})
    );
}

#[test]
fn a_failed_run_says_why() {
    let f = Fixture::new();
    f.claude().codex();
    f.put(
        "stub/claude/answer.jsonl",
        include_str!("fixtures/claude-error.jsonl"),
    );
    f.put("stub/claude/status", "1");
    let failed = include_str!("fixtures/codex-failed.jsonl");
    f.put(
        "stub/codex/answer.jsonl",
        &failed.replace("401 Unauthorized", "400 Bad Request"),
    );
    f.put("stub/codex/status", "1");
    assert_eq!(
        f.ask("claude", "Why?").1,
        Err(json!({"code": 1, "message": "claude failed: API Error: 529 Overloaded"}))
    );
    assert_eq!(
        f.ask("codex", "Why?").1,
        Err(json!({"code": 1, "message": "codex failed: unexpected status 400 Bad Request"}))
    );
}

/// By its CLI's status, or with a login that expired, which is still one to
/// that, by what the run failed with.
#[test]
fn a_failed_run_while_logged_out_says_how_to_log_in() {
    let failed = include_str!("fixtures/codex-failed.jsonl");
    let other = failed.replace("401 Unauthorized", "400 Bad Request");
    for (answer, logged_out) in [(failed, false), (&*other, true)] {
        let f = Fixture::new();
        f.claude().codex();
        f.put("stub/codex/answer.jsonl", answer);
        f.put("stub/codex/status", "1");
        if logged_out {
            f.put("stub/codex/logged-out", "");
        }
        assert_eq!(
            f.ask("codex", "Why?").1,
            Err(json!({"code": 2, "message": "codex isn't logged in; run `codex login`"}))
        );
    }
}

/// A usage error says why on its first line, with a hint and the usage
/// after it, as a codex too old for a recipe's flag does.
#[test]
fn a_usage_error_says_its_error_line() {
    let f = Fixture::new();
    f.codex();
    f.put(
        "stub/codex/stderr",
        "error: unexpected argument '--ephemeral' found\n\n  \
         tip: a similar argument exists: '--experimental-json'\n\n\
         Usage: codex exec --json --sandbox <SANDBOX_MODE> [PROMPT]\n\n\
         For more information, try '--help'.\n",
    );
    f.put("stub/codex/status", "2");
    assert_eq!(
        f.ask("codex", "Why?").1,
        Err(json!({"code": 1,
            "message": "codex failed: error: unexpected argument '--ephemeral' found"}))
    );
}

/// Starts an ask of the sleeping stub claude, and returns its id and the
/// pids of claude and of the `sleep` it started.
fn ask_sleeping(f: &Fixture, session: &mut Session) -> (u64, String) {
    f.put("stub/claude/sleep", "");
    let id = session.request(
        "ask",
        &json!({"agent": "claude", "prompt": "Why?", "cwd": f.work()}),
    );
    let start = Instant::now();
    loop {
        if let Ok(pids) = fs::read_to_string(f.path("stub/claude/pids"))
            && pids.ends_with('\n')
        {
            return (id, pids);
        }
        assert!(start.elapsed() < WAIT, "claude didn't start");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn assert_gone(pids: &str) {
    for pid in pids.split_whitespace() {
        let start = Instant::now();
        while alive(pid) {
            assert!(start.elapsed() < WAIT, "{pid} still runs");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

#[test]
fn cancelling_an_ask_kills_the_agent_with_what_it_started() {
    let f = Fixture::new();
    f.claude();
    let (mut session, _) = f.session(None);
    let (id, pids) = ask_sleeping(&f, &mut session);
    session.notify("$/cancelRequest", &json!({"id": id}));
    let (_, answer) = session.answer(id);
    assert_eq!(answer, Err(json!({"code": -32800, "message": "cancelled"})));
    assert_gone(&pids);
    session.close();
}

/// dffy kills the plugin's process group when it quits, which doesn't
/// reach an agent in a group of its own: the plugin kills it as its stdin
/// ends.
#[test]
fn an_ask_running_when_dffy_goes_is_killed() {
    let f = Fixture::new();
    f.claude();
    let (mut session, _) = f.session(None);
    let (_, pids) = ask_sleeping(&f, &mut session);
    drop(session.stdin);
    assert!(session.child.wait().expect("exits").success());
    assert_gone(&pids);
}

/// A configured value with a space is a command of the user's: it gets the
/// prompt on stdin in the worktree, and what it prints is the reply.
#[test]
fn a_custom_command_is_the_default_and_its_stdout_is_the_reply() {
    let f = Fixture::new();
    f.claude()
        .install("my-agent", include_str!("fixtures/stubs/my-agent.sh"));
    f.put(
        "stub/my-agent/answer.txt",
        "Fine as is.\n\n````suggestion\nlet a = b;\n````\n",
    );
    let (mut session, init) = f.session(Some("my-agent --model fast"));
    assert_eq!(
        init["agents"],
        json!([
            {"name": "custom", "default": true, "mark": "custom", "still": "can do all you can"},
            {"name": "claude", "default": false, "mark": null, "still": "runs your own hooks",
                "turns": true},
        ])
    );
    let (_, answer) = session.call(
        "ask",
        &json!({"agent": "custom", "prompt": "Why?", "cwd": f.work()}),
    );
    assert_eq!(
        answer,
        Ok(json!({"text": "Fine as is.", "suggestion": "let a = b;", "read": null}))
    );
    assert_eq!(lines(&f.read("stub/my-agent/args")), ["--model", "fast"]);
    assert_eq!(f.read("stub/my-agent/stdin"), "Why?");
    assert_eq!(
        f.read("stub/my-agent/cwd").trim_end(),
        f.work().to_str().expect("utf-8")
    );

    f.put("stub/my-agent/error", "my-agent: no key\n");
    let (_, failed) = session.call(
        "ask",
        &json!({"agent": "custom", "prompt": "Why?", "cwd": f.work()}),
    );
    session.close();
    assert_eq!(
        failed,
        Err(json!({"code": 1, "message": "custom failed: my-agent: no key"}))
    );
}

#[test]
fn a_configured_name_picks_the_default() {
    let f = Fixture::new();
    f.claude().codex();
    let (session, init) = f.session(Some("codex"));
    session.close();
    assert_eq!(
        init["agents"],
        json!([
            {"name": "claude", "default": false, "mark": null, "still": "runs your own hooks",
                "turns": true},
            {"name": "codex", "default": true, "mark": "read-only sandbox",
                "still": "can read your other files"},
        ])
    );
}
