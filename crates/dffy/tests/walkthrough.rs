//! `dffy walkthrough` end to end: writing one, what's refused, printing it,
//! and which diffs it's of.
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

fn write(dir: &Path, path: &str, text: &str) {
    let path = dir.join(path);
    std::fs::create_dir_all(path.parent().expect("a parent")).expect("mkdir");
    std::fs::write(path, text).expect("write");
}

/// A shop whose cancelled orders are paid back, uncommitted on the branch
/// `refunds`: the change that the guide's example is of.
fn shop() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    let d = dir.path();
    git(d, &["init", "-q", "-b", "main"]);
    write(
        d,
        "src/orders.py",
        "def place(order):\n    order.placed = True\n\n\ndef cancel(order):\n    order.placed = False\n",
    );
    write(
        d,
        "src/messages.py",
        "def placed(order):\n    return \"Thanks!\"\n\ndef cancelled(order):\n    return \"It's off.\"\n",
    );
    write(d, "README.md", "# shop\n");
    git(d, &["add", "-A"]);
    git(d, &["commit", "-q", "-m", "shop"]);
    git(d, &["checkout", "-q", "-b", "refunds"]);
    write(
        d,
        "src/orders.py",
        "import refunds\n\n\ndef place(order):\n    order.placed = True\n\n\ndef cancel(order):\n    order.placed = False\n    refunds.refund(order)\n",
    );
    write(
        d,
        "src/refunds.py",
        "def refund(order):\n    bank.send(order.paid)\n",
    );
    write(
        d,
        "src/messages.py",
        "def placed(order):\n    return \"Thanks!\"\n\ndef cancelled(order):\n    return f\"You get {order.paid} back.\"\n",
    );
    write(d, "README.md", "# shop\n\nIt pays back.\n");
    write(d, "tests/test_orders.py", "def test_cancel():\n    pass\n");
    dir
}

/// The example `dffy agents show` has, as printed there.
fn example(dir: &Path) -> String {
    let guide = said(dir, &["agents", "show"], "");
    let (_, rest) = guide
        .split_once("dffy walkthrough apply --as <your name> <<'EOF'\n")
        .expect("an example");
    rest.split_once("\nEOF\n").expect("its end").0.to_owned()
}

/// The guide's example is one that `apply` takes. It says what no page
/// names, the code first, and prints and deletes it when asked.
#[test]
fn the_guides_example_is_taken_and_printed() {
    let dir = shop();
    let d = dir.path();
    let given = example(d);
    let kept = said(d, &["walkthrough", "apply", "--as", "claude"], &given);
    insta::assert_snapshot!(kept, @r"
    kept the walkthrough by claude: 2 pages
    not covered: only tests and docs
      tests
        tests/test_orders.py  2 lines
      docs
        README.md  2 lines
      and imports in 1 file
    ");
    let shown = said(d, &["--color=never", "walkthrough"], "");
    insta::assert_snapshot!(shown, @r"
    What's this  by claude, just now
      Cancelling an order now pays the customer back by itself. Until now someone in
      the shop had to do it by hand.

    1 Paying back  the money goes back the way it came
      Once an order is cancelled, the shop asks the bank to return what was paid. If
      the bank doesn't answer, nothing tries again yet.
      2 files

    2 Telling the customer  a message says when to expect it
      The message about a cancelled order now has the amount and the day it should
      arrive.
      1 file
    ");
    // Printed as JSON it's as it was given, and can be given again.
    let json = said(d, &["walkthrough", "--json"], "");
    said(d, &["walkthrough", "apply", "--as", "codex"], &json);
    assert_eq!(said(d, &["walkthrough", "--json"], ""), json);
    assert!(said(d, &["walkthrough"], "").contains("by codex, just now"));

    assert_eq!(
        said(d, &["walkthrough", "rm"], ""),
        "deleted the walkthrough\n"
    );
    let none = "there's no walkthrough of these changes\n";
    assert_eq!(said(d, &["walkthrough", "rm"], ""), none);
    assert_eq!(said(d, &["walkthrough"], ""), none);
    assert_eq!(said(d, &["walkthrough", "--json"], ""), "null\n");
}

/// A page may name all of a file and some of its functions, a whole folder,
/// and code that stays as it was; its diagram what's in a file it names
/// whole. `--changes` lists them, and the rest is said down to its lines.
#[test]
fn a_page_names_folders_files_parts_and_what_stays() {
    let dir = shop();
    let d = dir.path();
    let given = r#"{"what":"W.","pages":[
      {"title":"One","line":"L.","text":"T.","changes":[
        {"path":"src/orders.py"},{"path":"src/orders.py","id":"function:cancel"},
        {"path":"src/messages.py","start":1,"end":2,"unchanged":true}],
       "diagram":{"boxes":[{"label":"a","path":"src/orders.py","id":"function:cancel"},{"label":"b","path":"src/orders.py"}],
                  "arrows":[["a","b"]]}},
      {"title":"Two","line":"L.","text":"T.","changes":[{"path":"tests/"}]}]}"#;
    let kept = said(d, &["walkthrough", "apply", "--as", "claude"], given);
    insta::assert_snapshot!(kept, @r"
    kept the walkthrough by claude: 2 pages
    not covered: 2 code files · 1 of docs
      code
        src/messages.py  2 lines
          function:cancelled
        src/refunds.py  2 lines
      docs
        README.md  2 lines
    ");
    let shown = said(
        d,
        &["--color=never", "walkthrough", "show", "--changes"],
        "",
    );
    insta::assert_snapshot!(shown, @r"
    What's this  by claude, just now
      W.

    1 One  L.
      T.
        src/orders.py
        function:cancel in src/orders.py
        unchanged lines 1-2 of src/messages.py

    2 Two  L.
      T.
        tests/
    ");
    let json = said(d, &["walkthrough", "show", "--json"], "");
    assert_eq!(said(d, &["walkthrough", "--json"], ""), json);

    let wrong = r#"{"what":"W.","pages":[{"title":"One","line":"L.","text":"T.","changes":[
        {"path":"lib/"},{"path":"src/messages.py","start":4,"end":5,"unchanged":true},
        {"path":"src/orders.py","unchanged":true},{"path":"src/","id":"function:cancel"}],
      "diagram":{"boxes":[{"label":"a","path":"README.md"},{"label":"b","path":"lib/"}],"arrows":[["a","b"]]}}]}"#;
    let out = dffy(d, &["walkthrough", "apply", "--as", "codex"], wrong);
    insta::assert_snapshot!(String::from_utf8_lossy(&out.stderr), @r#"
    error: nothing written: 5 problems
      page 1, "One":
        {"path":"src/orders.py","unchanged":true}: code that's unchanged is named by its lines, `start` and `end`
        {"path":"src/","id":"function:cancel"}: src/ is a folder, which is named by its path alone
        box "a" names README.md, which isn't in the page's `changes`: add it there
        nothing changed under lib/
        unchanged lines 4-5 of src/messages.py: some of those changed, so leave out `unchanged`
    hint: dffy --json --outline --stat lists each file's changes, each with its id
    "#);
}

/// Lines are printed where they are now, so that what's printed and given
/// again names the same code, whatever came above it. Those that are gone are
/// left out, which is said.
#[test]
fn lines_are_printed_where_they_are_now() {
    let dir = shop();
    let d = dir.path();
    let page = |changes: &str| {
        format!(
            r#"{{"what":"W.","pages":[{{"title":"One","line":"L.","text":"T.","changes":[{changes}]}}]}}"#
        )
    };
    let refund = r#"{"path":"src/refunds.py","side":"new","start":2,"end":2}"#;
    let both = format!(r#"{refund},{{"path":"src/orders.py","start":9,"end":10}}"#);
    said(d, &["walkthrough", "apply", "--as", "claude"], &page(&both));
    write(
        d,
        "src/refunds.py",
        "import bank\n\n\ndef refund(order):\n    bank.send(order.paid)\n",
    );
    write(
        d,
        "src/orders.py",
        "def place(order):\n    order.placed = 1\n",
    );
    let out = dffy(d, &["walkthrough", "show", "--json"], "");
    let gone = String::from_utf8_lossy(&out.stderr);
    insta::assert_snapshot!(gone, @r#"
    left out, as they're gone since it was written:
      page 1, "One":
        lines 9-10 of src/orders.py
    "#);
    let json = String::from_utf8_lossy(&out.stdout);
    let moved = page(&refund.replace("\"start\":2,\"end\":2", "\"start\":5,\"end\":5"));
    assert_eq!(json.trim_end(), moved);
    said(d, &["walkthrough", "apply", "--as", "claude"], &json);
    assert_eq!(said(d, &["walkthrough", "show", "--json"], ""), json);
}

/// Imports that no page names are said where all else is covered: not every
/// change is on a page.
#[test]
fn imports_left_out_are_said() {
    let dir = shop();
    let d = dir.path();
    let page = |orders: &str| {
        let changes = format!(
            r#"{orders}{{"path":"src/messages.py"}},{{"path":"src/refunds.py"}},{{"path":"tests/"}},{{"path":"README.md"}}"#
        );
        let page = format!(r#"{{"title":"One","line":"L.","text":"T.","changes":[{changes}]}}"#);
        format!(r#"{{"what":"W.","pages":[{page}]}}"#)
    };
    let apply = |given: &str| said(d, &["walkthrough", "apply", "--as", "claude"], given);
    let kept = apply(&page(r#"{"path":"src/orders.py","id":"function:cancel"},"#));
    insta::assert_snapshot!(kept, @r"
    kept the walkthrough by claude: 1 page
    covered: everything but imports in 1 file
    ");
    let kept = apply(&page(r#"{"path":"src/orders.py"},"#));
    insta::assert_snapshot!(kept, @r"
    kept the walkthrough by claude: 1 page
    every change is on a page
    ");
}

/// One written before the commit is still there after it, in every diff that
/// ends at the branch. Another range has its own.
#[test]
fn a_walkthrough_is_there_after_a_commit() {
    let dir = shop();
    let d = dir.path();
    said(d, &["walkthrough", "apply", "--as", "claude"], &example(d));
    git(d, &["add", "-A"]);
    git(d, &["commit", "-q", "-m", "refunds"]);
    for revs in [&[][..], &["main.."], &["main...refunds"], &["HEAD^!"]] {
        let shown = said(d, &[&["walkthrough"], revs].concat(), "");
        assert!(shown.contains("Paying back"), "{revs:?}: {shown}");
    }
    let shown = said(d, &["walkthrough", "main~0..main"], "");
    assert!(shown.contains("no walkthrough"), "{shown}");
}

/// What names nothing is refused, all of it at once and by page, with what's
/// there that was meant, and the one there was stays.
#[test]
fn what_names_nothing_is_refused_all_at_once() {
    let dir = shop();
    let d = dir.path();
    said(d, &["walkthrough", "apply", "--as", "claude"], &example(d));
    let wrong = r#"{"what":"W.","pages":[
      {"title":"One","line":"L.","text":"T.","changes":[
        {"path":"src/order.py"},{"path":"orders.py"},{"path":"src/orders.py","id":"method:cancel"},
        {"path":"src/orders.py","id":"function:refund"}]},
      {"title":"Two","line":"L.","text":"T.","changes":[
        {"path":"src/orders.py","start":4,"end":5},{"path":"src/orders.py","start":90,"end":95},
        {"path":"README.md"}]}]}"#;
    let out = dffy(d, &["walkthrough", "apply", "--as", "codex"], wrong);
    assert_eq!(out.status.code(), Some(128));
    insta::assert_snapshot!(String::from_utf8_lossy(&out.stderr), @r#"
    error: nothing written: 6 problems
      page 1, "One":
        src/order.py isn't in the diff: did you mean src/orders.py?
        orders.py isn't in the diff: did you mean src/orders.py?
        method:cancel isn't a change in src/orders.py: did you mean function:cancel?
        function:refund isn't a change in src/orders.py: it's in src/refunds.py
      page 2, "Two":
        lines 4-5 of src/orders.py: none of those changed, and the nearest that did are 1-3. With "unchanged": true they're code to read beside it
        lines 90-95 of src/orders.py: that side of it has 10 lines
    hint: dffy --json --outline --stat lists each file's changes, each with its id
    "#);
    assert!(said(d, &["walkthrough"], "").contains("by claude"));

    for (input, why) in [
        ("{", "that isn't JSON"),
        (r#"{"what":"W."}"#, "`pages` is to be a list"),
    ] {
        let out = dffy(d, &["walkthrough", "apply", "--as", "codex"], input);
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success() && said.contains(why), "{said}");
    }
    let out = dffy(d, &["walkthrough", "apply"], wrong);
    assert!(String::from_utf8_lossy(&out.stderr).contains("--as"));
}
