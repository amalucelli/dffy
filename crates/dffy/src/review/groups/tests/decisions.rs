use std::io::{BufRead as _, BufReader, Write as _};
use std::os::unix::fs::PermissionsExt as _;
use std::process::Stdio;

use super::super::decisions::marks::Then;
use super::super::decisions::{
    Around, Basis, Came, Check, Deciding, Decision, Headline, Needs, Next, Settled, Sheet, State,
};
use super::super::findings::Others;
use super::super::summary::Now;
use super::summary::prompt_of;
use super::*;
use crate::plugin::json;
use crate::plugin::review::{CheckState, HostCheck};
use crate::review::session::{HostSays, Standing};
use crate::review::{Change, Comment, Op, Target};

fn check(name: &str, came: Came, other_code: bool) -> Check {
    Check {
        name: name.to_owned(),
        came,
        other_code,
    }
}

pub(super) fn passed(name: &str) -> Check {
    check(name, Came::Passed, false)
}

fn failed() -> Came {
    Came::Failed("failed: lint".to_owned())
}

pub(super) const SAYS: &str =
    r#"{"summary":"Adding two large numbers says when they don't fit. It wrapped."}"#;
pub(super) const DONE: &str = r#"{"done":true}"#;

/// A line that raises something at stake, which `lines` of `SUM` prove.
pub(super) fn raises(stake: &str, lines: &str) -> String {
    let proof = format!(r#"{{"path":"src/sum.rs","side":"new","lines":"{lines}"}}"#);
    with_proof(stake, &proof)
}

fn with_proof(stake: &str, proof: &str) -> String {
    format!(
        r#"{{"decision":{{"stake":"{stake}","says":"Of {stake}.","wrong":"It wraps.","needs":"fix","question":"Is it meant?","proof":[{proof}]}}}}"#
    )
}

impl Fixture {
    /// Run `id` reads the one file of code there is, and says `lines`.
    pub(super) fn reads(&self, grouping: &mut Grouping, id: u64, lines: &[&str]) -> Vec<Effect> {
        self.summarize(grouping, id);
        grouping.said(id, claude());
        for id in [id, twin(id)] {
            grouping.opened(id, vec!["src/sum.rs".to_owned()]);
        }
        taken(grouping, id, &lines.join("\n"))
    }

    /// What's so now of what's to decide.
    fn settled(&self, grouping: &Grouping, comments: Option<&Comments>) -> Settled {
        let (repo, diff) = (self.repo(), self.diff());
        let diffs: Vec<FileDiff> = (diff.changes.into_iter())
            .map(|change| repo.file_diff(change, &diff.options).expect("reads"))
            .collect();
        let outlines: Vec<(Vec<Entry>, Outline)> = (diffs.iter())
            .map(|diff| {
                let outline = Outline::of(diff, crate::grammars()).expect("outlines");
                (entries(diff, &outline), outline)
            })
            .collect();
        let now = outlines.iter().flat_map(|(entries, outline)| {
            (entries.iter()).map(move |entry| Now::of(entry, Some(outline)))
        });
        let spec = repo.resolve_revisions(&diff.revisions).expect("resolves");
        let basis = Basis {
            repo: &repo,
            snapshots: spec.snapshots(false),
            now: &now.collect::<Vec<_>>(),
        };
        let others = comments.map_or_else(Others::default, |of| Others::of(of, None));
        Settled::read(
            &basis,
            grouping.summary().map(|summary| &**summary),
            &others,
        )
    }

    fn sheet_of(
        &self,
        grouping: &Grouping,
        comments: Option<&Comments>,
        checks: &[Check],
    ) -> Sheet {
        grouping.sheet(&Around {
            settled: Some(&self.settled(grouping, comments)),
            checks,
            comments,
            others: comments.map(|of| Others::of(of, None)).as_ref(),
            uncommitted: true,
            ..Around::default()
        })
    }

    /// With one check that passed.
    pub(super) fn sheet(&self, grouping: &Grouping) -> Sheet {
        self.sheet_of(grouping, None, &[passed("lint")])
    }

    /// The one decision there is.
    fn only(&self, grouping: &Grouping) -> Decision {
        let [only] = self.sheet(grouping).decisions.try_into().expect("one");
        only
    }

    fn keep(
        &self,
        grouping: &mut Grouping,
        deciding: &Deciding,
        comments: Option<&mut Comments>,
    ) -> Then {
        let done = deciding.keep(&self.repo(), &self.diff());
        grouping.decided(done, comments)
    }

    pub(super) fn accept(&self, grouping: &mut Grouping, decision: &Decision) {
        let deciding = grouping.accept(decision).expect("to keep");
        let then = self.keep(grouping, &deciding, None);
        assert_eq!(then.effects, [Effect::Redraw]);
        assert!(then.next.is_none());
    }

    /// What's kept, as a viewer that opens shows it.
    pub(super) fn opens(&self) -> Grouping {
        let mut grouping = Grouping::default();
        self.show_summary(&mut grouping);
        let subject = self.subject();
        let marks = subject.kept_marks().expect("reads");
        grouping.show_marks(subject, marks);
        grouping
    }
}

pub(super) fn stakes(sheet: &Sheet) -> Vec<&str> {
    let decisions = sheet.decisions.iter();
    decisions.map(|decision| decision.stake.as_str()).collect()
}

fn states(sheet: &Sheet) -> Vec<(&str, State)> {
    let decisions = sheet.decisions.iter();
    decisions
        .map(|decision| (decision.stake.as_str(), decision.state.clone()))
        .collect()
}

/// All that's said of a decision is read, with whose it is and where its
/// code is.
#[test]
fn a_decision_is_read() {
    let f = Fixture::new();
    let mut grouping = Grouping::default();
    let proof = r#"{"path":"src/sum.rs","side":"old","lines":"1-3","note":"It wrapped"},{"path":"src/sum.rs","lines":[4,6]}"#;
    let said = f.reads(
        &mut grouping,
        1,
        &[SAYS, &with_proof("customer data", proof), DONE],
    );
    assert_eq!(said[0], Effect::Say(READ_IT.to_owned()));
    let sheet = f.sheet(&grouping);
    assert_eq!(
        (sheet.sentence.as_deref(), sheet.more.as_deref()),
        (
            Some("Adding two large numbers says when they don't fit."),
            Some("It wrapped.")
        )
    );
    assert!(!sheet.partial && sheet.notes.is_empty());
    let [one] = &sheet.decisions[..] else {
        panic!("{sheet:?}");
    };
    assert_eq!(
        (one.stake.as_str(), one.says.as_str(), one.wrong.as_deref()),
        ("customer data", "Of customer data.", Some("It wraps."))
    );
    assert_eq!((one.needs, &one.state), (Needs::Fix, &State::Open));
    assert_eq!((one.agent.as_str(), one.changed), ("claude", false));
    let at: Vec<_> = (one.proof.iter())
        .map(|of| (of.side, of.lines.clone(), of.note.as_deref()))
        .collect();
    let expected = [
        (Side::Old, 0..3, Some("It wrapped")),
        (Side::New, 3..6, None),
    ];
    assert_eq!(at, expected);
    let by = sheet.by.expect("an agent's");
    assert_eq!(
        (by.agent.as_str(), by.mark.as_deref()),
        ("claude", Some("read-only"))
    );
    // In its prompt, and opened too: none more.
    assert_eq!(sheet.read.expect("known").words(), "1 file in the prompt");
}

/// Each thing shows as it's said, while the agent reads: never as ready,
/// and in the order it's said until it's done, then the most at stake
/// first.
#[test]
fn whats_said_shows_as_it_comes() {
    let f = Fixture::new();
    let mut grouping = Grouping::default();
    let ask = f.summarize(&mut grouping, 1);
    assert!(prompt_of(&ask).contains("say it as soon as you're sure of it"));
    grouping.said(1, claude());
    let checks = [passed("lint")];
    let now = |grouping: &Grouping| {
        grouping.sheet(&Around {
            checks: &checks,
            uncommitted: true,
            ..Around::default()
        })
    };
    assert_eq!(grouping.heard(1, "I'll read it.\n"), []);
    assert_eq!(grouping.heard(1, &SAYS[..20]), []);
    assert_eq!(
        grouping.heard(1, &format!("{}\n", &SAYS[20..])),
        [Effect::Redraw]
    );
    let sheet = now(&grouping);
    assert_eq!(
        sheet.sentence.as_deref(),
        Some("Adding two large numbers says when they don't fit.")
    );
    assert!(sheet.partial);
    assert_eq!(sheet.headline, Headline::NotRead, "none raised yet");

    let raised = format!("{}\nNow the rest.\n", raises("API", "8-10"));
    assert_eq!(grouping.heard(1, &raised), [Effect::Redraw]);
    assert_eq!(grouping.heard(1, &raised), [], "said again");
    let data = raises("customer data", "5");
    grouping.heard(1, &format!("{data}\n"));
    let sheet = now(&grouping);
    assert_eq!(stakes(&sheet), ["API", "customer data"]);
    assert_eq!(sheet.headline, Headline::Hold(2));
    assert!(sheet.partial);
    // What's kept from before doesn't take its place.
    f.show_summary(&mut grouping);
    assert_eq!(stakes(&now(&grouping)), ["API", "customer data"]);

    grouping.opened(1, vec!["src/sum.rs".to_owned()]);
    taken(&mut grouping, 1, &format!("{data}\n{DONE}"));
    let sheet = f.sheet(&grouping);
    assert_eq!(stakes(&sheet), ["customer data", "API"]);
    assert!(!sheet.partial);
}

fn quoted(text: &str) -> String {
    let mut out = String::new();
    json::string(&mut out, text);
    out
}

/// What Claude Code prints as it says `text`.
pub(super) fn says(text: &str) -> String {
    let text = quoted(text);
    format!(r#"{{"type":"assistant","message":{{"content":[{{"type":"text","text":{text}}}]}}}}"#)
}

/// And as it opens `file` of the working tree at `root`.
pub(super) fn opens(root: &Path, file: &str) -> String {
    let file = quoted(&root.join(file).display().to_string());
    format!(
        r#"{{"type":"assistant","message":{{"content":[{{"type":"tool_use","id":"a","name":"Read","input":{{"file_path":{file}}}}}]}}}}
{{"type":"user","message":{{"content":[{{"type":"tool_result","tool_use_id":"a"}}]}}}}"#
    )
}

impl Fixture {
    /// Has the real `dffy-agent`, built with the workspace, ask a stub of an
    /// agent all `asks` at once, with nothing of the user's. It answers each
    /// with what `events` print. Gives what `heard` made of each thing it
    /// said on the way, what's to take after the last, and the prompt that
    /// the last to start was sent.
    pub(super) fn through_the_plugin<T>(
        &self,
        grouping: &mut Grouping,
        asks: &[Ask],
        events: &[String],
        heard: impl Fn(&Grouping) -> T,
    ) -> (Vec<T>, Option<Taking>, String) {
        let exe = std::env::current_exe().expect("a test's program");
        let mut plugins = exe.ancestors().map(|dir| dir.join(agent::PROGRAM));
        let plugin = plugins.find(|path| path.is_file());
        let plugin = plugin.expect("dffy-agent isn't built: cargo build -p dffy-agent");
        let dir = tempfile::tempdir().expect("tempdir");
        let stub = dir.path().join("claude");
        let program = include_str!("../../../../tests/fixtures/stubs/claude.sh");
        fs::write(&stub, program).expect("write");
        fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).expect("chmod");
        let done = quoted(DONE);
        let done = format!(r#"{{"type":"result","is_error":false,"result":{done}}}"#);
        let events = events.join("\n");
        fs::write(
            dir.path().join("answer.jsonl"),
            format!("{events}\n{done}\n"),
        )
        .expect("write");

        let mut child = Command::new(plugin)
            .env_clear()
            .env("PATH", format!("{}:/usr/bin:/bin", dir.path().display()))
            .env("HOME", dir.path().join("home"))
            .env("STUB", dir.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("starts");
        let mut stdin = child.stdin.take().expect("piped");
        let root = self.0.path().canonicalize().expect("a directory");
        let cwd = quoted(&root.display().to_string());
        let client = r#"{"name":"dffy","version":"0"}"#;
        let start = format!(r#"{{"protocol":1,"client":{client}}}"#);
        let asked = asks.iter().map(|ask| {
            let sent = quoted(prompt_of(ask));
            let params = format!(r#"{{"agent":"claude","prompt":{sent},"cwd":{cwd}}}"#);
            ("ask", params)
        });
        let requests = std::iter::once(("initialize", start)).chain(asked);
        for (id, (method, params)) in requests.enumerate() {
            let request =
                format!(r#"{{"jsonrpc":"2.0","id":{id},"method":"{method}","params":{params}}}"#);
            writeln!(stdin, "{request}").expect("takes it");
        }
        let ask = |id: Option<&Value>| Some(&asks[id?.as_usize()?.checked_sub(1)?]);
        let mut shown = Vec::new();
        let mut taking = None;
        let mut left = asks.len();
        for line in BufReader::new(child.stdout.take().expect("piped")).lines() {
            let message = json::parse(line.expect("text").as_bytes()).expect("JSON");
            let of = |key: &str| message.get(key);
            if of("method").and_then(Value::as_str) == Some("said") {
                let params = of("params").expect("params");
                let words = params.get("text").and_then(Value::as_str);
                let ask = ask(params.get("request")).expect("one's");
                grouping.heard(ask.id, words.expect("words"));
                shown.push(heard(grouping));
            }
            let Some(ask) = ask(of("id")) else {
                continue;
            };
            let result = of("result").unwrap_or_else(|| panic!("{message:?}"));
            let read = result.get("read").and_then(Value::as_array).expect("known");
            let read = read.iter().filter_map(Value::as_str).map(str::to_owned);
            grouping.opened(ask.id, read.collect());
            let last = result.get("text").and_then(Value::as_str);
            taking = grouping.said(ask.id, answered(last.expect("an answer"))).0;
            left -= 1;
            if left == 0 {
                break;
            }
        }
        drop(stdin);
        child.wait().expect("ends");
        let sent = fs::read_to_string(dir.path().join("stdin")).expect("sent");
        (shown, taking, sent)
    }
}

/// The same through the plugin: what an agent says on the way comes as it
/// says it, its last words twice, and the files it opened.
#[test]
fn whats_said_comes_through_the_plugin() {
    let f = Fixture::new();
    let root = f.0.path().canonicalize().expect("a directory");
    let events = [
        says(&format!("I'll look.\n{SAYS}")),
        opens(&root, "src/sum.rs"),
        says(&raises("API", "8-10")),
        says(DONE),
    ];
    let mut grouping = Grouping::default();
    let ask = f.summarize(&mut grouping, 1);
    grouping.said(1, claude());
    let [other] = grouping.take_asks().try_into().expect("the other read");
    let prompts = [&ask, &other].map(|ask| prompt_of(ask).to_owned());
    assert!(prompts[0].starts_with(&prompts[1]), "the same files");
    let heard = |grouping: &Grouping| stakes(&f.sheet(grouping)).join(" ");
    let asks = [ask, other];
    let (shown, taking, sent) = f.through_the_plugin(&mut grouping, &asks, &events, heard);
    assert!(prompts.contains(&sent), "as it is: {sent}");
    assert_eq!(shown.last().map(String::as_str), Some("API"), "{shown:?}");
    grouping.taken(1, taking.expect("an answer").take());
    let sheet = f.sheet(&grouping);
    assert_eq!(stakes(&sheet), ["API"]);
    assert_eq!(sheet.read.expect("known").words(), "1 file in the prompt");
    assert!(!sheet.partial && sheet.notes.is_empty(), "{sheet:?}");
}

/// What an agent takes back isn't there any more.
#[test]
fn a_decision_taken_back_is_gone() {
    let f = Fixture::new();
    let mut grouping = Grouping::default();
    let drop = r#"{"drop":"Customer Data"}"#;
    let (data, api) = (raises("customer data", "5"), raises("API", "8-10"));
    f.reads(&mut grouping, 1, &[SAYS, &data, &api, drop, DONE]);
    assert_eq!(stakes(&f.sheet(&grouping)), ["API"]);
}

/// However an agent writes its objects: in a fence, among words, in one
/// list or one object, over lines, with curly quotes, or with one that
/// broke off before them.
#[test]
fn whats_said_is_found_however_its_written() {
    let one = raises("API", "8-10");
    let inner = &one[r#"{"decision":"#.len()..one.len() - 1];
    let spread = one.replace("\":", "\":\n  ").replace(",\"", ",\n  \"");
    let curly = SAYS.replace('"', "”").replacen('”', "“", 1);
    let odd = one
        .replace(r#""lines":"8-10""#, r#""lines":8"#)
        .replace(r#""side":"new""#, r#""side":"After""#)
        .replace(r#""needs":"fix""#, r#""needs":"Fix""#);
    for said in [
        format!("```json\n{SAYS}\n{one}\n```\n{DONE}"),
        format!("- {SAYS} and {{braces}} `fn f() {{ \"x\" }}`\n- {one}. {DONE}"),
        format!("[{SAYS},\n{one},\n{DONE}]"),
        format!("{SAYS}\n{{\"decisions\":[{inner}]}}"),
        format!("{{\"summary\":\"Adding.\",\"decisions\":[{inner}]}}"),
        format!("{SAYS}\n{inner}\n{DONE}"),
        format!("{SAYS}\n{spread}\n{DONE}"),
        format!("{curly}\n{one}\n{DONE}"),
        format!("{{\"decision\":{{\"stake\":\"da\n{SAYS}\n{one}\n{DONE}"),
        format!("{SAYS}\n{odd}\n{DONE}"),
        format!(
            "{SAYS}\n{}\n{DONE}",
            one.replace("src/sum.rs", "./src/sum.rs")
        ),
        format!(
            "{SAYS}\n{}\n{DONE}",
            one.replace("src/sum.rs", "/tmp/x/src/sum.rs")
        ),
    ] {
        let f = Fixture::new();
        let mut grouping = Grouping::default();
        f.reads(&mut grouping, 1, &[&said]);
        let sheet = f.sheet(&grouping);
        assert_eq!(stakes(&sheet), ["API"], "{said}");
        assert_eq!(sheet.decisions[0].needs, Needs::Fix, "{said}");
        let sentence = sheet.sentence.unwrap_or_default();
        assert!(sentence.starts_with("Adding"), "{said}");
    }
}

/// Proof that isn't in its file isn't shown, and a decision that no line of
/// the change proves isn't taken: it's counted, and the change isn't said
/// to be ready. Code that the change leaves alone proves something only
/// beside some that it changes.
#[test]
fn a_decision_needs_lines_of_the_change() {
    let f = Fixture::new();
    let far = "// Far from it.\n".repeat(20);
    let [old, new] = SUM.map(|text| format!("{text}{far}"));
    f.write(&old);
    fs::write(f.0.path().join("src/other.rs"), "fn other() {}\n").expect("write");
    git(f.0.path(), &["add", "."]);
    git(f.0.path(), &["commit", "-qm", "feat: far"]);
    f.write(&new);
    let at = |path: &str, lines: &str| format!(r#"{{"path":"{path}","lines":"{lines}"}}"#);
    let (here, beyond) = (at("src/sum.rs", "5"), at("src/sum.rs", "28"));
    let (other, nowhere) = (at("src/other.rs", "1"), at("src/sum.rs", "99"));
    let outside = at("../../etc/passwd", "1");
    let mut grouping = Grouping::default();
    let lines = [
        SAYS.to_owned(),
        with_proof("one", &format!("{other},{beyond},{nowhere},{here},{here}")),
        with_proof("two", &other),
        with_proof("three", &beyond),
        with_proof("four", &format!("{nowhere},{outside}")),
        with_proof("five", ""),
        with_proof("six", &here.replace("\"5\"", "\"9-4\"")),
        r#"{"decision":{"stake":"seven"}}"#.to_owned(),
        DONE.to_owned(),
    ];
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    f.reads(&mut grouping, 1, &lines);
    let only = f.only(&grouping);
    let shown: Vec<_> = (only.proof.iter())
        .map(|of| (of.path.to_string(), of.lines.start + 1))
        .collect();
    let sum = || "src/sum.rs".to_owned();
    assert_eq!(only.stake, "one");
    assert_eq!(
        shown,
        [(sum(), 5), (sum(), 5), ("src/other.rs".to_owned(), 1)]
    );
    let sheet = f.sheet(&grouping);
    assert_eq!(
        sheet.notes,
        [
            "1 decision with a part missing",
            "5 decisions with no line of the change to show",
            "4 proofs on no line of the files",
        ]
    );
    f.accept(&mut grouping, &only);
    assert_eq!(
        f.sheet(&grouping).headline,
        Headline::YourCall("6 decisions it raised can't be shown".to_owned())
    );
}

/// At most seven are taken, what's at stake in two words, and only so much
/// of the rest.
#[test]
fn only_so_much_is_taken() {
    let f = Fixture::new();
    let mut grouping = Grouping::default();
    let many = "é".repeat(5000);
    let mut lines: Vec<String> = (1..=9)
        .map(|i| {
            with_proof(
                &format!("stake{i} of it"),
                r#"{"path":"src/sum.rs","lines":"1-9999"}"#,
            )
        })
        .collect();
    lines[0] = lines[0]
        .replace("It wraps.", &many)
        .replace("Is it meant?", &many);
    lines.push(SAYS.replace("It wrapped.", &many));
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    f.reads(&mut grouping, 1, &lines);
    let sheet = f.sheet(&grouping);
    assert_eq!(sheet.decisions.len(), 7);
    assert_eq!(sheet.decisions[0].stake, "stake1 of");
    let wrong = sheet.decisions[0].wrong.clone().unwrap_or_default();
    assert!(wrong.chars().count() < 450, "{wrong}");
    assert_eq!(sheet.decisions[0].proof[0].lines, 0..10);
    assert!(sheet.more.unwrap_or_default().chars().count() < 1100);
    assert_eq!(sheet.notes, ["2 decisions past the first 7"]);
}

/// With nothing left to decide, every file read and the checks passed, the
/// change is ready.
#[test]
fn ready_takes_everything() {
    let f = Fixture::new();
    let mut grouping = Grouping::default();
    f.reads(&mut grouping, 1, &[SAYS, DONE]);
    let sheet = f.sheet(&grouping);
    assert_eq!(sheet.headline, Headline::Ready);
    assert_eq!((sheet.left, sheet.next), (0, Next::Commit));
}

/// It's held while something is left, whatever else there is.
#[test]
fn whats_left_holds_a_change() {
    let f = Fixture::new();
    let mut grouping = Grouping::default();
    let (data, api) = (raises("customer data", "5"), raises("API", "8-10"));
    f.reads(&mut grouping, 1, &[SAYS, &data, &api, DONE]);
    let sheet = f.sheet_of(&grouping, None, &[]);
    assert_eq!(sheet.headline, Headline::Hold(2));
    assert_eq!((sheet.left, sheet.next), (2, Next::Decide));
    f.accept(&mut grouping, &sheet.decisions[0]);
    let sheet = f.sheet_of(&grouping, None, &[]);
    assert_eq!(sheet.headline, Headline::Hold(1));
    // What's decided goes below what's left.
    assert_eq!(
        states(&sheet),
        [("API", State::Open), ("customer data", State::Accepted)]
    );
}

/// A check that fails goes before anything else. One of code that changed
/// since says nothing.
#[test]
fn a_failing_check_goes_first() {
    let f = Fixture::new();
    let mut grouping = Grouping::default();
    f.reads(&mut grouping, 1, &[SAYS, &raises("API", "8-10"), DONE]);
    let headline = |checks: &[Check]| f.sheet_of(&grouping, None, checks).headline;
    let fails = |name| check(name, failed(), false);
    let failing = |words: &str| Headline::Failing(words.to_owned());
    assert_eq!(
        headline(&[passed("fmt"), fails("lint")]),
        failing("lint failed")
    );
    assert_eq!(
        headline(&[fails("a"), fails("b"), fails("c"), fails("d")]),
        failing("a, b, c and 1 more failed")
    );
    assert_eq!(
        headline(&[check("lint", failed(), true)]),
        Headline::Hold(1)
    );
}

/// With nothing left it's the user's call for each thing that keeps it from
/// being ready, which is said.
#[test]
fn your_call_says_why() {
    let f = Fixture::new();
    let mut grouping = Grouping::default();
    f.reads(&mut grouping, 1, &[SAYS, DONE]);
    let call = |why: &str| Headline::YourCall(why.to_owned());
    for (checks, why) in [
        (vec![], "no CI ran on this"),
        (
            vec![passed("a"), check("b", Came::NotRun, false)],
            "b didn't run",
        ),
        (
            vec![passed("a"), check("b", Came::Running, false)],
            "b didn't end yet",
        ),
        (
            vec![passed("a"), check("b", Came::Unknown, false)],
            "b can't be read",
        ),
        (
            vec![passed("a"), check("b", Came::Passed, true)],
            "b didn't run since the code changed",
        ),
    ] {
        assert_eq!(f.sheet_of(&grouping, None, &checks).headline, call(why));
    }
    let unsettled = grouping.sheet(&Around {
        checks: &[passed("a")],
        ..Around::default()
    });
    let why = "whether the code changed since isn't known yet";
    assert_eq!(unsettled.headline, call(why));

    // What changed since, and what it didn't read, as that isn't sent.
    let long = format!("const A: &str = \"{}\";\n", "y".repeat(2100));
    f.changes("vendor/a.rs", b"", long.as_bytes());
    let sheet = f.sheet(&grouping);
    assert_eq!(
        (sheet.headline, sheet.since),
        (call("1 file changed since"), Some(1))
    );
    f.reads(&mut grouping, 2, &[SAYS, DONE]);
    let sheet = f.sheet(&grouping);
    assert_eq!(sheet.headline, call("dffy didn't see claude open 1 file"));
    assert_eq!(*sheet.unread, ["vendor/a.rs"]);
    // That isn't known of every agent.
    f.summarize(&mut grouping, 3);
    grouping.said(3, claude());
    taken(&mut grouping, 3, &format!("{SAYS}\n{DONE}"));
    let sheet = f.sheet(&grouping);
    assert_eq!(
        (sheet.headline, sheet.read),
        (call("dffy can't see which files claude opens"), None)
    );
}

/// What's to decide isn't known when no agent said, whatever the checks say,
/// and dffy raises nothing itself.
#[test]
fn nothing_is_known_unread() {
    let f = Fixture::new();
    let mut grouping = Grouping::default();
    grouping.turn_to(f.subject());
    let sheet = f.sheet(&grouping);
    assert_eq!((&sheet.headline, sheet.left), (&Headline::NotRead, 0));
    assert!(sheet.decisions.is_empty() && sheet.by.is_none() && sheet.sentence.is_none());
    assert_eq!(sheet.since, None);
    let failing = f.sheet_of(&grouping, None, &[check("lint", failed(), false)]);
    assert_eq!(
        failing.headline,
        Headline::Failing("lint failed".to_owned())
    );
    // Nor when one said nothing of it.
    f.reads(&mut grouping, 1, &[SAYS]);
    let sheet = f.sheet(&grouping);
    assert_eq!(sheet.headline, Headline::NotRead);
    assert!(sheet.partial && sheet.notes.is_empty());
}

/// The checks on a review's host are what makes a change ready. One that
/// has nothing to say isn't one, those of another commit are of other code,
/// those that can't be read keep a change from being ready, and with none
/// it's the user's call.
#[test]
fn a_hosts_checks_count() {
    let all: Vec<HostCheck> = [
        ("build", CheckState::Passed),
        ("docs", CheckState::Skipped),
        ("test", CheckState::Failed),
        ("slow", CheckState::Cancelled),
        ("e2e", CheckState::Running),
    ]
    .into_iter()
    .map(|(name, state)| HostCheck {
        name: name.to_owned(),
        state,
        required: false,
        reason: (state == CheckState::Failed).then(|| "2 tests".to_owned()),
        url: None,
    })
    .collect();
    let says = |standing, checks| {
        Check::of_host(&HostSays {
            standing,
            words: String::new(),
            checks,
            merge: None,
        })
    };
    let why = Came::Failed("failed: 2 tests".to_owned());
    assert_eq!(
        says(Standing::Failed, &all),
        [
            passed("build"),
            check("test", why, false),
            check("slow", Came::NotRun, false),
            check("e2e", Came::Running, false),
        ]
    );
    let f = Fixture::new();
    let mut grouping = Grouping::default();
    f.reads(&mut grouping, 1, &[SAYS, DONE]);
    let headline = |standing, checks| {
        let checks = says(standing, checks);
        f.sheet_of(&grouping, None, &checks).headline
    };
    let call = |why: &str| Headline::YourCall(why.to_owned());
    assert_eq!(headline(Standing::Passed, &all[..2]), Headline::Ready);
    assert_eq!(
        headline(Standing::Failed, &all),
        Headline::Failing("test failed".to_owned())
    );
    assert_eq!(
        headline(Standing::OtherCommit, &all[..3]),
        call("build, test didn't run since the code changed")
    );
    let unread = call("some of the review's checks can't be read");
    assert_eq!(headline(Standing::Unread, &all[..1]), unread);
    assert_eq!(headline(Standing::Asking, &[]), unread);
    assert_eq!(headline(Standing::None, &[]), call("no CI ran on this"));
}

/// What's kept comes back, and counts only as this user's dffy's own: what
/// came with a copy of a repository shows, and nothing in it is decided.
#[test]
fn what_came_with_a_repository_isnt_believed() {
    let f = Fixture::new();
    let mut grouping = Grouping::default();
    f.reads(&mut grouping, 1, &[SAYS, &raises("API", "8-10"), DONE]);
    let only = f.only(&grouping);
    f.accept(&mut grouping, &only);
    let again = f.opens();
    assert_eq!(f.sheet(&again), f.sheet(&grouping));
    assert_eq!(f.sheet(&again).headline, Headline::Ready);

    let copy = tempfile::tempdir().expect("tempdir");
    let status = Command::new("cp")
        .arg("-R")
        .args([f.0.path().join("."), copy.path().to_owned()])
        .status();
    assert!(status.expect("cp runs").success());
    let copy = Fixture(copy);
    let mut theirs = copy.opens();
    let sheet = copy.sheet(&theirs);
    assert_eq!(states(&sheet), [("API", State::Open)]);
    // Nor is what's beside it, once the user decides something.
    let only = copy.only(&theirs);
    copy.accept(&mut theirs, &only);
    let why = "nothing shows that your dffy got this answer";
    assert_eq!(
        copy.sheet(&theirs).headline,
        Headline::YourCall(why.to_owned())
    );
}

/// Deciding again and again leaves what else dffy keeps as its own.
#[test]
fn deciding_often_keeps_the_rest() {
    let f = Fixture::new();
    let mut grouping = Grouping::default();
    f.reads(&mut grouping, 1, &[SAYS, &raises("API", "8-10"), DONE]);
    for _ in 0..201 {
        let only = f.only(&grouping);
        let deciding = grouping.accept(&only).expect("to keep");
        f.keep(&mut grouping, &deciding, None);
    }
    let again = f.opens();
    assert_eq!(f.sheet(&again).headline, Headline::Ready);
}

/// The key that accepts one takes that back, and only one is being kept at
/// a time.
#[test]
fn accepting_is_undone() {
    let f = Fixture::new();
    let mut grouping = Grouping::default();
    let (data, api) = (raises("customer data", "5"), raises("API", "8-10"));
    f.reads(&mut grouping, 1, &[SAYS, &data, &api, DONE]);
    let [first, second] = f.sheet(&grouping).decisions.try_into().expect("two");
    let keeping = grouping.accept(&first).expect("to keep");
    assert_eq!(grouping.accept(&second), None, "one is being kept");
    let sheet = f.sheet(&grouping);
    assert_eq!(sheet.left, 0, "it shows at once");
    let then = f.keep(&mut grouping, &keeping, None);
    let next = then.next.expect("the other");
    f.keep(&mut grouping, &next, None);
    assert_eq!(f.sheet(&f.opens()).left, 0);
    let accepted = f.sheet(&grouping).decisions[0].clone();
    assert_eq!(accepted.state, State::Accepted);
    f.accept(&mut grouping, &accepted);
    assert_eq!(f.sheet(&f.opens()).left, 1);
    assert_eq!(grouping.accept(&second).into_iter().count(), 1);
    assert_eq!(grouping.take_deciding().len(), 1, "for a viewer that ends");
}

/// A decision goes where its code goes. One whose code changed comes back,
/// and is decided once more as the code is again what it was.
#[test]
fn a_decision_comes_back_with_its_code() {
    let f = Fixture::new();
    let mut grouping = Grouping::default();
    f.reads(&mut grouping, 1, &[SAYS, &raises("API", "5"), DONE]);
    let only = f.only(&grouping);
    f.accept(&mut grouping, &only);
    // Elsewhere in the file, and in its own definition.
    f.write(&format!(
        "//! Sums.\n\n{}",
        SUM[1].replace("past the largest", "past it")
    ));
    let only = f.only(&grouping);
    assert_eq!((&only.state, only.changed), (&State::Accepted, false));
    assert_eq!(only.proof[0].lines, 6..7);

    f.write(&SUM[1].replace("x.checked_add(y)", "y.checked_add(x)"));
    let only = f.only(&grouping);
    assert_eq!((&only.state, only.changed), (&State::Open, true));
    assert_eq!(only.proof[0].lines, 4..5);
    let sheet = f.sheet(&grouping);
    assert_eq!(
        (&sheet.headline, sheet.since),
        (&Headline::Hold(1), Some(1))
    );
    f.accept(&mut grouping, &only);
    assert_eq!(f.only(&grouping).state, State::Accepted, "as it is now");
    f.write(SUM[1]);
    assert_eq!(f.only(&grouping).state, State::Open);
}

/// One whose code is gone from the change is no longer to decide, and
/// holds nothing back: it's listed apart, with what it said and where its
/// code was. So is one of an earlier read that a read after drops as its
/// code is gone, in the next viewer too.
#[test]
fn a_decision_goes_with_its_code() {
    let f = Fixture::new();
    let mut grouping = Grouping::default();
    f.reads(&mut grouping, 1, &[SAYS, &raises("API", "5"), DONE]);
    f.write("pub fn twice(x: u32) -> u32 {\n    x * 2\n}\n");
    let gone = |sheet: &Sheet| -> Vec<(String, String)> {
        let gone = sheet.gone.iter().map(|of| {
            let proof = &of.proof[0];
            let at = format!("{}:{}", proof.path, proof.lines.start + 1);
            (of.stake.clone(), at)
        });
        gone.collect()
    };
    let sheet = f.sheet(&grouping);
    assert_eq!(stakes(&sheet), [""; 0]);
    assert_eq!(
        gone(&sheet),
        [("API".to_owned(), "src/sum.rs:5".to_owned())]
    );
    assert!(sheet.notes.is_empty(), "{:?}", sheet.notes);
    let why = "1 file changed since";
    assert_eq!(sheet.headline, Headline::YourCall(why.to_owned()));
    f.reads(&mut grouping, 2, &[SAYS, DONE]);
    for grouping in [&grouping, &f.opens()] {
        let sheet = f.sheet(grouping);
        assert_eq!((stakes(&sheet), sheet.left), (vec![], 0));
        assert_eq!(
            gone(&sheet),
            [("API".to_owned(), "src/sum.rs:5".to_owned())]
        );
        assert!(sheet.notes.is_empty(), "{:?}", sheet.notes);
    }
    f.write(SUM[0]);
    assert_eq!(stakes(&f.sheet(&grouping)), [""; 0], "no change at all");
}

/// Of those that no longer apply, one with the title of one listed before
/// it, whatever its case and spaces, or at all the places of one, isn't
/// listed again; the newest is listed.
#[test]
fn what_no_longer_applies_is_listed_once() {
    let f = Fixture::new();
    let mut grouping = Grouping::default();
    let decision = |stake: &str, says: &str, lines: &str| {
        let proof = format!(r#"{{"path":"src/sum.rs","side":"new","lines":"{lines}"}}"#);
        format!(
            r#"{{"decision":{{"stake":"{stake}","says":"{says}","wrong":"It wraps.","needs":"fix","proof":[{proof}]}}}}"#
        )
    };
    let lines = [
        decision("API", "Sums wrap past the largest.", "5"),
        decision("api", "Sums  wrap past\tthe LARGEST.", "4"),
        decision("Cost", "Every sum is checked.", "5"),
        decision("Speed", "Every sum is checked twice.", "4-5"),
    ];
    let lines: Vec<&str> = std::iter::once(SAYS)
        .chain(lines.iter().map(String::as_str))
        .chain([DONE])
        .collect();
    f.reads(&mut grouping, 1, &lines);
    assert_eq!(stakes(&f.sheet(&grouping)), ["API", "api", "Cost", "Speed"]);
    f.write("pub fn twice(x: u32) -> u32 {\n    x * 2\n}\n");
    let sheet = f.sheet(&grouping);
    assert_eq!(stakes(&sheet), [""; 0]);
    let gone: Vec<(&str, &str)> = (sheet.gone.iter())
        .map(|of| (of.stake.as_str(), of.says.as_str()))
        .collect();
    assert_eq!(
        gone,
        [
            ("API", "Sums wrap past the largest."),
            ("Speed", "Every sum is checked twice.")
        ]
    );

    // Raised again by a later run, on other code that's gone too: the
    // later one is what's listed.
    let (f, mut grouping) = (Fixture::new(), Grouping::default());
    f.reads(&mut grouping, 2, &[SAYS, &raises("Cost", "5"), DONE]);
    f.write("pub fn checked_twice(x: u32) -> Option<u32> {\n    x.checked_mul(2)\n}\n");
    f.reads(&mut grouping, 3, &[SAYS, &raises("Cost", "2"), DONE]);
    let starts = |of: &Vec<Decision>| -> Vec<usize> {
        of.iter().map(|of| of.proof[0].lines.start).collect()
    };
    let sheet = f.sheet(&grouping);
    assert_eq!(
        (starts(&sheet.decisions), starts(&sheet.gone)),
        (vec![1], vec![4])
    );
    f.write("pub fn twice(x: u32) -> u32 {\n    x * 2\n}\n");
    assert_eq!(starts(&f.sheet(&grouping).gone), [1]);
}

/// A decision to fix becomes a thread of the agent's at its code, kept
/// local, to hand over: one, whatever runs after.
#[test]
fn a_decision_to_fix_becomes_a_thread() {
    let f = Fixture::new();
    let mut comments = f.comments();
    let mut grouping = Grouping::default();
    let proof = r#"{"path":"src/sum.rs","lines":"5","note":"Here"},{"path":"src/sum.rs","side":"old","lines":"1-2","note":"As it was"}"#;
    let raised = with_proof("API", proof);
    f.reads(&mut grouping, 1, &[SAYS, &raised, DONE]);
    let only = f.only(&grouping);
    let deciding = grouping.fix(&only, "", Some(&comments)).expect("may");
    let deciding = deciding.expect("to keep");
    let twice = grouping.fix(&only, "", Some(&comments)).err();
    assert_eq!(twice.as_deref(), Some("its thread is being started"));
    let then = f.keep(&mut grouping, &deciding, Some(&mut comments));
    assert_eq!(
        then.effects,
        [Effect::Changed(vec!["src/sum.rs".into()]), Effect::Redraw]
    );
    let file = super::super::super::read(comments.file()).expect("reads");
    let [thread, _] = &file.comments[..] else {
        panic!("{file:?}");
    };
    let root = thread.id.clone();
    assert_eq!(
        thread.text,
        "Of API.\n\nIf it goes in as is: It wraps.\n\nHere\n\nSee also src/sum.rs:1-2, as it was: As it was"
    );
    assert_eq!(
        (
            thread.author.as_str(),
            thread.label.as_deref(),
            thread.local_only,
            thread.branch.as_deref(),
            thread.purpose,
            thread.range(),
        ),
        (
            "claude",
            Some("read-only"),
            true,
            Some("main"),
            Some(super::super::super::Purpose::Fix),
            Some((super::super::super::Side::New, 4..5)),
        )
    );
    assert_eq!(file.drafts().count(), 0, "never posted");

    let checks = [passed("lint")];
    let sheet =
        |grouping: &Grouping, comments: &Comments| f.sheet_of(grouping, Some(comments), &checks);
    for grouping in [&grouping, &f.opens()] {
        let sheet = sheet(grouping, &comments);
        assert_eq!(states(&sheet), [("API", State::Fixing(root.clone(), None))]);
        let why = "1 fix isn't in yet";
        assert_eq!(sheet.headline, Headline::YourCall(why.to_owned()));
        assert_eq!(sheet.next, Next::SendFixes(vec![root.clone()]));
    }
    // A run that says nothing of it doesn't resolve it.
    f.reads(&mut grouping, 2, &[SAYS, DONE]);
    let file = super::super::super::read(comments.file()).expect("reads");
    assert!(
        matches!(&file.comments[..], [thread, _] if !thread.resolved),
        "{file:?}"
    );
    f.reads(&mut grouping, 4, &[SAYS, &raised, DONE]);
    let again = sheet(&grouping, &comments);
    assert_eq!(states(&again), [("API", State::Fixing(root.clone(), None))]);

    // Resolved with its code as it was, it isn't in; without the thread, the
    // decision is left.
    let set = |resolved| Op::Set {
        target: Target::Id(root.clone()),
        change: Box::new(Change {
            resolved: Some(resolved),
            ..Change::default()
        }),
    };
    comments.apply(vec![set(true)]).expect("applies");
    let resolved = sheet(&grouping, &comments);
    let why = "1 fix isn't in yet";
    assert_eq!(resolved.headline, Headline::YourCall(why.to_owned()));
    assert_eq!(resolved.next, Next::Commit, "nothing to send");
    comments
        .apply(vec![Op::Rm(Target::Id(root.clone()))])
        .expect("applies");
    assert_eq!(sheet(&grouping, &comments).headline, Headline::Hold(1));
}

/// The thread to fix starts with what the agent said, under its name, and
/// what the user says to do is their reply in it: the prompt an agent fixes
/// it by has only that as `you:`, what it takes for the user's words, as
/// the agent's may be a stranger's. With nothing but spaces said, that they
/// want it fixed is.
#[test]
fn what_the_user_says_to_fix_is_theirs_alone() {
    use crate::review::model::At;
    use crate::review::prompt::{self, Definitions};
    for (words, yours) in [("  Keep it.\n", "Keep it."), (" \n", "Fix this.")] {
        let f = Fixture::new();
        let mut comments = f.comments();
        let mut grouping = Grouping::default();
        f.reads(&mut grouping, 1, &[SAYS, &raises("API", "5"), DONE]);
        let only = f.only(&grouping);
        let deciding = grouping.fix(&only, words, Some(&comments)).expect("may");
        f.keep(
            &mut grouping,
            &deciding.expect("to keep"),
            Some(&mut comments),
        );
        let file = super::super::super::read(comments.file()).expect("reads");
        let said: Vec<(&str, &str)> = (file.comments.iter())
            .map(|c| (c.author.as_str(), c.text.as_str()))
            .collect();
        let agents = ("claude", "Of API.\n\nIf it goes in as is: It wraps.");
        assert_eq!(said, [agents, ("", yours)]);
        assert!(file.comments.iter().all(|c| c.local_only), "never posted");
        let thread: Vec<&Comment> = file.comments.iter().collect();
        let says = prompt::Says::default();
        let made = prompt::thread(&thread, &At::Lost, None, Definitions::Parse, says);
        assert!(made.text.contains("\nclaude:\n  Of API."), "{}", made.text);
        let you = format!("\nyou:\n  {yours}\n\n");
        assert_eq!(made.text.matches("\nyou:").count(), 1, "{}", made.text);
        assert!(made.text.contains(&you), "{}", made.text);
    }
}

/// The author of a review is asked in a draft of the user's, in words for
/// them, and nobody is of any other change.
#[test]
fn a_question_for_the_author_is_a_draft() {
    let f = Fixture::new();
    let mut comments = f.comments();
    let mut grouping = Grouping::default();
    f.reads(&mut grouping, 1, &[SAYS, &raises("API", "5"), DONE]);
    let only = f.only(&grouping);
    let why = grouping
        .ask_author(&only, &only.asks(), Some(&comments))
        .err();
    assert_eq!(why.as_deref(), Some("only a review has an author to ask"));

    let subject = Subject {
        key: "review test 7".to_owned(),
        ..f.subject()
    };
    let reading = grouping.summarize(2, subject, None);
    let reading = reading.unwrap_or_else(|e| panic!("{e:?}"));
    grouping.ask(2, reading.prepare(&f.repo(), f.diff()));
    grouping.said(2, claude());
    grouping.opened(2, vec!["src/sum.rs".to_owned()]);
    let bare = raises("cost", "8").replace(r#""question":"Is it meant?","#, "");
    let text = format!("{SAYS}\n{}\n{bare}\n{DONE}", raises("API", "5"));
    taken(&mut grouping, 2, &text);
    let decisions = f.sheet(&grouping).decisions;
    for decision in &decisions {
        let asks = decision.asks();
        let deciding = (grouping.ask_author(decision, &asks, Some(&comments))).expect("may");
        f.keep(
            &mut grouping,
            &deciding.expect("to keep"),
            Some(&mut comments),
        );
    }
    let file = super::super::super::read(comments.file()).expect("reads");
    let drafts: Vec<&Comment> = file.drafts().collect();
    let texts: Vec<&str> = drafts.iter().map(|c| c.text.as_str()).collect();
    // In the order they were raised, as they do as much harm.
    assert_eq!(
        texts,
        [
            "Is it meant?",
            "Of cost. Is that meant? If it isn't: It wraps."
        ]
    );
    let sheet = f.sheet_of(&grouping, Some(&comments), &[passed("lint")]);
    assert_eq!(
        states(&sheet),
        [
            ("API", State::Asked(drafts[0].id.clone())),
            ("cost", State::Asked(drafts[1].id.clone()))
        ]
    );
    assert_eq!((sheet.left, sheet.next), (0, Next::PostReview));

    // Until they're answered, by somebody else, it isn't ready.
    let ids: Vec<String> = drafts.iter().map(|draft| draft.id.clone()).collect();
    let reply = |id: &String, author: &str| Op::Add {
        comment: Box::new(Comment {
            text: "Yes.".to_owned(),
            author: author.to_owned(),
            // An agent's here isn't on the host.
            reference: (author == "octocat").then(|| format!("github:{id}")),
            ..Comment::default()
        }),
        reply_to: Some(Target::Id(id.clone())),
    };
    for (op, headline) in [
        (
            reply(&ids[0], ""),
            Headline::YourCall("2 questions aren't answered yet".to_owned()),
        ),
        (
            reply(&ids[0], "claude"),
            Headline::YourCall("2 questions aren't answered yet".to_owned()),
        ),
        (
            reply(&ids[0], "octocat"),
            Headline::YourCall("1 question isn't answered yet".to_owned()),
        ),
        (reply(&ids[1], "octocat"), Headline::Ready),
    ] {
        comments.apply(vec![op]).expect("applies");
        let sheet = f.sheet_of(&grouping, Some(&comments), &[passed("lint")]);
        assert_eq!(sheet.headline, headline);
    }
}

/// What the author would be asked, of an agent that may have read what a
/// stranger wrote for it, tells nobody and has nothing done.
#[test]
fn a_question_for_the_author_is_inert() {
    for (question, asks) in [
        ("Is it meant to wrap?", "Is it meant to wrap?"),
        (
            r"/lgtm\n/merge @org/team",
            "About this: /lgtm /merge `@org/team`",
        ),
        (
            "See `x` in src/sum.rs, #12 and ![i](http://e/x).",
            "See 'x' in src/sum.rs, `#12` and `![i](http://e/x).`",
        ),
        ("Is `a @b c` so?", "Is 'a `@b` c' so?"),
        ("<img src=x> !12", "About this: `<img` `src=x>` `!12`"),
    ] {
        let f = Fixture::new();
        let mut grouping = Grouping::default();
        let raised = raises("API", "5").replace("Is it meant?", question);
        f.reads(&mut grouping, 1, &[SAYS, &raised, DONE]);
        assert_eq!(f.only(&grouping).asks(), asks);
    }
}

/// A thread is started at its code wherever that is by then, and at no
/// other code.
#[test]
fn a_thread_starts_at_the_code_that_was_shown() {
    let f = Fixture::new();
    let mut comments = f.comments();
    let mut grouping = Grouping::default();
    f.reads(&mut grouping, 1, &[SAYS, &raises("API", "5"), DONE]);
    let only = f.only(&grouping);
    let mut fix = |grouping: &mut Grouping, text: &str| {
        let deciding = grouping.fix(&only, "", Some(&comments)).expect("may");
        f.write(text);
        f.keep(grouping, &deciding.expect("to keep"), Some(&mut comments))
    };
    let other = SUM[1].replace("x.checked_add(y)", "x.checked_mul(y)");
    let then = fix(&mut grouping, &other);
    let why = "its code isn't as it was shown any more: look at it again";
    assert_eq!(then.effects, [Effect::Fail(why.to_owned()), Effect::Redraw]);
    fix(&mut grouping, &format!("//! Sums.\n\n{}", SUM[1]));
    let file = super::super::super::read(comments.file()).expect("reads");
    let side = super::super::super::Side::New;
    assert_eq!(file.comments[0].range(), Some((side, 6..7)));
    assert_eq!(file.comments.len(), 2, "one thread");
}

/// What the host of a review says keeps it from being ready.
#[test]
fn what_the_host_says_holds_a_change() {
    let f = Fixture::new();
    let mut grouping = Grouping::default();
    f.reads(&mut grouping, 1, &[SAYS, DONE]);
    let why = "can't be merged: it conflicts with main";
    let sheet = grouping.sheet(&Around {
        settled: Some(&f.settled(&grouping, None)),
        checks: &[passed("lint")],
        held: &[why.to_owned()],
        ..Around::default()
    });
    assert_eq!(sheet.headline, Headline::YourCall(why.to_owned()));
}

/// One raised again is the same one, with what the user did about it, when
/// the same is at stake and some of its code is. One raised of other code
/// isn't.
#[test]
fn a_rerun_keeps_whats_decided() {
    let f = Fixture::new();
    let mut grouping = Grouping::default();
    f.reads(&mut grouping, 1, &[SAYS, &raises("API", "4-5"), DONE]);
    let only = f.only(&grouping);
    f.accept(&mut grouping, &only);
    f.reads(&mut grouping, 2, &[SAYS, &raises("api", "5-6"), DONE]);
    let again = f.only(&grouping);
    assert_eq!((&again.id, &again.state), (&only.id, &State::Accepted));
    for (stake, lines, state) in [
        ("API", "4-5", State::Accepted),
        ("cost", "4-5", State::Open),
        ("API", "9", State::Open),
    ] {
        let f = Fixture::new();
        let mut grouping = Grouping::default();
        f.reads(&mut grouping, 1, &[SAYS, &raises("API", "4-5"), DONE]);
        let only = f.only(&grouping);
        f.accept(&mut grouping, &only);
        f.reads(&mut grouping, 2, &[SAYS, &raises(stake, lines), DONE]);
        assert_eq!(f.only(&f.opens()).state, state, "{stake} {lines}");
    }
}

/// A run that fails midway, or is stopped, keeps what it said and what's
/// known from before, and never says that a change is ready.
#[test]
fn a_run_cut_short_keeps_what_it_said() {
    let f = Fixture::new();
    let (data, api) = (raises("customer data", "5"), raises("API", "8-10"));
    for stopped in [false, true] {
        let mut grouping = Grouping::default();
        f.reads(&mut grouping, 1, &[SAYS, &api, DONE]);
        f.summarize(&mut grouping, 2);
        grouping.said(2, claude());
        let other = SAYS.replace("Adding", "Counting");
        grouping.heard(2, &format!("{other}\n{data}\n"));
        assert_eq!(stakes(&f.sheet(&grouping)), ["customer data", "API"]);
        let taking = if stopped {
            let (taking, effects) = grouping.stop();
            let said = Effect::Say("stopped asking claude".to_owned());
            let stopped = Effect::StopAgents(vec![2, twin(2)]);
            assert_eq!(effects, [stopped, said, Effect::Redraw]);
            let (id, taking) = taking.expect("something to take");
            assert_eq!(id, 2);
            taking
        } else {
            let failed = || Said::Answered(Err("claude failed".to_owned()));
            let (taking, _) = both_said(&mut grouping, 2, failed);
            taking.expect("something to take")
        };
        for id in [2, twin(2)] {
            let cancelled = grouping.said(id, Said::Answered(Err("cancelled".to_owned())));
            assert!(cancelled.0.is_none() && cancelled.1.is_empty());
        }
        assert!(grouping.busy(), "until it's taken");
        let effects = grouping.taken(2, taking.take());
        let failed = Effect::Fail("claude failed".to_owned());
        assert_eq!(effects.contains(&failed), !stopped, "{effects:?}");
        let state = grouping.summary_state();
        assert_eq!(
            state == super::State::Failed("claude failed"),
            !stopped,
            "{state:?}"
        );
        assert!(!grouping.busy());
        for grouping in [&grouping, &f.opens()] {
            let sheet = f.sheet(grouping);
            assert!(sheet.partial);
            // Of reads cut short, which raised it isn't said.
            assert_eq!(stakes(&sheet), ["customer data", "API"]);
            let sentence = sheet.sentence.unwrap_or_default();
            assert!(sentence.starts_with("Counting"), "{sentence}");
        }
        for decision in f.sheet(&grouping).decisions {
            f.accept(&mut grouping, &decision);
        }
        let why = if stopped {
            "claude didn't finish reading it"
        } else {
            "2 of 2 readers failed: claude failed"
        };
        assert_eq!(
            f.sheet(&grouping).headline,
            Headline::YourCall(why.to_owned())
        );
        fs::remove_dir_all(f.0.path().join(".git/dffy")).expect("rm");
    }
    // One that had said nothing leaves what there was.
    let mut grouping = Grouping::default();
    f.reads(&mut grouping, 1, &[SAYS, &api, DONE]);
    f.summarize(&mut grouping, 2);
    grouping.heard(2, "Reading.\n");
    assert!(grouping.stop().0.is_none());
    assert!(!f.sheet(&grouping).partial);
}
