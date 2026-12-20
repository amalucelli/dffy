use super::overview::{Fixture, git};
use super::support::*;
use crate::review::groups::walkthrough::tests::keep;

/// Three pages of the fixture's changes: one with a diagram of a definition
/// it names and a whole file, one of a test, and one of what's in no diff
/// of it. `src/main.rs` is covered but for its `mod` line, and the README
/// not at all.
const PAGES: &str = r#"{
  "what": "The demo now starts on its own. It reads its flags as numbers.",
  "pages": [
    {
      "title": "Starting up",
      "line": "it runs without being told to",
      "text": "Running it was two steps and is one.",
      "changes": [
        {"path": "src/fresh/mod.rs"},
        {"path": "src/flags.rs", "id": "function:flags"},
        {"path": "src/main.rs", "id": "function:main"},
        {"path": "src/fresh/more.rs"}
      ],
      "diagram": {
        "boxes": [
          {"label": "Main", "path": "src/main.rs", "id": "function:main"},
          {"label": "Flags", "path": "src/flags.rs", "id": "function:flags"}
        ],
        "arrows": [["Main", "Flags"]]
      }
    },
    {
      "title": "Flags are numbers",
      "line": "so that they can be counted",
      "text": "Each takes a number.",
      "changes": [{"path": "src/flags.rs"}, {"path": "tests/api.rs"}]
    },
    {
      "title": "Elsewhere",
      "line": "in none of this",
      "text": "It went in before.",
      "changes": [{"path": "src/gone.rs"}]
    }
  ]
}"#;

/// The viewer opened on what's uncommitted, with [`PAGES`] kept of it.
fn walked(size: (usize, usize)) -> Fixture {
    let f = Fixture::new();
    keep(&f.repo, &[], PAGES);
    Fixture::open(f.dir, &[], size)
}

fn has(f: &mut Fixture, texts: &[&str]) {
    let shown = f.screen();
    for text in texts {
        assert!(shown.contains(text), "{text}:\n{shown}");
    }
}

fn hasnt(f: &mut Fixture, texts: &[&str]) {
    let shown = f.screen();
    for text in texts {
        assert!(!shown.contains(text), "{text}:\n{shown}");
    }
}

/// The change the panel's selection is on.
fn on(f: &Fixture) -> Option<String> {
    f.app.tree.definition().map(|of| of.1)
}

/// The status bar says that there's one and the key to it, and the page opens
/// on the first of its parts. A page that the diff has nothing of isn't
/// listed, and what none covers is counted.
#[test]
fn the_overview_opens_on_the_walkthrough() {
    let mut f = walked((120, 50));
    let said = "claude wrote a walkthrough of this change · : shows it";
    assert!(f.status().contains(said), "{}", f.status());
    f.keys(":");
    has(
        &mut f,
        &[
            "NOT REVIEWED YET     R  has an agent list what there's to decide",
            "The demo now starts on its own.",
            "IN 2 PARTS",
            "by claude",
            "▸ 1 Starting up",
            "  2 Flags are numbers",
            "Running it was two steps and is one.",
            "│   4 files ",
            "│ Main ├──▶│ Flags │",
            "NOT COVERED  1 code file · 1 of docs",
        ],
    );
    hasnt(&mut f, &["Elsewhere"]);
    f.press(Key::Esc);
    assert!(!f.app.overview_shown());
}

/// Backticks around code are drawn nowhere: not in the list, what a part
/// says, its diagram, the outline or the status bar.
#[test]
fn backticks_are_never_drawn() {
    let f = Fixture::new();
    let page = r#"{"title":"`main` starts","line":"it calls `start`","text":"It's `main` that calls it.",
        "changes":[{"path":"src/main.rs"}],
        "diagram":{"boxes":[{"label":"`main`","path":"src/main.rs"}]}}"#;
    let given = format!(r#"{{"what":"`main` starts things, `unclosed","pages":[{page}]}}"#);
    keep(&f.repo, &[], &given);
    let mut f = Fixture::open(f.dir, &[], (120, 50));
    f.keys(":");
    has(
        &mut f,
        &[
            "main starts things, `unclosed",
            "1 main starts",
            "it calls start",
            "It's main that calls it.",
            "│ main │",
        ],
    );
    f.keys(":");
    for size in [(120, 50), (60, 24)] {
        f.app.resize(size.0, size.1);
        f.app.dirty = true;
        has(&mut f, &["1 main starts"]);
        hasnt(&mut f, &["`main`", "`start`"]);
    }
    f.app.resize(120, 50);
    f.keys("gj");
    f.press(Key::Enter);
    f.press(Key::Esc);
    has(&mut f, &["in main starts"]);
}

/// `enter` on a part is at its first change in the diff, its words over it,
/// and `esc` there is back on the part. A box of its diagram opens at its own
/// change, and so does what's not covered.
#[test]
fn a_part_opens_in_the_diff_and_esc_comes_back() {
    let mut f = walked((120, 50));
    f.keys(":j");
    f.press(Key::Enter);
    assert_eq!(f.app.pane, Pane::Diff);
    has(
        &mut f,
        &[
            "Walkthrough",
            "Each takes a number.",
            "2 changes in Flags are numbers",
        ],
    );
    assert!(f.status().contains("esc overview"), "{}", f.status());
    f.press(Key::Esc);
    assert!(f.app.overview_shown() && f.app.lens.is_none());
    has(&mut f, &["▸ 2 Flags are numbers"]);

    f.keys("kl");
    f.press(Key::Right);
    f.press(Key::Enter);
    assert_eq!(on(&f).as_deref(), Some("flags"), "{}", f.screen());
    has(&mut f, &["2/4 in Starting up"]);
    f.press(Key::Esc);
    f.press(Key::Esc);
    f.keys("jj");
    has(&mut f, &["▸ NOT COVERED", "README.md"]);
    f.press(Key::Enter);
    has(&mut f, &["in Not covered"]);
}

/// The status bar has `enter` on the way back from a diagram's box and after
/// `n` on what's not covered, which it acts on too.
#[test]
fn enter_is_said_wherever_it_opens() {
    let mut f = walked((120, 50));
    f.keys(":l");
    f.press(Key::Esc);
    for then in ["", "jj", "n"] {
        f.keys(then);
        f.app.message = None;
        f.app.dirty = true;
        let status = f.status();
        assert!(
            status.contains("enter opens it in the diff"),
            "{then}: {status}"
        );
    }
}

/// With nothing read yet, the overview says that some of the code is other
/// than what the walkthrough was written on.
#[test]
fn words_older_than_the_code_are_said_to_be() {
    let mut f = walked((120, 50));
    f.keys(":");
    hasnt(&mut f, &["changed since"]);
    f.edit("src/flags.rs", "fn flags() -> u64 {\n    12\n}\n");
    has(
        &mut f,
        &["not all up to date", "changed since claude wrote this"],
    );
    f.app.resize(160, 50);
    let full = "IN 2 PARTS  some changed since claude wrote this";
    has(&mut f, &[full]);
    f.keys("v");
    hasnt(&mut f, &["not all up to date", full]);
}

/// A page opens at the top of its first file, where its words are. With its
/// first change further down than another, it's on none until `n` goes to it,
/// and with all of them on screen there's nothing to go to.
#[test]
fn n_goes_to_what_isnt_on_screen() {
    let f = Fixture::new();
    let page = r#"{"title":"Last first","line":"L.","text":"T.","changes":[
        {"path":"src/flags.rs","id":"function:delta"},
        {"path":"src/flags.rs","id":"function:flags"}]}"#;
    let given = format!(r#"{{"what":"W.","pages":[{page}]}}"#);
    keep(&f.repo, &[], &given);
    for (height, after) in [(50, "2/2  that's all of it"), (14, "1/2 in Last first")] {
        let mut f = Fixture::open(std::rc::Rc::clone(&f.dir), &[], (120, height));
        f.keys(":");
        f.press(Key::Enter);
        has(&mut f, &["│ T.", "2 changes in Last first"]);
        f.keys("n");
        has(&mut f, &[after]);
        if height == 14 {
            assert_eq!(on(&f).as_deref(), Some("delta"));
        }
    }
}

/// The outline has the pages where a diff has some, and `` ` `` goes to the
/// files' outline and back. What's changed is under its page in its own
/// order, and what's on none under its kind, code open and the rest folded.
#[test]
fn the_outline_has_the_pages() {
    let mut f = walked((120, 50));
    f.keys("::");
    let rows: Vec<String> = f
        .screen()
        .lines()
        .skip(1)
        .map(|row| row.chars().skip(1).take(30).collect::<String>())
        .map(|row| row.trim().to_owned())
        .take_while(|row| !row.contains('─'))
        .filter(|row| !row.is_empty())
        .collect();
    insta::assert_snapshot!(rows.join("\n"));
    f.keys("`");
    hasnt(&mut f, &["1 Starting up"]);
    f.keys("`");
    has(&mut f, &["1 Starting up"]);
}

/// One that arrives while the viewer is open is said, shows on the page
/// that's open, and goes when it's deleted. An edit to what a page names
/// leaves it there, and says so.
#[test]
fn a_walkthrough_comes_and_goes_while_it_is_open() {
    let mut f = Fixture::new();
    f.keys(":");
    has(&mut f, &["Nobody has described these changes yet."]);
    keep(&f.repo, &[], PAGES);
    f.app.event(Event::WalkthroughFile);
    f.settle();
    has(
        &mut f,
        &["IN 2 PARTS", "claude wrote a walkthrough of this change"],
    );
    hasnt(&mut f, &["Nobody has described"]);
    let file = f.dir.path().join(".git/dffy/walkthrough.json");
    std::fs::remove_file(file).expect("removes");
    f.app.event(Event::WalkthroughFile);
    f.settle();
    has(&mut f, &["Nobody has described these changes yet."]);
    hasnt(&mut f, &["IN 2 PARTS"]);
}

/// After a commit it's still the branch's: the range shows it whole, and
/// what's left uncommitted only the pages it has some of, if any.
#[test]
fn a_walkthrough_stays_after_a_commit() {
    let f = walked((120, 50));
    git(f.dir.path(), &["add", "src/flags.rs"]);
    git(f.dir.path(), &["commit", "-q", "-m", "flags"]);
    let mut some = Fixture::open(std::rc::Rc::clone(&f.dir), &[], (120, 50));
    some.keys(":");
    has(
        &mut some,
        &["3 files · 3 of 4 in this diff", "2 Flags are numbers"],
    );
    git(f.dir.path(), &["add", "-A"]);
    git(f.dir.path(), &["commit", "-q", "-m", "the rest"]);
    let mut all = Fixture::open(std::rc::Rc::clone(&f.dir), &["HEAD~2.."], (120, 50));
    all.keys(":");
    has(
        &mut all,
        &["│   4 files ", "NOT COVERED  1 code file · 1 of docs"],
    );

    // Other work on the branch is none of it.
    std::fs::write(f.dir.path().join("README.md"), "# other\n").expect("write");
    let mut other = Fixture::open(f.dir, &[], (120, 50));
    assert!(
        !other.status().contains("walkthrough"),
        "{}",
        other.status()
    );
    other.keys(":");
    has(&mut other, &["Nobody has described these changes yet."]);
}
