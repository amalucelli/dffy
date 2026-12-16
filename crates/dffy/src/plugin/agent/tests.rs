use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use dffy_core::git::{ObjectId, Repo, Snapshot};

use super::*;

const WAIT: Duration = Duration::from_secs(10);

/// Where the protocol's messages put the programs they name, as `@BIN@`.
const BIN: &str = "/opt/agents/bin";

/// The protocol's messages, which dffy-agent's tests hold the plugin to,
/// their programs under [`BIN`].
fn messages() -> Value {
    let text = include_str!("../../../tests/fixtures/agent-protocol/messages.json");
    let text = text.replace("@BIN@", BIN).replace("@VERSION@", "0.7.0");
    json::parse(text.as_bytes()).expect("JSON")
}

fn message(name: &str, part: &str) -> Value {
    let messages = messages();
    messages
        .get(name)
        .and_then(|m| m.get(part))
        .unwrap_or_else(|| panic!("{name}.{part}"))
        .clone()
}

fn encoded(value: &Value) -> String {
    let mut out = String::new();
    json::write(&mut out, value);
    out
}

/// A response to request `@ID@` holding `value` under `key`.
fn response(key: &str, value: &Value) -> String {
    format!(
        r#"{{"jsonrpc":"2.0","id":@ID@,"{key}":{}}}"#,
        encoded(value)
    )
}

/// The test plugin as `dffy-agent` in a directory of its own, which lists
/// the agents of the protocol's `initialize` answer.
struct Stub(tempfile::TempDir);

impl Stub {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(PROGRAM);
        std::fs::write(
            &path,
            include_str!("../../../tests/fixtures/stubs/review-plugin.sh"),
        )
        .expect("write");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        let stub = Self(dir);
        stub.answer(
            "initialize",
            &[&response("result", &message("initialize", "result"))],
        );
        stub
    }

    fn answer(&self, stem: &str, lines: &[&str]) {
        let out: String = lines.iter().flat_map(|l| [*l, "\n"]).collect();
        std::fs::write(self.0.path().join(format!("{stem}.out")), out).expect("write");
    }

    fn touch(&self, name: &str) -> PathBuf {
        let path = self.0.path().join(name);
        std::fs::write(&path, "").expect("write");
        path
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.0.path().join(name)).unwrap_or_default()
    }

    /// The stub as the plugin, with `config` as the config's `agent`, its
    /// asks reading `/`.
    fn start(&self, config: Option<&str>) -> Plugin {
        self.start_with(Settings {
            agent: config.map(str::to_owned),
            ..Settings::default()
        })
    }

    fn start_with(&self, config: Settings) -> Plugin {
        let path = self.0.path().join(PROGRAM);
        let command = move || {
            let mut command = Command::new(&path);
            command.process_group(0);
            Ok(command)
        };
        let state = State {
            config,
            cwd: "/".to_owned(),
        };
        Plugin::spawn(Box::new(command), state).expect("starts")
    }
}

/// Everything `request` says, until it ends.
fn ask(plugin: &Plugin, request: &Request) -> (Run, Vec<Said>) {
    let (tx, rx) = mpsc::channel();
    let run = plugin.request(request, move |said| {
        tx.send(said).ok();
    });
    let mut said = Vec::new();
    while !matches!(said.last(), Some(Said::Answered(_) | Said::Checks(_))) {
        said.push(rx.recv_timeout(WAIT).expect("the request ends"));
    }
    (run, said)
}

fn prompt(name: &str) -> String {
    let params = message(name, "params");
    params
        .get("prompt")
        .and_then(Value::as_str)
        .expect("a prompt")
        .to_owned()
}

/// dffy's `initialize` carries the config's `agent` unread, and its `ask`
/// the agent picked, the prompt and the working tree, as the protocol's
/// messages have them; what the plugin says back reads as they mean.
#[test]
fn an_ask_carries_and_reads_what_the_protocol_says() {
    let stub = Stub::new();
    let progress: Vec<String> = (message("ask", "progress").as_array().expect("a list"))
        .iter()
        .map(|p| {
            format!(
                r#"{{"jsonrpc":"2.0","method":"progress","params":{{"request":@ID@,"progress":{}}}}}"#,
                encoded(p)
            )
        })
        .collect();
    let mut lines: Vec<&str> = progress.iter().map(String::as_str).collect();
    // Nobody here hears what the agent says on the way.
    let said = format!(
        r#"{{"jsonrpc":"2.0","method":"said","params":{{"request":@ID@,"text":{}}}}}"#,
        encoded(&message("ask", "said"))
    );
    lines.push(&said);
    let result = response("result", &message("ask", "result"));
    lines.push(&result);
    stub.answer("ask", &lines);
    let plugin = stub.start_with(Settings {
        agent: Some("codex".to_owned()),
        model: Some("sonnet".to_owned()),
        effort: Some("low".to_owned()),
    });
    let request = Request::Ask {
        agent: Some("claude".to_owned()),
        prompt: prompt("ask"),
        ends: Ends::default(),
    };
    let (_, said) = ask(&plugin, &request);
    let claude = Agent {
        name: "claude".to_owned(),
        default: false,
        mark: None,
        still: Some("runs your own hooks".to_owned()),
        with: Some("sonnet · low".to_owned()),
    };
    let mut expected = vec![Said::Asking(claude)];
    expected.extend(["starting…", "thinking…", "writing…"].map(|p| Said::Progress(p.to_owned())));
    expected.push(Said::Answered(Ok(Answer {
        text: "Yes: `x + y` overflows past `u32::MAX`.".to_owned(),
        suggestion: Some("let total = x\n    .checked_add(y)?;".to_owned()),
    })));
    assert_eq!(said, expected);
    plugin.close();

    let mut init = message("initialize", "params");
    if let Value::Object(fields) = &mut init
        && let Some((_, Value::Object(client))) = fields.iter_mut().find(|(k, _)| k == "client")
    {
        client.retain(|(k, _)| k != "version");
        client.push((
            "version".to_owned(),
            Value::String(env!("CARGO_PKG_VERSION").to_owned()),
        ));
    }
    let sent = stub.read("initialized");
    assert_eq!(json::parse(sent.trim().as_bytes()), Ok(init), "{sent}");
    let calls = stub.read("calls");
    let asked = calls.lines().next().and_then(|l| l.strip_prefix("ask "));
    let asked = json::parse(asked.expect(&calls).as_bytes());
    assert_eq!(asked, Ok(message("ask", "params")));
}

/// Without a config value, `initialize` has no `agent`, and an ask without
/// an agent goes to the one the plugin calls the default.
#[test]
fn an_ask_without_an_agent_goes_to_the_default() {
    let stub = Stub::new();
    stub.answer(
        "ask",
        &[r#"{"jsonrpc":"2.0","id":@ID@,"result":{"text":"Fine."}}"#],
    );
    let plugin = stub.start(None);
    let request = Request::Ask {
        agent: None,
        prompt: "Is it?\n".to_owned(),
        ends: Ends::default(),
    };
    let (_, said) = ask(&plugin, &request);
    let codex = Agent {
        name: "codex".to_owned(),
        default: true,
        mark: Some("read-only sandbox".to_owned()),
        still: Some("can read your other files".to_owned()),
        with: Some("sonnet · low".to_owned()),
    };
    assert_eq!(
        said,
        [
            Said::Asking(codex),
            Said::Answered(Ok(Answer {
                text: "Fine.".to_owned(),
                suggestion: None
            }))
        ]
    );
    plugin.close();
    assert!(!stub.read("initialized").contains("agent"));
    assert!(stub.read("calls").starts_with("ask {\"agent\":\"codex\","));
}

/// The model and the effort that the config names go to the plugin unread,
/// which says which agents run with them.
#[test]
fn the_configs_model_and_effort_go_to_the_plugin() {
    let stub = Stub::new();
    let agents = r#"[{"name":"claude","with":"sonnet · low"},{"name":"custom"},{"name":"pi","with":"a\u001b"}]"#;
    let init = format!(r#"{{"protocol":1,"agents":{agents}}}"#);
    let init = json::parse(init.as_bytes()).expect("JSON");
    stub.answer("initialize", &[&response("result", &init)]);
    let config = Settings {
        model: Some("son\"net".to_owned()),
        effort: Some("low".to_owned()),
        ..Settings::default()
    };
    let plugin = stub.start_with(config);
    let (tx, rx) = mpsc::channel();
    plugin.on_ready(move |ready| {
        tx.send(ready).ok();
    });
    let ready = rx.recv_timeout(WAIT).expect("said").expect("ready");
    let with: Vec<_> = ready.agents.iter().map(|of| of.with.as_deref()).collect();
    assert_eq!(with, [Some("sonnet · low"), None, None]);
    plugin.close();
    let sent = stub.read("initialized");
    let sent = json::parse(sent.trim().as_bytes()).expect("JSON");
    let field = |key| sent.get(key).and_then(Value::as_str);
    assert_eq!(
        (field("agent"), field("model"), field("effort")),
        (None, Some("son\"net"), Some("low"))
    );
}

/// What an ask took comes before its answer, and before its failure. What
/// isn't a number that can be so isn't known.
#[test]
fn an_ask_hears_what_it_took() {
    let hear = |key: &str, value: &Value| {
        let stub = Stub::new();
        stub.answer("ask", &[&response(key, value)]);
        let plugin = stub.start(None);
        let request = Request::Ask {
            agent: None,
            prompt: "Is it?\n".to_owned(),
            ends: Ends::default(),
        };
        let (tx, rx) = mpsc::channel();
        let heard = move |what| {
            tx.send(what).ok();
        };
        plugin.ask_in(Cwd::Worktree, &request, heard, |_| {});
        let heard = rx.recv_timeout(WAIT).expect("heard");
        plugin.close();
        heard
    };
    let used = Used {
        first_ms: Some(38_000),
        turns: Some(20),
        tokens: Some(421_100),
        cost: Some(840_000),
        api_key: false,
    };
    assert_eq!(
        hear("result", &message("took", "result")),
        Heard::Used(used)
    );
    let failed = Used {
        first_ms: None,
        turns: Some(2),
        tokens: Some(0),
        cost: Some(0),
        api_key: false,
    };
    assert_eq!(
        hear("error", &message("took", "error")),
        Heard::Used(failed)
    );
    let odd = r#"{"text":"Fine.","took":{"turns":-1,"sent_tokens":4,"usd":"free"}}"#;
    let odd = json::parse(odd.as_bytes()).expect("JSON");
    assert_eq!(hear("result", &odd), Heard::Used(Used::default()));
    let keyed = r#"{"text":"Fine.","took":{"usd":0.5,"api_key":true}}"#;
    let keyed = json::parse(keyed.as_bytes()).expect("JSON");
    let keyed_used = Used {
        cost: Some(500_000),
        api_key: true,
        ..Used::default()
    };
    assert_eq!(hear("result", &keyed), Heard::Used(keyed_used));
}

/// An ask's turns go to an agent the plugin can hold to them, with what the
/// prompt says of them, and to no other. One stopped there is heard to be.
#[test]
fn an_ask_has_turns_where_its_agent_is_held_to_them() {
    let stub = Stub::new();
    stub.answer(
        "ask",
        &[&response("result", &message("outOfTurns", "result"))],
    );
    let plugin = stub.start(None);
    let ask = |agent: &str| {
        let request = Request::Ask {
            agent: Some(agent.to_owned()),
            prompt: "Can this overflow?\n".to_owned(),
            ends: Ends {
                turns: Some((20, "You have 20 turns.\n")),
                ..Ends::default()
            },
        };
        let (tx, rx) = mpsc::channel();
        let heard = move |what| {
            tx.send(what).ok();
        };
        plugin.ask_in(Cwd::Worktree, &request, heard, |_| {});
        let mut heard: Vec<Heard> = Vec::new();
        while !matches!(heard.last(), Some(Heard::Read(_))) {
            heard.push(rx.recv_timeout(WAIT).expect("heard"));
        }
        let calls = stub.read("calls");
        let asked = calls.lines().last().and_then(|l| l.strip_prefix("ask "));
        (
            heard,
            json::parse(asked.expect(&calls).as_bytes()).expect("JSON"),
        )
    };
    let (heard, asked) = ask("claude");
    assert_eq!(asked, message("outOfTurns", "params"));
    assert!(heard.contains(&Heard::OutOfTurns), "{heard:?}");
    let (_, asked) = ask("codex");
    plugin.close();
    assert_eq!(asked.get("turns"), None);
    let prompt = asked.get("prompt").and_then(Value::as_str);
    assert_eq!(prompt, Some("Can this overflow?\n"));
}

/// An ask whose agent mustn't read the working tree names an empty
/// directory of its own, there while the ask runs and gone once it ends.
#[test]
fn an_ask_away_from_the_working_tree_runs_in_an_empty_directory() {
    let stub = Stub::new();
    stub.answer(
        "ask",
        &[r#"{"jsonrpc":"2.0","id":@ID@,"result":{"text":"Fine."}}"#],
    );
    let gate = stub.touch("ask.gate");
    let plugin = stub.start(None);
    let request = Request::Ask {
        agent: None,
        prompt: "Is it?\n".to_owned(),
        ends: Ends::default(),
    };
    let (tx, rx) = mpsc::channel();
    let runs: Vec<Run> = (0..2)
        .map(|_| {
            let tx = tx.clone();
            plugin.request_in(Cwd::Empty, &request, move |said| {
                tx.send(said).ok();
            })
        })
        .collect();
    // Once the stub read both, each on a line of its own.
    let until = Instant::now() + WAIT;
    let dirs = loop {
        let calls = stub.read("calls");
        let dirs: Vec<PathBuf> = calls
            .lines()
            .filter_map(|l| json::parse(l.strip_prefix("ask ")?.as_bytes()).ok())
            .filter_map(|params| Some(PathBuf::from(params.get("cwd")?.as_str()?)))
            .collect();
        if dirs.len() == 2 {
            break dirs;
        }
        assert!(Instant::now() < until, "{calls}");
        std::thread::sleep(Duration::from_millis(5));
    };
    assert_ne!(dirs[0], dirs[1], "each ask has its own");
    for dir in &dirs {
        assert!(dir.is_absolute(), "{}", dir.display());
        let mode = std::fs::metadata(dir).expect("there").permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
        assert_eq!(std::fs::read_dir(dir).expect("read").count(), 0);
    }
    std::fs::remove_file(gate).expect("open the gate");
    let mut ended = 0;
    while ended < runs.len() {
        if let Said::Answered(answer) = rx.recv_timeout(WAIT).expect("an ask ends") {
            assert!(answer.is_ok(), "{answer:?}");
            ended += 1;
        }
    }
    while dirs.iter().any(|dir| dir.exists()) {
        assert!(Instant::now() < until, "{dirs:?} left");
        std::thread::sleep(Duration::from_millis(5));
    }
    plugin.close();
}

/// The copy of a change that touches nothing, which has dffy's own files.
fn copy() -> ChangeCopy {
    let dir = tempfile::tempdir().expect("tempdir");
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .args(args)
            .current_dir(dir.path())
            .output()
            .expect("git runs");
        assert!(out.status.success(), "{args:?}");
        String::from_utf8(out.stdout).expect("utf-8")
    };
    git(&["init", "-q"]);
    let tree = git(&["write-tree"]);
    let tree = ObjectId::from_hex(tree.trim().as_bytes()).expect("an id");
    let repo = Repo::discover(dir.path()).expect("a repository");
    ChangeCopy::make(
        &repo,
        [Snapshot::Tree(tree); 2],
        &[],
        &AtomicBool::new(false),
    )
    .expect("copied")
}

/// An ask in a copy of a change runs there, and the copy is gone once it
/// ends. What the agent says comes as it does, up to a limit. Which files
/// it read comes just before its answer, but for those that can't be in the
/// copy; when the plugin doesn't know, that it doesn't.
#[test]
fn an_ask_in_a_copy_hears_what_its_agent_says_and_reads() {
    let stub = Stub::new();
    let request = Request::Ask {
        agent: None,
        prompt: "Is it?\n".to_owned(),
        ends: Ends::default(),
    };
    let plugin = stub.start(None);
    let ask = |said: &[&str], answer: &Value| {
        let said = said.iter().map(|text| {
            let text = encoded(&Value::String((*text).to_owned()));
            format!(
                r#"{{"jsonrpc":"2.0","method":"said","params":{{"request":@ID@,"text":{text}}}}}"#
            )
        });
        let mut lines: Vec<String> = said.collect();
        lines.push(response("result", answer));
        let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
        stub.answer("ask", &lines);
        let (tx, rx) = mpsc::channel();
        let heard = tx.clone();
        plugin.ask_in(
            copy(),
            &request,
            move |what| {
                heard.send(Err(what)).ok();
            },
            move |said| {
                tx.send(Ok(said)).ok();
            },
        );
        let mut said = Vec::new();
        while !matches!(said.last(), Some(Ok(Said::Answered(_)))) {
            said.push(rx.recv_timeout(WAIT).expect("the ask ends"));
        }
        let calls = stub.read("calls");
        let asked = calls.lines().last().and_then(|l| l.strip_prefix("ask "));
        let asked = json::parse(asked.expect(&calls).as_bytes()).expect("JSON");
        let cwd = PathBuf::from(asked.get("cwd").and_then(Value::as_str).expect("a cwd"));
        assert_eq!(asked.get("untrusted"), Some(&Value::Bool(true)));
        let until = Instant::now() + WAIT;
        while cwd.exists() {
            assert!(Instant::now() < until, "{} left", cwd.display());
            std::thread::sleep(Duration::from_millis(5));
        }
        said.remove(0).expect("the agent asked");
        assert!(said.pop().is_some_and(|said| said.is_ok()));
        let heard = said.into_iter().map(|said| said.expect_err("not said"));
        heard.collect::<Vec<Heard>>()
    };
    let files = |files: &[&str]| Heard::Read(Some(files.iter().map(|&f| f.to_owned()).collect()));
    let words = |text: &str| Heard::Said(text.to_owned());
    let long = "x".repeat(MAX_SAID);
    assert_eq!(
        ask(
            &["One.", "Two.\nThree.", &long],
            &message("reads", "result")
        ),
        [
            words("One."),
            words("Two.\nThree."),
            words(&long["One.Two.\nThree.".len()..]),
            files(&["dffy/diff/src/sum.rs.diff", "src/lib.rs", "src/sum.rs"])
        ]
    );
    let odd = r#"{"text":"Fine.","read":["b.rs","/etc/passwd","../out","","b.rs","a/../../b",7]}"#;
    assert_eq!(
        ask(&[], &json::parse(odd.as_bytes()).expect("JSON")),
        [files(&["b.rs"])]
    );
    for untold in [r#"{"text":"Fine."}"#, r#"{"text":"Fine.","read":null}"#] {
        assert_eq!(
            ask(&[], &json::parse(untold.as_bytes()).expect("JSON")),
            [Heard::Read(None)]
        );
    }
    let none = r#"{"text":"Fine.","read":[]}"#;
    assert_eq!(
        ask(&[], &json::parse(none.as_bytes()).expect("JSON")),
        [files(&[])]
    );
    plugin.close();
}

/// A failed ask ends with the plugin's own words, a login hint included;
/// an agent it doesn't list is refused before anything is sent, in the
/// words the plugin would use.
#[test]
fn a_failed_ask_says_the_plugins_message() {
    let stub = Stub::new();
    stub.answer(
        "ask",
        &[&response("error", &message("notLoggedIn", "error"))],
    );
    let plugin = stub.start(None);
    let ended = |agent: &str| {
        let request = Request::Ask {
            agent: Some(agent.to_owned()),
            prompt: prompt("notLoggedIn"),
            ends: Ends::default(),
        };
        ask(&plugin, &request).1.pop()
    };
    assert_eq!(
        ended("claude"),
        Some(Said::Answered(Err(
            "claude isn't logged in; run `claude auth login`".to_owned()
        )))
    );
    let unknown = message("unknownAgent", "error");
    let words = unknown.get("message").and_then(Value::as_str);
    assert_eq!(
        ended("gemini"),
        Some(Said::Answered(Err(words.expect("a message").to_owned())))
    );
    plugin.close();
    assert_eq!(
        stub.read("calls").matches("ask ").count(),
        1,
        "gemini isn't asked"
    );
}

/// A cancelled ask is asked to stop with `$/cancelRequest`, and ends as
/// the plugin answers it.
#[test]
fn a_cancelled_ask_asks_the_plugin_to_stop() {
    let stub = Stub::new();
    let gate = stub.touch("ask.gate");
    stub.answer(
        "ask",
        &[r#"{"jsonrpc":"2.0","id":@ID@,"result":{"text":"Too late."}}"#],
    );
    stub.answer(
        "_cancelRequest",
        &[&response("error", &message("cancelled", "error"))],
    );
    let plugin = stub.start(None);
    let (tx, rx) = mpsc::channel();
    let request = Request::Ask {
        agent: None,
        prompt: prompt("cancelled"),
        ends: Ends::default(),
    };
    let run = plugin.request(&request, move |said| {
        tx.send(said).ok();
    });
    assert!(matches!(rx.recv_timeout(WAIT), Ok(Said::Asking(_))));
    run.cancel();
    assert_eq!(
        rx.recv_timeout(WAIT),
        Ok(Said::Answered(Err("cancelled".to_owned())))
    );
    assert!(stub.read("calls").contains("$/cancelRequest {\"id\":"));
    std::fs::remove_file(gate).expect("open the gate");
    plugin.close();
}

#[test]
fn doctor_reads_the_plugins_checks() {
    let stub = Stub::new();
    stub.answer(
        "doctor",
        &[&response("result", &message("doctor", "result"))],
    );
    let plugin = stub.start(None);
    let (_, said) = ask(&plugin, &Request::Doctor);
    plugin.close();
    let Some(Said::Checks(Ok(checks))) = said.last() else {
        panic!("{said:?}");
    };
    assert_eq!(checks.len(), 7);
    assert_eq!(
        checks[0],
        Check {
            name: "claude".to_owned(),
            ok: true,
            detail: "2.1.329 (Claude Code)".to_owned(),
            brief: Some("2.1.329".to_owned()),
            info: false,
        }
    );
    assert!(checks[6].ok && checks[6].info, "{:?}", checks[6]);
}

/// The agents' names are what a mention names, and their marks one
/// printable line; a handoff names its program by an absolute path, and
/// takes its prompt in its arguments or on the clipboard; another protocol
/// is refused.
#[test]
fn an_initialize_answer_is_checked() {
    let parse = |text: &str| json::parse(text.as_bytes()).expect("JSON");
    let good = r#"{"protocol":1,"agents":[{"name":"claude","default":true,"mark":null}],"handoffs":[{"name":"amp","program":"/bin/amp","args":["{prompt}"]}]}"#;
    assert_eq!(
        Init::decode(&parse(good)).map(|i| (i.agents.len(), i.handoffs.len())),
        Ok((1, 1))
    );
    for (answer, why) in [
        (
            good.replace("\"/bin/amp\"", "\"amp\""),
            "amp's program isn't an absolute path",
        ),
        (
            good.replace("[\"{prompt}\"]", "[]"),
            "amp's handoff takes no prompt",
        ),
        (
            good.replace("[\"{prompt}\"]", "[1]"),
            "amp's args aren't text",
        ),
        (
            good.replace("[\"{prompt}\"]", "[],\"prompt\":\"stdin\""),
            "amp's prompt is stdin, and dffy knows only clipboard",
        ),
        (good.replace("\"amp\"", "\"A m p\""), "a handoff's name"),
        (good.replace("claude", "Claude Code"), "an agent's name"),
        (
            good.replace("null", "\"read\\u001b[2Jonly\""),
            "mark isn't 1 to 60 printable",
        ),
        (good.replace(":1,", ":2,"), "speaks agent protocol 2"),
        (
            good.replace(",\"agents\":[", ",\"none\":["),
            "lists no agents",
        ),
    ] {
        let refused = Init::decode(&parse(&answer)).expect_err(&answer);
        assert!(refused.contains(why), "{answer}: {refused}");
    }
}

/// A plugin that can't do all that this dffy asks for is said to be old, by
/// its version if it gives that, and isn't asked for what it can't do.
#[test]
fn an_old_plugin_is_said_to_be() {
    let old = |capabilities: &str, version: &str| {
        let answer =
            format!(r#"{{"protocol":1,{version}"agents":[],"capabilities":{capabilities}}}"#);
        let init = Init::decode(&json::parse(answer.as_bytes()).expect("JSON"));
        init.expect("decodes").ready().outdated
    };
    let words = |version: &str| {
        Some(format!(
            "dffy-agent{version} is older than this dffy: update it"
        ))
    };
    assert_eq!(old("{}", ""), words(""));
    let some = r#"{"beside":true}"#;
    assert_eq!(old(some, r#""version":"0.6.0","#), words(" 0.6.0"));
    let all = r#"{"beside":true,"untrusted":true,"more":1}"#;
    assert_eq!(old(all, r#""version":"0.6.0","#), None);

    let stub = Stub::new();
    let init = r#"{"protocol":1,"agents":[{"name":"claude"}],"capabilities":{}}"#;
    let init = json::parse(init.as_bytes()).expect("JSON");
    stub.answer("initialize", &[&response("result", &init)]);
    let asked = ask_beside(&stub, Path::new("/tmp/beside"), r#"{"text":"Fine."}"#).1;
    assert_eq!(asked.get("beside"), None);
}

/// A prompt ends as it's to with the plugin there is: one that says that it
/// hands over what an agent says on the way, or one that doesn't.
#[test]
fn a_prompt_ends_by_what_the_plugin_hands_over() {
    let sent = |capabilities: &str| {
        let stub = Stub::new();
        let init = format!(
            r#"{{"protocol":1,"agents":[{{"name":"claude"}}],"capabilities":{capabilities}}}"#
        );
        let init = json::parse(init.as_bytes()).expect("JSON");
        stub.answer("initialize", &[&response("result", &init)]);
        stub.answer(
            "ask",
            &[r#"{"jsonrpc":"2.0","id":@ID@,"result":{"text":"Fine."}}"#],
        );
        let plugin = stub.start(None);
        let request = Request::Ask {
            agent: None,
            prompt: "Is it?\n".to_owned(),
            ends: Ends {
                heard: "Say so once.\n",
                unheard: "Say it all at the end.\n",
                turns: None,
            },
        };
        ask(&plugin, &request);
        plugin.close();
        let calls = stub.read("calls");
        let asked = calls.lines().next().and_then(|l| l.strip_prefix("ask "));
        let asked = json::parse(asked.expect(&calls).as_bytes()).expect("JSON");
        let prompt = asked.get("prompt").and_then(Value::as_str);
        prompt.expect("a prompt").to_owned()
    };
    assert_eq!(sent(r#"{"said":true}"#), "Is it?\nSay so once.\n");
    for old in ["{}", r#"{"said":false}"#, r#"{"beside":true}"#] {
        assert_eq!(sent(old), "Is it?\nSay it all at the end.\n", "{old}");
    }
}

/// Asks `stub` with the directory `beside` to read too. What's heard of the
/// answer, and what was sent.
fn ask_beside(stub: &Stub, beside: &Path, answer: &str) -> (Heard, Value) {
    let answer = json::parse(answer.as_bytes()).expect("JSON");
    stub.answer("ask", &[&response("result", &answer)]);
    let plugin = stub.start(None);
    let request = Request::Ask {
        agent: None,
        prompt: "Is it?\n".to_owned(),
        ends: Ends::default(),
    };
    let (tx, rx) = mpsc::channel();
    let heard = move |what| {
        tx.send(what).ok();
    };
    plugin.ask_in(Place::Beside(beside.to_owned()), &request, heard, |_| {});
    let heard = rx.recv_timeout(WAIT).expect("the ask ends");
    plugin.close();
    let calls = stub.read("calls");
    let asked = calls.lines().next().and_then(|l| l.strip_prefix("ask "));
    let asked = json::parse(asked.expect(&calls).as_bytes()).expect("JSON");
    (heard, asked)
}

/// A directory beside the working tree is named for the agent to read, and
/// what it read there is told by its whole path. What isn't in either isn't
/// told.
#[test]
fn an_ask_names_what_to_read_beside_the_working_tree() {
    let read = r#"{"text":"Fine.","read":["b.rs","/tmp/beside/1.diff","/tmp/beside/../x","/tmp/other","/tmp/beside"]}"#;
    let (heard, asked) = ask_beside(&Stub::new(), Path::new("/tmp/beside"), read);
    let files = ["/tmp/beside/1.diff", "b.rs"].map(str::to_owned);
    assert_eq!(heard, Heard::Read(Some(files.to_vec())));
    let field = |key| asked.get(key).and_then(Value::as_str);
    assert_eq!(
        (field("cwd"), field("beside")),
        (Some("/"), Some("/tmp/beside"))
    );
    assert_eq!(asked.get("untrusted"), None, "it's the user's own");
}

/// The handoffs `initialize` describes, read as the protocol's messages
/// have them: an agent on its prompt as an argument, or one whose prompt
/// goes on the clipboard, which no ask goes to. Waiting for them doesn't
/// take the place of waiting for the agents.
#[test]
fn the_handoffs_read_as_the_protocol_says() {
    let stub = Stub::new();
    let plugin = stub.start(None);
    let (tx, rx) = mpsc::channel();
    let agents = tx.clone();
    plugin.on_ready(move |listed| {
        let count = |ready: Ready| format!("{} {:?}", ready.agents.len(), ready.outdated);
        agents.send((0, listed.map(count))).ok();
    });
    for (i, config) in [None, Some("amp")].into_iter().enumerate() {
        let tx = tx.clone();
        plugin.on_handoff(config.map(str::to_owned), move |handoff| {
            tx.send((i + 1, handoff.map(|h| format!("{h:?}")))).ok();
        });
    }
    // The answers come in whatever order the plugin's thread delivers them.
    let mut said: Vec<_> = (0..3)
        .map(|_| rx.recv_timeout(WAIT).expect("said"))
        .collect();
    said.sort_by_key(|(i, _)| *i);
    let said: Vec<_> = said.into_iter().map(|(_, s)| s).collect();
    plugin.close();
    assert_eq!(
        said,
        [
            Ok("2 None".to_owned()),
            Ok(format!(
                "{:?}",
                Handoff {
                    name: "claude".to_owned(),
                    program: PathBuf::from(format!("{BIN}/claude")),
                    args: vec!["{prompt}".to_owned()],
                    clipboard: false,
                }
            )),
            Ok(format!(
                "{:?}",
                Handoff {
                    name: "amp".to_owned(),
                    program: PathBuf::from(format!("{BIN}/amp")),
                    args: Vec::new(),
                    clipboard: true,
                }
            )),
        ]
    );
}

/// A thread goes to the agent the config names, else to the first the
/// plugin lists; a command of yours in the config takes no thread, so the
/// first takes it. A name the plugin doesn't list is refused.
#[test]
fn a_thread_goes_to_the_agent_picked_from_the_handoffs() {
    let listing = |names: &[&str]| {
        let handoffs: Vec<String> = (names.iter())
            .map(|name| {
                format!(r#"{{"name":"{name}","program":"/bin/{name}","args":["{{prompt}}"]}}"#)
            })
            .collect();
        let answer = format!(
            r#"{{"protocol":1,"agents":[],"handoffs":[{}]}}"#,
            handoffs.join(",")
        );
        Init::decode(&json::parse(answer.as_bytes()).expect("JSON")).expect("decodes")
    };
    let pick = |init: &Init, config| init.handoff(config).map(|h| h.name.clone());
    let all = listing(&["claude", "codex", "pi", "amp"]);
    assert_eq!(pick(&all, None), Ok("claude".to_owned()));
    assert_eq!(pick(&all, Some("amp")), Ok("amp".to_owned()));
    assert_eq!(pick(&all, Some("my-agent --fast")), Ok("claude".to_owned()));
    assert_eq!(pick(&listing(&["pi", "amp"]), None), Ok("pi".to_owned()));
    assert_eq!(
        pick(&listing(&["codex"]), Some("claude")),
        Err("no agent named claude to hand the thread to; codex".to_owned())
    );
    assert_eq!(
        pick(&listing(&[]), None),
        Err("dffy-agent lists no agent to hand the thread to; dffy doctor says why".to_owned())
    );
}

/// A handoff's command is its program and arguments, the prompt in place
/// of `{prompt}`; one whose prompt goes on the clipboard has none of it.
#[test]
fn a_handoffs_command_carries_the_prompt_where_it_says() {
    let handoff = |args: &[&str], clipboard| Handoff {
        name: "agent".to_owned(),
        program: PathBuf::from("/bin/agent"),
        args: args.iter().map(|a| (*a).to_owned()).collect(),
        clipboard,
    };
    assert_eq!(
        handoff(&["--fast", "{prompt}"], false).command("Address it"),
        ["/bin/agent", "--fast", "Address it"].map(OsString::from)
    );
    assert_eq!(
        handoff(&[], true).command("Address it"),
        ["/bin/agent"].map(OsString::from)
    );
}
