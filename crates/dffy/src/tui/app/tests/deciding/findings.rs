//! What reviewers found, on the overview beside what there's to decide.

use super::*;
use crate::review::finding;
use crate::review::groups::findings::Files;
use crate::review::model::reload::Check;

const WRAPS: &str = r#"{"path":"src/flags.rs","start":2,"check":"wrong","says":"A flag above 255 wraps.","because":"It turns on another one.","known":"ran"}"#;
const OPEN: &str = r#"{"path":"src/main.rs","start":5,"check":"unsafe","says":"Anyone may start it.","because":"It runs as root.","known":"traced","harm":"loses"}"#;
const UNTESTED: &str = r#"{"path":"src/flags.rs","start":3,"check":"untested","says":"No test calls beta.","because":"It may break.","known":"suspects"}"#;
const COPIED: &str = r#"{"path":"src/flags.rs","start":4,"check":"simpler","says":"Gamma does what delta does.","because":"Both have to change.","known":"traced"}"#;

impl Fixture {
    /// A reviewer called `by` found `found`, a JSON object each, which the
    /// viewer sees as it does any change to the comments file.
    fn finds(&mut self, by: &str, found: &[&str]) {
        let given = finding::read(found.join("\n").as_bytes()).expect("reads");
        let given = given.findings;
        let diff = self.app.diff_shown();
        let diff = (&diff.changes[..], &diff.options);
        let comments = self.app.comments.as_ref().expect("there");
        let there = review::read(comments.file()).expect("reads").comments;
        let files = Files::of(&self.repo, diff, &given, &there);
        let found = files.comments(&given, by).expect("in the change");
        let branch = comments.others_branch();
        files.add(found, comments.file(), branch).expect("adds");
        self.reloads();
    }

    /// Selects the one called `stake`.
    fn to(&mut self, stake: &str) {
        self.keys("g");
        for _ in 0..40 {
            if self.stake() == stake {
                return;
            }
            self.keys("j");
        }
        panic!("{stake}:\n{}", self.screen());
    }

    fn reloads(&mut self) {
        self.app.reload_comments(Check::Bytes);
        self.settle();
    }

    /// The agent that had the thread `root` to fix answers in it.
    fn fixer_says(&mut self, root: &str, text: &str) {
        let comments = self.app.comments.as_ref().expect("there");
        let reply = Op::Add {
            comment: Box::new(review::Comment {
                author: "claude".to_owned(),
                text: text.to_owned(),
                ..review::Comment::default()
            }),
            reply_to: Some(Target::Id(root.to_owned())),
        };
        review::apply(comments.file(), vec![reply]).expect("replies");
        self.reloads();
    }
}

/// What's found holds a change that no agent read, is listed the worst
/// first under who found it, and what's only worth a look is in a fold.
/// With nothing found nothing is said of that.
#[test]
fn what_reviewers_found_is_listed() {
    let mut f = Fixture::commented();
    f.keys(":");
    f.has("NOT READ YET");
    f.lacks("PROBLEMS");
    f.finds("claude", &[UNTESTED, COPIED, OPEN, WRAPS]);
    f.has(" HOLD ");
    f.has("2 problems before this can go in");
    f.has("PROBLEMS  ");
    f.has("by claude, just now");
    f.has("▸ 1 to make simpler");
    f.lacks("Gamma does");
    assert_eq!(f.listed(), ["Wrong", "Unsafe", "Untested", "Simpler"]);
    f.to("Unsafe");
    f.has("claude followed the code to it · just now");
    f.has("It loses work, or crashes.");
    f.has("If it goes in as is: It runs as root.");
    f.keys("jj");
    f.press(Key::Right);
    f.has("▾ 1 to make simpler");
    f.has("Gamma does");
    f.keys("j");
    assert_eq!(f.stake(), "Simpler");
    f.press(Key::Left);
    f.lacks("Gamma does");

    // Beside decisions they come after them, and both are counted.
    let id = f.ask();
    f.answered(id, DECISIONS);
    f.has("3 decisions and 2 problems before this can go in");
    assert_eq!(
        f.listed()[..4],
        ["Customer data", "Existing users", "API", "Wrong"]
    );
}

/// Found by another too, it names both, and what one of them suspected the
/// other may have seen.
#[test]
fn one_found_by_two_names_both() {
    let mut f = Fixture::commented();
    f.finds("codex", &[&WRAPS.replace("ran", "suspects")]);
    f.keys(":j");
    f.has("codex suspected it, and didn't check");
    f.finds("claude", &[WRAPS]);
    assert_eq!(f.listed(), ["Wrong"]);
    f.has("codex and claude ran the code and saw it");
    f.has("by codex and claude, just now");
}

/// A fix of one goes in its own thread, as the user's reply, and says what
/// came of it as the agent answered: `not so` and a fix settle it, and
/// what it couldn't tell doesn't. Taking a fix back leaves what was found.
#[test]
fn a_finding_is_fixed_in_its_thread() {
    let mut f = Fixture::commented();
    f.app.agent_found = true;
    f.finds("codex", &[WRAPS]);
    f.keys(":jf");
    f.press(Key::Enter);
    assert_eq!(f.listed(), ["Wrong ○ to be fixed"]);
    f.has("1 fix to send");
    let thread = [
        (
            "codex".to_owned(),
            "A flag above 255 wraps.\n\nIt turns on another one.".to_owned(),
        ),
        ("you".to_owned(), "Fix this.".to_owned()),
    ];
    assert_eq!(f.comments_of("wrong"), thread);
    assert_eq!(purposes(&f), [Some(review::Purpose::Fix)]);
    f.to("Wrong");
    f.keys("u");
    assert_eq!(f.listed(), ["Wrong"]);
    assert_eq!(purposes(&f), [None], "its thread stays");
    f.has("1 problem before this can go in");

    f.keys("fBy the bound");
    f.press(Key::Enter);
    f.keys("S");
    let root = f.root_of("wrong");
    let handoff = f.app.take_handoff().expect("handed over");
    assert_eq!(handoff.what.roots(), std::slice::from_ref(&root));
    f.reached(vec![root.clone()]);
    assert!(
        f.listed()[0].contains("● sent to claude"),
        "{:?}",
        f.listed()
    );
    f.fixer_says(&root, "Couldn't tell. Nothing turns it on.");
    assert_eq!(f.listed(), ["Wrong ? couldn't tell"]);
    f.has("1 problem before this can go in");
    f.fixer_says(&root, "Not so: the caller checks.");
    assert_eq!(f.listed(), ["Wrong ✓ not so"]);
    f.lacks("before this can go in");
    // The fix changes its code, which is no news.
    f.edit(
        "src/flags.rs",
        "pub fn flags(x: u8) {}\nfn alpha(x: u16) {}\n",
    );
    f.fixer_says(&root, "**Fixed, with a test.** It's a u16.");
    assert_eq!(f.listed(), ["Wrong ✓ fixed, with a test"]);
    f.to("Wrong");
    f.lacks("Its code changed");
}

/// After an edit a finding shows its own code: what's in its lines' place,
/// which says once that it changed, and nothing once they're removed or
/// can't be found, which is said instead. Its file opens then at no line
/// that isn't its, and no part of the walkthrough counts it.
#[test]
fn a_finding_shows_its_code_where_it_is_now() {
    let f = Fixture::commented();
    let page = r#"{"title":"Flags","line":"L.","text":"T.","changes":[{"path":"src/flags.rs"}]}"#;
    keep(
        &f.repo,
        &[],
        &format!(r#"{{"what":"W.","pages":[{page}]}}"#),
    );
    let mut f = Fixture::open(f.dir, &[], (160, 40));
    let comments = review::local_file(&f.repo).expect("a file");
    f.app.set_comments(comments.expect("in a repository"));
    f.finds("claude", &[WRAPS]);
    f.keys(":");
    f.has("1 Flags  1 problem");
    f.to("Wrong");
    let changed = "Its code changed since claude read it.";
    f.has("▌   2 +│ fn alpha(x: u8) {}");
    f.lacks(changed);

    let alpha = "fn alpha(x: u8) {}\n";
    let edited = FILES[1].2.replace(alpha, "// Wide.\nfn alpha(x: u16) {}\n");
    f.edit("src/flags.rs", &format!("// Flags.\n{edited}"));
    f.to("Wrong");
    f.has(changed);
    f.has("▌   3 +│ // Wide.");
    f.has("▌   4 +│ fn alpha(x: u16) {}");
    f.lacks("what's there now");
    f.has("1 Flags  1 problem");

    let removed = FILES[1].2.replace(alpha, "");
    for (now, words) in [
        (format!("// Flags.\n{removed}"), "line 2 removed since then"),
        (
            "// Flags.\npub fn flags(x: u8) {}\nfn other() {}\n".to_owned(),
            "line 2 not found any more",
        ),
    ] {
        f.edit("src/flags.rs", &now);
        f.to("Wrong");
        f.has(words);
        f.lacks("▌");
        f.lacks(changed);
        f.lacks("1 Flags  1 problem");
        f.press(Key::Enter);
        assert!(!f.app.overview_shown());
        f.press(Key::Backspace);
    }
}

/// One accepted stays so until its code changes, and one whose thread is
/// resolved isn't listed.
#[test]
fn a_finding_is_accepted_as_a_decision_is() {
    let mut f = Fixture::commented();
    f.finds("claude", &[WRAPS, OPEN]);
    f.keys(":ja");
    assert_eq!(f.listed(), ["Wrong ✓ accepted", "Unsafe"]);
    f.finds("codex", &[WRAPS]);
    assert_eq!(f.listed(), ["Wrong ✓ accepted", "Unsafe"]);
    f.edit(
        "src/flags.rs",
        "pub fn flags(x: u8) {}\nfn alpha(x: u32) {}\n",
    );
    assert_eq!(f.listed(), ["Wrong", "Unsafe"]);
    let comments = f.app.comments.as_ref().expect("there");
    let file = review::read(comments.file()).expect("reads");
    let resolve = |of: &review::Comment| Op::Set {
        target: Target::Id(of.id.clone()),
        change: Box::new(Change {
            resolved: Some(true),
            ..Change::default()
        }),
    };
    let ops = file.comments.iter().map(resolve).collect();
    review::apply(comments.file(), ops).expect("resolves");
    f.reloads();
    f.lacks("PROBLEMS");
}

/// A note is in the finding's thread, and can be its fix or be removed.
#[test]
fn a_note_on_a_finding_is_in_its_thread() {
    let mut f = Fixture::commented();
    f.app.agent_found = true;
    f.finds("claude", &[WRAPS]);
    f.keys(":jcWhy a u8?");
    f.press(Key::Enter);
    f.has("your comment: Why a u8?");
    assert_eq!(purposes(&f), [Some(review::Purpose::Note)]);
    f.keys("u");
    f.lacks("Why a u8?");
    assert_eq!(purposes(&f), [None]);
    f.keys("cUse a u16");
    f.press(Key::Enter);
    f.keys("f");
    assert_eq!(f.listed(), ["Wrong ○ to be fixed"]);
    assert_eq!(f.comments_of("wrong")[1].1, "Use a u16");
}

/// Taking a fix back takes only that: what the user wrote before it stays and
/// is their comment again, on a finding and on a decision.
#[test]
fn a_fix_taken_back_leaves_the_comment_before() {
    let mut f = Fixture::commented();
    f.app.agent_found = true;
    f.finds("claude", &[WRAPS]);
    f.keys(":jcUse a u16");
    f.press(Key::Enter);
    f.keys("f");
    assert_eq!(f.listed(), ["Wrong ○ to be fixed"]);
    f.to("Wrong");
    f.keys("u");
    assert_eq!(f.listed(), ["Wrong"]);
    f.has("your comment: Use a u16");
    assert_eq!(purposes(&f), [Some(review::Purpose::Note)]);
    f.keys("u");
    f.lacks("Use a u16");
    assert_eq!(purposes(&f), [None], "what was found is");

    let mut f = Fixture::judged();
    f.app.agent_found = true;
    f.keys("jcKeep it");
    f.press(Key::Enter);
    f.keys("f");
    f.to("Customer data");
    f.keys("u");
    f.has("your comment: Keep it");
    assert_eq!(f.listed()[0], "Customer data");
}

/// `f` on the change takes what's found with the decisions, at once.
#[test]
fn all_are_fixed_at_once_with_the_decisions() {
    let mut f = Fixture::judged();
    f.app.agent_found = true;
    f.finds("claude", &[WRAPS, UNTESTED]);
    f.keys("gf");
    f.has("fix all 5? enter sends");
    f.press(Key::Enter);
    let handoff = f.app.take_handoff().expect("handed over");
    assert_eq!(handoff.what.roots().len(), 5);
    assert!(f.listed().iter().all(|of| of.contains("to be fixed")));
    f.keys("gu");
    let comments = f.app.comments.as_ref().expect("there");
    let file = review::read(comments.file()).expect("reads");
    assert_eq!(file.comments.len(), 2, "only what was found is left");
}

/// Past the first ten, what's found is in the fold.
#[test]
fn many_findings_are_folded() {
    let mut f = Fixture::commented();
    let found: Vec<String> = (0..12)
        .map(|n| WRAPS.replace("wraps", &format!("wraps {n}")))
        .collect();
    let found: Vec<&str> = found.iter().map(String::as_str).collect();
    f.app.resize(160, 60);
    f.keys(":");
    f.finds("claude", &found);
    f.has("12 problems before this can go in");
    f.has("wraps 9.");
    f.lacks("wraps 10.");
    f.has("▸ 2 more");
}
