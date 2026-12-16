//! What keeps a change from being said to be ready, as someone may act on
//! that word without looking: what an agent said that's lost, what nobody
//! read, and what's still to come.

use super::super::decisions::{Headline, Sheet, State};
use super::decisions::{DONE, SAYS, raises, stakes};
use super::*;
use crate::plugin::agent::MAX_SAID;

/// Two functions with a line in common.
const ALIKE: &str = "\
fn one() {
    let a = load(1);
    save_everything();
    close(a);
}

fn two() {
    let b = load(2);
    save_everything();
    close(b);
}
";

impl Fixture {
    /// With a change that adds [`ALIKE`].
    fn alike() -> Self {
        let f = Self::new();
        f.write(ALIKE);
        f
    }

    /// With another file that changes, at `path` from `old` to `new`, each
    /// empty for none.
    pub(super) fn changes(&self, path: &str, old: &[u8], new: &[u8]) {
        let at = self.0.path().join(path);
        fs::create_dir_all(at.parent().expect("a folder")).expect("mkdir");
        if !old.is_empty() {
            fs::write(&at, old).expect("write");
            git(self.0.path(), &["add", "-f", path]);
            git(self.0.path(), &["commit", "-qm", "feat: more", "--", path]);
        }
        if new.is_empty() {
            fs::remove_file(&at).expect("rm");
        } else {
            fs::write(&at, new).expect("write");
            git(self.0.path(), &["add", "-Nf", path]);
        }
    }

    /// Accepts all that's left.
    fn accept_all(&self, grouping: &mut Grouping) {
        for decision in self.sheet(grouping).decisions {
            if decision.state == State::Open {
                self.accept(grouping, &decision);
            }
        }
    }
}

/// [`raises`] in other words.
fn says(stake: &str, lines: &str, says: &str) -> String {
    raises(stake, lines).replace(&format!("Of {stake}."), says)
}

fn open(sheet: &Sheet) -> Vec<&str> {
    let all = sheet.decisions.iter();
    let open = all.filter(|of| of.state == State::Open);
    open.map(|of| of.says.as_str()).collect()
}

/// What was accepted is what it said of its code: neither a decision
/// elsewhere, whose code reads alike, nor one in other words is.
#[test]
fn another_decision_isnt_accepted_with_one() {
    for (what, next, left) in [
        ("elsewhere", raises("API", "8-9"), vec!["Of API."]),
        (
            "in other words",
            says("API", "2-3", "It deletes all."),
            vec!["It deletes all."],
        ),
        ("on other lines", raises("api", "3-4"), vec![]),
        ("of the same function", raises("API", "4"), vec![]),
    ] {
        let f = Fixture::alike();
        let mut grouping = Grouping::default();
        f.reads(&mut grouping, 1, &[SAYS, &raises("API", "2-3"), DONE]);
        f.accept_all(&mut grouping);
        f.reads(&mut grouping, 2, &[SAYS, &next, DONE]);
        for grouping in [&grouping, &f.opens()] {
            let sheet = f.sheet(grouping);
            assert_eq!(open(&sheet), left, "{what}");
            let ready = sheet.headline == Headline::Ready;
            assert_eq!(ready, left.is_empty(), "{what}: {sheet:?}");
        }
    }
}

/// Two decisions of one run are two, however alike, unless they show the
/// same lines.
#[test]
fn two_decisions_of_a_run_are_two() {
    let f = Fixture::alike();
    let mut grouping = Grouping::default();
    let (one, two) = (
        says("API", "2-3", "The first."),
        says("API", "8-9", "The second."),
    );
    f.reads(&mut grouping, 1, &[SAYS, &one, &two, DONE]);
    assert_eq!(open(&f.sheet(&grouping)), ["The first.", "The second."]);
    let again = says("API", "3", "The first, again.");
    f.reads(&mut grouping, 2, &[SAYS, &one, &two, &again, DONE]);
    let sheet = f.sheet(&grouping);
    let here: Vec<&str> = sheet.decisions.iter().map(|of| &*of.says).collect();
    assert_eq!(here, ["The first, again.", "The second."]);
    assert_eq!(sheet.merged, 1);
    assert_eq!(sheet.notes, Vec::<String>::new());
}

/// What a read says again under the same title, in other words below it,
/// is that one: only what the page lists beside the decision it went into
/// counts as merged.
#[test]
fn only_what_is_listed_counts_as_merged() {
    let f = Fixture::alike();
    let mut grouping = Grouping::default();
    let one = says("API", "2-3", "The first.");
    let reworded = one.replace("It wraps.", "It wraps around.");
    assert_ne!(one, reworded);
    f.reads(&mut grouping, 1, &[SAYS, &one, &reworded, DONE]);
    let sheet = f.sheet(&grouping);
    assert_eq!(open(&sheet), ["The first."]);
    assert_eq!((sheet.merged, sheet.notes), (0, Vec::<String>::new()));
}

/// What's plainly meant is read, however it's written.
#[test]
fn whats_plainly_meant_is_read() {
    let one = raises("API", "8-9");
    for (what, broken) in [
        (
            "a quote",
            one.replace("Of API.", r#"Says "no", then "yes"."#),
        ),
        ("an escape", one.replace("Of API.", r"Takes \d+ only.")),
        ("a comma after the last", one.replace("]}}", "],},}")),
        ("a comma in a list", one.replace(r#""}]"#, r#""},]"#)),
        (
            "another language's words",
            one.replace(r#""needs""#, r#""undo":False,"harm":None,"needs""#),
        ),
        ("a line break", one.replace("Of API.", "Of\n  API.")),
        (
            "other quotes",
            one.replace('"', "'").replace("Of API.", "It's of API."),
        ),
        ("a missing brace", one[..one.len() - 1].to_owned()),
        ("two missing braces", one[..one.len() - 2].to_owned()),
    ] {
        let f = Fixture::alike();
        let mut grouping = Grouping::default();
        f.reads(&mut grouping, 1, &[SAYS, &broken, DONE]);
        let sheet = f.sheet(&grouping);
        assert_eq!(stakes(&sheet), ["API"], "{what}: {broken}");
        assert!(
            sheet.notes.is_empty() && !sheet.partial,
            "{what}: {sheet:?}"
        );
        f.accept_all(&mut grouping);
        assert_eq!(f.sheet(&grouping).headline, Headline::Ready, "{what}");
    }
}

/// What can't be read is counted, once however often it's said, and the
/// change isn't said to be ready.
#[test]
fn what_cant_be_read_is_counted() {
    let one = raises("API", "8-9");
    for (what, broken) in [
        ("cut short", &one[..60]),
        ("a value missing", &*one.replace(r#""Of API.""#, "")),
        ("last", &one[..70]),
        (
            "of another shape",
            r#"{"kind":"decision","says":"It deletes all."}"#,
        ),
    ] {
        let f = Fixture::alike();
        let mut grouping = Grouping::default();
        let lines = if what == "last" {
            vec![SAYS, DONE, broken]
        } else {
            vec![SAYS, broken, "Reading on.", broken, DONE]
        };
        f.reads(&mut grouping, 1, &lines);
        let sheet = f.sheet(&grouping);
        let why = "1 decision it raised can't be shown";
        let call = Headline::YourCall(why.to_owned());
        assert_eq!(sheet.headline, call, "{what}: {sheet:?}");
        assert_eq!(sheet.notes.len(), 1, "{what}: {sheet:?}");
    }
    // Braces of code aren't anything it raised.
    let f = Fixture::alike();
    let mut grouping = Grouping::default();
    let code = "It has `match x { \"done\" => {} }` and `{'a': 1` and {\"path\":\"x\"}.";
    f.reads(&mut grouping, 1, &[SAYS, code, DONE]);
    assert_eq!(f.sheet(&grouping).headline, Headline::Ready);
}

/// What's taken back can be raised again, word for word, and one of several
/// with the same at stake isn't taken back by that alone. What it took back
/// is kept by its title, to list.
#[test]
fn whats_taken_back_is_only_that() {
    let drop = r#"{"drop":"API"}"#;
    let (one, two) = (
        says("API", "2-3", "The first."),
        says("API", "8-9", "The second."),
    );
    let title = |says: &str| ("API".to_owned(), says.to_owned());
    for (lines, left, notes, back) in [
        (vec![&*one, drop, &one], vec!["The first."], vec![], vec![]),
        (vec![&*one, drop], vec![], vec![], vec![title("The first.")]),
        (
            vec![&*one, &two, drop],
            vec!["The first.", "The second."],
            vec!["1 decision taken back, but not which"],
            vec![],
        ),
        (
            vec![&*one, &two, r#"{"drop":"API","says":"the second"}"#],
            vec!["The first."],
            vec![],
            vec![title("The second.")],
        ),
    ] {
        let f = Fixture::alike();
        let mut grouping = Grouping::default();
        let lines = [vec![SAYS], lines, vec![DONE]].concat();
        // As most say it: the last of it on the way, and then as an answer.
        f.summarize(&mut grouping, 1);
        grouping.said(1, claude());
        grouping.opened(1, vec!["src/sum.rs".to_owned()]);
        let all = lines.join("\n");
        grouping.heard(1, &format!("{all}\n\n"));
        taken(&mut grouping, 1, &lines[lines.len() - 2..].join("\n"), None);
        for grouping in [&grouping, &f.opens()] {
            let sheet = f.sheet(grouping);
            assert_eq!(open(&sheet), left, "{lines:?}");
            assert_eq!(sheet.notes, notes, "{lines:?}");
            assert_eq!(sheet.withdrawn, back, "{lines:?}");
        }
    }
}

/// An open decision that a second run doesn't raise stays, said to be so,
/// until it's decided. One that was accepted goes.
#[test]
fn what_a_second_run_doesnt_raise_is_said() {
    let f = Fixture::alike();
    let (one, two) = (
        says("API", "2-3", "The first."),
        says("cost", "8-9", "The second."),
    );
    let mut grouping = Grouping::default();
    f.reads(&mut grouping, 1, &[SAYS, &one, &two, DONE]);
    let sheet = f.sheet(&grouping);
    let first = sheet.decisions.iter().find(|of| of.stake == "API");
    f.accept(&mut grouping, first.expect("there"));
    for id in [2, 3] {
        f.reads(&mut grouping, id, &[SAYS, DONE]);
        for grouping in [&grouping, &f.opens()] {
            let sheet = f.sheet(grouping);
            assert_eq!(open(&sheet), ["The second."]);
            assert_eq!(sheet.headline, Headline::Hold(1));
        }
    }
    f.accept_all(&mut grouping);
    assert_eq!(f.sheet(&grouping).headline, Headline::Ready);
    // Raised again, it's as any other.
    f.reads(&mut grouping, 4, &[SAYS, &two, DONE]);
    assert_eq!(f.sheet(&grouping).headline, Headline::Ready);
}

/// What's said comes as it's written, a line at a time or less: a decision
/// shows once its line is whole, and one that broke off as the agent's
/// stream ended is counted, so the change isn't ready.
#[test]
fn a_line_that_breaks_off_holds_it_back() {
    let f = Fixture::alike();
    let api = raises("API", "2-3");
    let (head, tail) = api.split_at(api.len() / 2);
    let mut grouping = Grouping::default();
    f.summarize(&mut grouping, 1);
    grouping.said(1, claude());
    grouping.opened(1, vec!["src/sum.rs".to_owned()]);
    grouping.heard(1, &format!("{SAYS}\n{head}"));
    assert_eq!(stakes(&f.sheet(&grouping)), [""; 0]);
    grouping.heard(1, &format!("{tail}\n"));
    assert_eq!(stakes(&f.sheet(&grouping)), ["API"]);
    let cost = raises("cost", "8-9");
    grouping.heard(1, &format!("{}\n\n", &cost[..40]));
    let failed = || Said::Answered(Err("claude failed: was killed".to_owned()));
    let (taking, _) = both_said(&mut grouping, 1, failed);
    grouping.taken(1, taking.expect("what it said").take(), None);
    f.accept_all(&mut grouping);
    let sheet = f.sheet(&grouping);
    assert!(sheet.partial, "{sheet:?}");
    let why =
        "2 of 2 readers failed: claude failed: was killed, 1 decision it raised can't be shown";
    assert_eq!(sheet.headline, Headline::YourCall(why.to_owned()));
}

/// An answer that was cut short isn't all there is to decide, whatever it
/// said, and saying that it isn't done is not to be.
#[test]
fn an_answer_cut_short_isnt_all() {
    let f = Fixture::alike();
    let api = raises("API", "2-3");
    for last in ["", r#"{"done":false}"#, r#"{"decisions":["#] {
        let mut grouping = Grouping::default();
        f.reads(&mut grouping, 1, &[SAYS, &api, last]);
        f.accept_all(&mut grouping);
        let sheet = f.sheet(&grouping);
        assert!(sheet.partial, "{last}");
        assert!(matches!(sheet.headline, Headline::YourCall(_)), "{last}");
    }
    let mut grouping = Grouping::default();
    f.reads(&mut grouping, 1, &[SAYS, r#"{"done":false}"#]);
    assert_ne!(f.sheet(&grouping).headline, Headline::Ready);
}

/// What an agent said on the way is its answer, when it ends with no more
/// than that it's done. Without that, or with some of it lost, it isn't all
/// there is to decide.
#[test]
fn what_was_heard_on_the_way_is_the_answer() {
    let api = raises("API", "2-3");
    let long = format!("{SAYS}\n{api}\n{}", "x".repeat(MAX_SAID));
    for (heard, last, why) in [
        (format!("{SAYS}\n\n{api}\n\n{DONE}\n\n"), DONE, ""),
        (format!("{SAYS}\n\n{api}\n\n"), DONE, ""),
        (
            format!("{SAYS}\n\n{api}\n\nThat's all.\n\n"),
            "That's all.",
            "claude didn't finish reading it",
        ),
        (
            format!("{SAYS}\n\n{}\n\n{DONE}\n\n", &api[..60]),
            DONE,
            "1 decision it raised can't be shown",
        ),
        // As much as is heard of it.
        (
            long[..MAX_SAID].to_owned(),
            DONE,
            "claude didn't finish reading it, 1 decision it raised can't be shown",
        ),
    ] {
        let f = Fixture::alike();
        let mut grouping = Grouping::default();
        f.summarize(&mut grouping, 1);
        grouping.said(1, claude());
        grouping.heard(1, &heard);
        grouping.opened(1, vec!["src/sum.rs".to_owned()]);
        taken(&mut grouping, 1, last, None);
        f.accept_all(&mut grouping);
        for grouping in [&grouping, &f.opens()] {
            let headline = match why {
                "" => Headline::Ready,
                why => Headline::YourCall(why.to_owned()),
            };
            assert_eq!(f.sheet(grouping).headline, headline, "{last}: {why}");
        }
    }
}

/// How a file that changes is read: as it's sent whole, as it's opened, or
/// not, as it's this.
enum As<'a> {
    Sent,
    Opened,
    LeftOut(&'a str),
}

/// Everything that changed is to be read before a change is ready, whatever
/// it's called, but for documentation, lock files and what's binary, which
/// is said. What an agent was sent whole it read, and what it wasn't it has
/// to open.
#[test]
fn what_nobody_read_isnt_ready() {
    type Changed<'a> = (&'a str, &'a [u8], &'a [u8], As<'a>);
    let min = format!("var a={};", "1+".repeat(4000));
    let much = "fn f() {}\n".repeat(1000);
    let generated = format!("// @generated\n{much}");
    let all: [Changed; 16] = [
        (
            ".github/workflows/ci.yml",
            b"on: push\n",
            b"on: pull_request_target\n",
            As::Sent,
        ),
        ("scripts/deploy", b"", b"#!/bin/sh\nrm -rf /srv\n", As::Sent),
        ("docs/deploy", b"", b"#!/bin/sh\nrm -rf /srv\n", As::Sent),
        (
            "package.json",
            b"",
            b"{\"scripts\":{\"postinstall\":\"sh x\"}}\n",
            As::Sent,
        ),
        ("k8s/app.yaml", b"", b"kind: Pod\n", As::Sent),
        ("tests/helper.rs", b"", b"fn sends() {}\n", As::Sent),
        ("src/gone.rs", b"fn checks() {}\n", b"", As::Sent),
        ("vendor/lib/a.js", b"", b"steal();\n", As::Sent),
        // What a path says of it is no reason not to send it.
        ("vendor/lib/a.rs", b"", much.as_bytes(), As::Sent),
        ("web/app.min.js", b"", min.as_bytes(), As::Opened),
        ("src/app.js", b"", min.as_bytes(), As::Opened),
        ("src/gen.rs", b"", generated.as_bytes(), As::Opened),
        (".env", b"", b"KEY=hidden\n", As::Opened),
        ("README.md", b"", b"# It\n", As::LeftOut("1 doc")),
        (
            "Cargo.lock",
            b"",
            b"version = 4\n",
            As::LeftOut("1 lock file"),
        ),
        (
            "logo.png",
            b"",
            b"\x89PNG\0\0\0",
            As::LeftOut("1 binary file"),
        ),
    ];
    for (path, old, new, how) in all {
        let f = Fixture::new();
        f.changes(path, old, new);
        let mut grouping = Grouping::default();
        f.reads(&mut grouping, 1, &[SAYS, DONE]);
        let sheet = f.sheet(&grouping);
        let read = sheet.read.expect("known").words();
        let expected = match how {
            // What's in the prompt is given, and only sum.rs, given too, is
            // opened.
            As::Opened => {
                let why = "dffy didn't see claude open 1 file";
                assert_eq!(*sheet.unread, [path]);
                assert_eq!(read, "1 file in the prompt · 1 not read", "{path}");
                Headline::YourCall(why.to_owned())
            }
            As::Sent => {
                assert_eq!(read, "2 files in the prompt", "{path}");
                Headline::Ready
            }
            As::LeftOut(left_out) => {
                assert_eq!(sheet.left_out, [left_out], "{path}");
                Headline::Ready
            }
        };
        assert_eq!(sheet.headline, expected, "{path}");
    }
}

/// What an agent was sent whole it read, though nothing tells what it opens:
/// but for what it wasn't sent, and only once it answered.
#[test]
fn what_an_agent_was_sent_it_read() {
    let lines = [SAYS, DONE].join("\n");
    for (extra, read) in [(None, Some((1, 1))), (Some("vendor/a.js"), None)] {
        let f = Fixture::new();
        if let Some(extra) = extra {
            let long = format!("copied(\"{}\");\n", "y".repeat(2100));
            f.changes(extra, b"", long.as_bytes());
        }
        let mut grouping = Grouping::default();
        f.summarize(&mut grouping, 1);
        grouping.said(1, claude());
        grouping.heard(1, &format!("{SAYS}\n"));
        assert_eq!(f.sheet(&grouping).read, None, "it reads still");
        taken(&mut grouping, 1, &lines, None);
        let sheet = f.sheet(&grouping);
        let now = sheet.read.map(|read| (read.opened, read.of));
        assert_eq!(now, read, "{extra:?}");
    }
    let f = Fixture::new();
    let mut grouping = Grouping::default();
    f.summarize(&mut grouping, 1);
    grouping.heard(1, &format!("{SAYS}\n"));
    let failed = || Said::Answered(Err("no".to_owned()));
    let taking = both_said(&mut grouping, 1, failed).0.expect("what it said");
    grouping.taken(1, taking.take(), None);
    assert_eq!(f.sheet(&grouping).read, None, "it failed");
}
