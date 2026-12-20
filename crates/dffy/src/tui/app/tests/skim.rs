//! What shows of the changes: everything, all but tests, or declarations.

use super::overview::Fixture;
use super::support::*;
use crate::review::groups::walkthrough::tests::keep;

const BODY: &str = "    one();\n    two();\n    three();\n    four();\n    five();\n    six();\n";

/// Code with a new function, one edited and tests, a file of tests, and code
/// in a language other than Rust.
fn files() -> [(&'static str, String, String); 4] {
    let edited = |n: u8| format!("pub fn edited() {{\n    kept();\n    old({n});\n}}\n");
    let tests =
        "\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn works() {\n        made();\n    }\n}\n";
    [
        (
            "src/a.rs",
            edited(1),
            format!(
                "{}\n/// Makes one.\npub fn made() {{\n{BODY}}}\n\npub fn short() {{\n    one();\n}}\n{tests}",
                edited(2)
            ),
        ),
        (
            "src/b.go",
            String::new(),
            format!("package b\n\n// Build builds.\nfunc Build() {{\n{BODY}}}\n"),
        ),
        (
            "tests/api.rs",
            String::new(),
            format!("#[test]\nfn api() {{\n{BODY}}}\n"),
        ),
        (
            "z.rs",
            "fn z() {}\n".to_owned(),
            "fn z() { 1; }\n".to_owned(),
        ),
    ]
}

fn skimmed(size: (usize, usize)) -> Fixture {
    let files = files();
    let files: Vec<_> = (files.iter())
        .map(|(path, old, new)| (*path, &old[..], &new[..]))
        .collect();
    let mut f = Fixture::with(&files, &[], size);
    f.app.view = View::Unified;
    f.app.relayout();
    f.settle();
    f
}

/// The folds on screen, as their rows read.
fn folds(f: &mut Fixture) -> Vec<String> {
    let shown = f.screen();
    let rows = shown.lines().filter_map(|row| {
        let at = row
            .find("── ")
            .filter(|at| !row[..*at].contains(['┌', '└']))?;
        Some(
            row[at..]
                .trim_end_matches(['│', '┃', '█', '▐', ' '])
                .to_owned(),
        )
    });
    rows.collect()
}

/// Each press shows less: the tests in a file fold to a row and a file of
/// tests whole, then the bodies of new functions too, never an edit. The
/// status bar names the level, the title counts what shows, and it all shows
/// again.
#[test]
fn the_key_goes_through_the_levels() {
    let mut f = skimmed((120, 44));
    assert_eq!(folds(&mut f), [""; 0]);
    f.keys("3");
    f.shows(&["no tests", "pub fn made", "six();"]);
    assert_eq!(folds(&mut f), ["── 7 test lines · x shows them ──"]);
    f.shows(&["+16 -1 of +23 -1"]);
    f.keys("3");
    f.app.message = None;
    f.app.dirty = true;
    f.shows(&[
        " declarations ",
        "/// Makes one.",
        "pub fn made() {",
        "old(2)",
        "pub fn short",
    ]);
    assert_eq!(
        folds(&mut f),
        ["── 6 lines · x shows them ──", "── 7 test lines ──"]
    );
    assert!(!f.screen().contains("six();"), "{}", f.screen());
    // Another language.
    f.keys("f");
    f.shows(&["// Build builds.", "func Build() {"]);
    assert_eq!(folds(&mut f), ["── 6 lines · x shows them ──"]);
    f.keys("f");
    assert_eq!(folds(&mut f), ["── 9 test lines · x shows them ──"]);
    f.keys("3");
    f.shows(&["fn api() {", "six();"]);
    assert_eq!(folds(&mut f), [""; 0]);
    assert!(!f.status().contains("declarations"), "{}", f.status());
}

/// `n` goes past the folds, but for the one that stands for a whole file,
/// and `x` and a click open one and fold it again.
#[test]
fn n_stops_at_no_fold_but_a_files() {
    let mut f = skimmed((120, 12));
    f.keys("33");
    let mut seen = Vec::new();
    for _ in 0..12 {
        let pos = f.app.doc.document.pos;
        seen.push((pos.file, f.app.doc.fold_at(pos).is_some()));
        f.keys("n");
    }
    seen.dedup();
    let on_fold: Vec<_> = seen.iter().filter(|(_, fold)| *fold).collect();
    assert_eq!(on_fold, [&(2, true)], "{seen:?}");
    assert!(seen.iter().any(|(file, _)| *file == 3), "{seen:?}");

    let mut f = skimmed((120, 44));
    f.keys("33x");
    f.shows(&["── 6 lines below · x folds them ──", "six();"]);
    f.keys("x");
    assert!(!f.screen().contains("six();"));
    let (x, y) = cell_of(&mut f.app, "7 test lines");
    f.app.event(Event::Input(Input::Click { x, y }));
    f.app.event(Event::Input(Input::Release { x, y }));
    f.shows(&["── 7 test lines below", "fn works() {"]);
}

/// `x` acts on the first fold on screen, whose row says so, with unchanged
/// lines left out above it too.
#[test]
fn x_opens_the_fold_that_says_so() {
    let far = "// far\n".repeat(30);
    let old = format!("fn top() {{\n    1;\n}}\n\n{far}\n// end\n");
    let body = |name: &str| format!("fn {name}() {{\n{BODY}}}\n\n");
    let new = format!(
        "fn top() {{\n    2;\n}}\n\n{far}\n{}{}// end\n",
        body("made"),
        body("more")
    );
    let mut f = Fixture::with(&[("a.rs", &old, &new)], &[], (120, 44));
    f.keys("33");
    f.shows(&["unchanged lines"]);
    let fold = "── 6 lines · x shows them ──";
    assert_eq!(folds(&mut f), [fold, "── 6 lines ──"]);
    f.keys("x");
    f.shows(&["six();", "unchanged lines"]);
    f.keys("x");
    assert_eq!(folds(&mut f), [fold, "── 6 lines ──"]);
}

/// Nothing is worked out until the level asks for it, then only of the files
/// near the one shown, and folding what was whole keeps the line at the top.
#[test]
fn nothing_is_worked_out_at_everything() {
    let mut f = skimmed((120, 8));
    let skims = |f: &mut Fixture| {
        f.app.dirty = true;
        f.app.draw();
        let jobs = f.app.jobs().into_iter();
        jobs.filter(|job| matches!(job, Job::Skim(_))).count()
    };
    assert_eq!(skims(&mut f), 0);
    f.keys("jjjjjjjjjj");
    let top = f.app.doc.top_lines();
    press(&mut f.app, Key::Char('3'));
    assert!(skims(&mut f) > 0);
    let counts = |f: &Fixture| f.app.doc.document.shown_counts(0).expect("diffed").added;
    assert_eq!(counts(&f), 23, "whole until then");
    f.settle();
    assert_eq!(skims(&mut f), 0);
    assert_eq!(counts(&f), 16);
    assert_eq!(f.app.doc.top_lines(), top);
    f.keys("33");
    assert_eq!(skims(&mut f), 0);
}

/// Nothing folded is staged or discarded unseen: the first press opens the
/// folds of what it takes and says so, and the next takes it, a discard
/// asking as ever. The key held down goes no further, another key forgets
/// it, and with nothing folded left one press does.
#[test]
fn what_folds_shows_before_it_goes() {
    let shows = |f: &mut Fixture| f.screen().contains("six();");
    for (key, verb) in [('A', "stages"), ('D', "discards")] {
        let mut f = skimmed((160, 44));
        f.keys("33");
        f.app.set_uncommitted(Some(Uncommitted::Plain));
        assert!(!shows(&mut f));
        let says = format!("13 more lines go with this, shown now · {key} again {verb} all 24");
        for _ in 0..3 {
            assert_eq!(press(&mut f.app, Key::Char(key)), None, "held");
            assert!(f.status().contains(&says), "{}", f.status());
            assert!(shows(&mut f), "{}", f.screen());
            assert!(f.screen().contains("fn works() {"), "{}", f.screen());
        }
        let (diff, picked) = match again(&mut f.app, key) {
            Some(Action::EditLines { diff, picked, .. }) if key == 'A' => (diff, picked),
            Some(Action::PlanDiscard { diff, picked }) => (diff, picked),
            other => panic!("{other:?}"),
        };
        assert_eq!(
            picked.changed(&diff),
            Picked::hunk(&diff.hunks[0]).changed(&diff)
        );
        if key == 'D' {
            let plan = super::staging::planned(&diff, &picked);
            f.app.event(Event::Planned(Ok(plan)));
            let asks = note(&mut f.app).unwrap_or_default();
            assert!(asks.starts_with("discard 24 lines at lines 3-"), "{asks}");
        }

        let mut f = skimmed((160, 44));
        f.keys("33");
        f.app.set_uncommitted(Some(Uncommitted::Plain));
        assert_eq!(press(&mut f.app, Key::Char(key)), None);
        f.keys("jk");
        assert!(!f.status().contains("again"), "{}", f.status());
        assert!(shows(&mut f), "they stay open");
        assert!(press(&mut f.app, Key::Char(key)).is_some(), "all shows");
    }
}

/// The second press takes what the first one said, also after the diff was
/// read again. Where it says something else by then, nothing is taken.
#[test]
fn a_second_press_takes_only_what_was_said() {
    for (edits, takes) in [(false, true), (true, false)] {
        let mut f = skimmed((160, 44));
        f.keys("33");
        f.app.set_uncommitted(Some(Uncommitted::Plain));
        assert_eq!(press(&mut f.app, Key::Char('A')), None);
        let path = f.app.doc.document.files()[0].change().path.to_string();
        let file = f.dir.path().join(&path);
        let mut text = std::fs::read_to_string(file).expect("reads");
        if edits {
            text = text.replace("six();", "seven();");
        }
        f.edit(&path, &text);
        let taken = again(&mut f.app, 'A');
        assert_eq!(
            matches!(taken, Some(Action::EditLines { .. })),
            takes,
            "{taken:?}"
        );
        if !takes {
            let status = f.status();
            let says = "it changed since, so nothing is staged: look at it again";
            assert!(status.contains(says), "{status}");
        }
    }
}

/// A press that may be the first held down does it once no other follows.
#[test]
fn a_second_press_settles() {
    let mut f = skimmed((160, 44));
    f.keys("33");
    f.app.set_uncommitted(Some(Uncommitted::Plain));
    press(&mut f.app, Key::Char('A'));
    let age = |f: &mut Fixture, by| {
        let unfolded = f.app.armed.unfolded.as_mut().expect("said");
        unfolded.again.age(Duration::from_millis(by));
    };
    age(&mut f, 500);
    assert_eq!(press(&mut f.app, Key::Char('A')), None);
    age(&mut f, 300);
    assert!(f.app.deadline().is_some_and(|at| at <= Instant::now()));
    let staged = f.app.event(Event::Tick);
    assert!(
        matches!(staged, Some(Action::EditLines { .. })),
        "{staged:?}"
    );
}

/// Lines selected that fold after are shown before they go too: a new
/// function's first line isn't staged without its body.
#[test]
fn a_selection_takes_nothing_folded_unseen() {
    let mut f = skimmed((160, 44));
    f.app.set_uncommitted(Some(Uncommitted::Plain));
    let (x, y) = cell_of(&mut f.app, "pub fn made() {");
    let (_, to) = cell_of(&mut f.app, "pub fn short() {");
    f.app.event(Event::Input(Input::Click { x, y }));
    f.app.event(Event::Input(Input::Drag { x, y: to }));
    f.app.event(Event::Input(Input::Release { x, y: to }));
    f.app.skims.level = config::Shows::Declarations;
    f.settle();
    assert!(!f.screen().contains("six();"), "{}", f.screen());
    assert!(f.app.doc.selection.is_some());
    assert_eq!(press(&mut f.app, Key::Char('A')), None);
    let says = "6 more lines go with this, shown now · A again stages all 10";
    assert!(f.status().contains(says), "{}", f.status());
    let Some(Action::EditLines { diff, picked, .. }) = again(&mut f.app, 'A') else {
        panic!("A stages");
    };
    assert_eq!(picked.changed(&diff), 10);
}

/// The level is the one that was left as dffy starts again, and the command
/// panel has it with its values.
#[test]
fn the_level_is_a_setting() {
    let mut f = skimmed((120, 44));
    f.keys("3");
    let remembered = f.app.take_remembered(true);
    assert!(
        remembered
            .iter()
            .any(|(key, value)| *key == "shows" && value == "no-tests"),
        "{remembered:?}"
    );
    f.keys(" /shows");
    f.shows(&["3    What shows ‹ no-tests ›"]);
}

/// What folds goes with an edit of the file, and a search counts what's in
/// folds apart.
#[test]
fn an_edit_and_a_search_go_by_the_folds() {
    let mut f = skimmed((120, 44));
    f.keys("33");
    let (path, _, new) = &files()[0];
    f.edit(path, &format!("// top\n{new}"));
    f.shows(&["// top"]);
    assert_eq!(folds(&mut f).len(), 2, "{}", f.screen());
    f.keys("/");
    typed(&mut f.app, "one();");
    f.press(Key::Enter);
    let status = f.status();
    assert!(status.contains("1 more in folds"), "{status}");
}

/// A page says which lines are its own: its tests show, and only the bodies
/// of its new functions fold, which its end says. A part named by its lines
/// shows them.
#[test]
fn a_page_shows_its_tests_and_folds_its_bodies() {
    let page = r#"{"title":"Tests","line":"L.","text":"T.","changes":[
        {"path":"src/a.rs","id":"function:works"},{"path":"src/a.rs","id":"function:made"},
        {"path":"src/b.go","start":5,"end":7}]}"#;
    let f = skimmed((120, 44));
    keep(
        &f.repo,
        &[],
        &format!(r#"{{"what":"W.","pages":[{page}]}}"#),
    );
    let mut f = Fixture::open(f.dir, &[], (120, 44));
    f.keys("3:");
    f.press(Key::Enter);
    f.shows(&["fn works() {", "six();"]);
    f.keys("3");
    f.app.message = None;
    f.app.dirty = true;
    f.shows(&["fn works() {", "pub fn made() {", " declarations "]);
    let shown = folds(&mut f);
    assert!(
        shown.iter().any(|row| row.starts_with("── 6 lines")),
        "{shown:?}"
    );
    assert!(!f.screen().contains("six();"), "{}", f.screen());
    f.keys("n");
    f.shows(&["one();", "three();"]);
    f.keys("n");
    let status = f.status();
    let end = "that's all of it · 1 body folded · n again marks it read";
    assert!(status.contains(end), "{status}");
}
