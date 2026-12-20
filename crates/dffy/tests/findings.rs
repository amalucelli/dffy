//! `dffy findings` end to end: taking what a reviewer found, what's refused,
//! the same found again, and listing it.
#![expect(
    clippy::expect_used,
    reason = "fixture helpers fail the test at the step that broke"
)]

mod common;

use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Output, Stdio};

fn dffy(dir: &Path, args: &[&str], input: &str) -> Output {
    let mut child = common::dffy()
        .current_dir(dir)
        .args(args)
        .env("XDG_CONFIG_HOME", dir.join(".git/none"))
        .env("XDG_CACHE_HOME", dir.join(".git/cache"))
        .env("XDG_STATE_HOME", dir.join(".git/state"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn dffy");
    let mut stdin = child.stdin.take().expect("a pipe");
    // One that takes no input may be gone already.
    stdin.write_all(input.as_bytes()).ok();
    drop(stdin);
    child.wait_with_output().expect("dffy runs")
}

/// What it prints, having worked.
fn said(dir: &Path, args: &[&str], input: &str) -> String {
    let out = dffy(dir, args, input);
    let errors = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{args:?}: {errors}");
    String::from_utf8(out.stdout).expect("utf-8")
}

fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .current_dir(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .status()
        .expect("git runs")
        .success();
    assert!(ok, "git {args:?}");
}

const ORDERS: &str = "def place(order):\n    order.placed = True\n\n\ndef cancel(order):\n    order.placed = False\n";
const REFUNDED: &str = "def place(order):\n    order.placed = True\n\n\ndef cancel(order):\n    order.placed = False\n    refund(order)\n";

/// A shop whose cancelled orders are paid back, uncommitted.
fn shop() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    let d = dir.path();
    git(d, &["init", "-q", "-b", "main"]);
    std::fs::write(d.join("orders.py"), ORDERS).expect("write");
    std::fs::write(d.join("README.md"), "# shop\n").expect("write");
    git(d, &["add", "-A"]);
    git(d, &["commit", "-q", "-m", "shop"]);
    std::fs::write(d.join("orders.py"), REFUNDED).expect("write");
    dir
}

const TWICE: &str = r#"{"path":"orders.py","side":"new","start":5,"end":7,"check":"wrong","says":"An order cancelled twice is paid back twice.","because":"The shop loses the money.","harm":"loses","known":"ran"}"#;
const UNTESTED: &str = r#"{"path":"orders.py","start":7,"check":"untested","says":"No test cancels an order.","because":"A broken refund goes out.","known":"traced"}"#;

/// What's found is listed, the worst first, as JSON as it can be given
/// again, and each is a thread kept to this machine.
#[test]
fn findings_are_taken_and_listed() {
    let dir = shop();
    let d = dir.path();
    assert_eq!(
        said(d, &["findings"], ""),
        "there are no findings in these changes\n"
    );
    let lines = format!("{UNTESTED}\n{TWICE}\n");
    let apply = ["findings", "apply", "--as", "claude"];
    assert_eq!(said(d, &apply, &lines), "2 findings added\n");
    let shown = said(d, &["--color=never", "findings"], "");
    insta::assert_snapshot!(shown, @r"
    wrong  orders.py:5-7  claude ran it, just now
      An order cancelled twice is paid back twice.
      The shop loses the money.

    untested  orders.py:7  claude traced it, just now
      No test cancels an order.
      A broken refund goes out.
    ");
    let json = said(d, &["findings", "--json"], "");
    assert!(json.starts_with(&format!("[{TWICE},")), "{json}");
    assert_eq!(said(d, &apply, &json), "no new findings, 2 there already\n");
    assert_eq!(said(d, &["findings", "--json"], ""), json);

    let comments = said(d, &["comments", "--json"], "");
    assert_eq!(comments.matches(r#""local_only":true"#).count(), 2);
    assert!(
        comments.contains(r#""finding":{"check":"wrong","harm":"loses","known":"ran"}"#),
        "{comments}"
    );
}

/// One found by another is the same one, named by both, wherever its lines
/// are by then; another check's on those lines is another. One resolved
/// stays so until its code changes.
#[test]
fn the_same_found_again_is_one() {
    let dir = shop();
    let d = dir.path();
    said(d, &["findings", "apply", "--as", "claude"], TWICE);
    std::fs::write(d.join("orders.py"), format!("import bank\n\n{REFUNDED}")).expect("write");
    let near = TWICE
        .replace(r#""start":5,"end":7"#, r#""start":9"#)
        .replace("ran", "suspects");
    let codex = ["findings", "apply", "--as", "codex"];
    assert_eq!(said(d, &codex, &near), "no new findings, 1 there already\n");
    let comments = said(d, &["comments", "--json"], "");
    assert!(
        comments.contains(r#""known":"ran","also":["codex"]"#),
        "{comments}"
    );
    let unsafe_too = near.replace("wrong", "unsafe");
    assert_eq!(said(d, &codex, &unsafe_too), "1 finding added\n");

    let (_, id) = comments.split_once(r#""id":""#).expect("an id");
    let (id, _) = id.split_once('"').expect("its end");
    let resolve = format!(r#"[{{"op":"set","id":"{id}","fields":{{"resolved":true}}}}]"#);
    said(d, &["comments", "apply"], &resolve);
    assert_eq!(
        said(d, &codex, &near),
        "no new findings, 1 resolved before\n"
    );
    let other = REFUNDED.replace("refund(order)", "refund(order, now)");
    std::fs::write(d.join("orders.py"), &other).expect("write");
    let after = TWICE.replace(r#""start":5,"end":7"#, r#""start":7"#);
    assert_eq!(said(d, &codex, &after), "1 finding added\n");
}

/// What `--checked` says is kept with the files it was of: those after `--`,
/// or all there are without any. One of some files says nothing of what's
/// missing of what was asked for, and leaves what was known of that.
#[test]
fn what_was_checked_is_kept_with_its_files() {
    let dir = shop();
    let d = dir.path();
    std::fs::create_dir(d.join("bank")).expect("mkdir");
    std::fs::write(d.join("bank/refund.py"), "def refund(order): ...\n").expect("write");
    std::fs::write(d.join("bank.py"), "from bank import refund\n").expect("write");
    let kept = || {
        let kept = std::fs::read_to_string(d.join(".git/dffy/checked.json")).expect("reads");
        let files = ["orders.py", "bank/refund.py", "bank.py"];
        let files = files.map(|file| kept.matches(&format!(r#""path":"{file}","hash""#)).count());
        (kept, files)
    };
    let apply = ["findings", "apply", "--as", "claude", "--checked"];
    let part = [&apply[..], &["unsafe", "--part", "Bank", "--", "bank/"]].concat();
    assert_eq!(said(d, &part, "[]"), "no new findings\n");
    let (part, files) = kept();
    assert_eq!(files, [0, 1, 0], "{part}");
    assert!(
        part.contains(r#""what":"unsafe""#) && part.contains(r#""part":"Bank""#),
        "{part}"
    );

    let done = r#"{"asked":"Pay back","state":"done","path":"orders.py","start":7}"#;
    let missing = r#"{"asked":"Tell them","state":"missing"}"#;
    let all = [&apply[..], &["everything"]].concat();
    said(d, &all, &format!("{done}\n{missing}"));
    assert_eq!(kept().1, [1, 2, 1]);
    let again = [&apply[..], &["everything", "--", "bank.py"]].concat();
    let told = r#"{"asked":"Tell them","state":"done","path":"bank.py","start":1}"#;
    let not = r#"{"asked":"Pay back","state":"missing"}"#;
    said(d, &again, &format!("{told}\n{not}\n"));
    let (kept, files) = kept();
    assert_eq!(files, [1, 2, 1], "{kept}");
    assert_eq!(kept.matches(r#""state":"done""#).count(), 2, "{kept}");

    let typo = [&apply[..], &["everything", "--", "banks.py"]].concat();
    let out = dffy(d, &typo, "[]");
    assert!(!out.status.success());
    let why = String::from_utf8_lossy(&out.stderr);
    assert!(
        why.contains("banks.py isn't in the change") && why.contains("nothing written"),
        "{why}"
    );
}

/// A check that the viewer hands over is of the diff it shows: what's staged
/// alone, or what changed since a checkpoint.
#[test]
fn a_check_handed_over_is_of_the_diff_shown() {
    let dir = shop();
    let d = dir.path();
    let files = |what: &str, flag: &str| {
        let apply = ["findings", "apply", "--as", "claude", "--checked"];
        said(d, &[&apply[..], &[what, flag]].concat(), "[]");
        let kept = std::fs::read_to_string(d.join(".git/dffy/checked.json")).expect("reads");
        let (_, ran) = (kept.split_once(&format!(r#""what":"{what}""#))).expect("kept");
        let (ran, _) = ran.split_once(']').expect("its files");
        ["orders.py", "bank.py"].map(|file| ran.contains(file))
    };
    std::fs::write(d.join("bank.py"), "def refund(order): ...\n").expect("write");
    git(d, &["add", "bank.py"]);
    assert_eq!(files("staged", "--staged"), [false, true]);
    assert_eq!(files("not", "--unstaged"), [true, false]);
    said(d, &["checkpoint"], "");
    std::fs::write(d.join("bank.py"), "def refund(order): pass\n").expect("write");
    said(d, &["checkpoint"], "");
    assert_eq!(files("since", "--since-checkpoint=1"), [false, true]);
}

/// With anything wrong, in what's given or with where it is, all of that is
/// said by number and nothing is written.
#[test]
fn findings_with_problems_are_refused() {
    let dir = shop();
    let d = dir.path();
    let refused = |input: &str| {
        let out = dffy(d, &["findings", "apply", "--as", "claude"], input);
        assert!(!out.status.success());
        assert_eq!(
            said(d, &["findings"], ""),
            "there are no findings in these changes\n"
        );
        String::from_utf8(out.stderr).expect("utf-8")
    };
    let elsewhere = [
        TWICE.to_owned(),
        TWICE.replace("orders.py", "README.md"),
        TWICE.replace(r#""end":7"#, r#""end":70"#),
        TWICE.replace(r#""start":5,"end":7"#, r#""start":1,"end":2"#),
    ];
    insta::assert_snapshot!(refused(&format!("[{}]", elsewhere.join(","))), @r"
    error: nothing written: 3 problems
    finding 2: README.md isn't in the change
    finding 3: orders.py has 7 lines: orders.py:5-70
    finding 4: orders.py:1-2 isn't in or near what changes
    ");
    insta::assert_snapshot!(refused(&TWICE.replace("ran", "sure")), @r"
    error: nothing written: 1 problem
    finding 1: `known` must be ran, traced or suspects
    ");
}
