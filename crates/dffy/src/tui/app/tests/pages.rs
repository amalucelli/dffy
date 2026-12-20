//! The walkthrough's pages in the outline.

use super::overview::Fixture;
use super::support::*;
use crate::review::groups::walkthrough::tests::keep;

mod lens;

/// `src/flags.rs` with a declaration changed, a function gone and one new,
/// which `src/main.rs` uses, with lines outside its functions, then a test
/// and a README.
const FILES: [(&str, &str, &str); 4] = [
    ("README.md", "# demo\n", "# demo\n\nMore.\n"),
    (
        "src/flags.rs",
        "fn flags() {}\nfn gone() {}\n",
        "fn flags(x: u8) {}\npub fn early_flags() {}\n",
    ),
    (
        "src/main.rs",
        "fn main() {}\n",
        "setup!();\n\nfn main() {\n    flags::early_flags();\n}\n",
    ),
    ("tests/api.rs", "fn api() {}\n", "fn api() { 1; }\n"),
];

/// A page: its title, and the changes it names, each `path` or `path id`.
type Titled<'a> = (&'a str, &'a [&'a str]);

const PAGES: [Titled; 2] = [
    (
        "Read flags early",
        &[
            "src/flags.rs function:flags",
            "src/flags.rs function:early_flags",
            "src/main.rs function:main",
        ],
    ),
    ("Words", &["README.md"]),
];

/// `pages` as an agent gives them.
fn given(pages: &[Titled]) -> String {
    let pages = pages.iter().map(|(title, names)| {
        let names = names.iter().map(|name| match name.split_once(' ') {
            Some((path, id)) => format!(r#"{{"path":"{path}","id":"{id}"}}"#),
            None => format!(r#"{{"path":"{name}"}}"#),
        });
        let names: Vec<String> = names.collect();
        format!(
            r#"{{"title":"{title}","line":"it's of {title}","text":"Because of {title}.","changes":[{}]}}"#,
            names.join(",")
        )
    });
    let pages: Vec<String> = pages.collect();
    format!(
        r#"{{"what":"Flags come early.","pages":[{}]}}"#,
        pages.join(",")
    )
}

impl Fixture {
    /// A viewer of `files`, with these pages kept of them, in the outline.
    fn paged(files: &[(&str, &str, &str)], pages: &[Titled]) -> Self {
        let f = Self::with(files, &[], (120, 24));
        keep(&f.repo, &[], &given(pages));
        Self::reopened(f.dir)
    }

    fn reopened(dir: std::rc::Rc<tempfile::TempDir>) -> Self {
        let mut f = Self::open(dir, &[], (120, 24));
        let comments = review::local_file(&f.repo).expect("a file");
        f.app.set_comments(comments.expect("in a repository"));
        f.keys("::");
        f.quiet();
        f
    }

    /// The tree's panel, its rows' text.
    fn panel(&mut self) -> Vec<String> {
        (screen(&mut self.app).lines())
            .map(|l| {
                let row: String = l.chars().take(32).collect();
                row.trim_start_matches('│').trim().to_owned()
            })
            .collect()
    }

    /// The panel's rows with something on them, under its title.
    fn rows(&mut self) -> Vec<String> {
        (self.panel().into_iter().skip(1))
            .filter(|row| !row.is_empty() && !row.starts_with('└') && *row != "«")
            .filter(|row| !row.contains("───"))
            .collect()
    }

    /// The status bar's message goes.
    fn quiet(&mut self) {
        self.app.message = None;
        self.app.dirty = true;
    }

    /// The diff's columns of the screen.
    fn diff(&mut self) -> String {
        (screen(&mut self.app).lines())
            .map(|l| l.chars().skip(34).collect::<String>().trim_end().to_owned() + "\n")
            .collect()
    }

    /// The change the panel's selection is on.
    fn held(&self) -> Option<String> {
        self.app.tree.definition().map(|of| of.1)
    }
}

/// Pages fold and unfold, with their changes as marks, names and files, the
/// file with its folder where the name alone is another's too; those on none
/// are last, by file, the code open and the rest folded. Every change is
/// somewhere.
#[test]
fn every_change_is_on_a_page_or_not_covered() {
    let mut f = Fixture::paged(&FILES, &PAGES);
    f.keys("GlGlgjjlkl");
    assert_eq!(
        f.rows(),
        [
            "claude · 2h ago",
            "▼ 1 Read flags early",
            "M flags flags.rs",
            "A early_flags flags.rs",
            "b main main.rs",
            "▼ 2 Words",
            "M README.md",
            // What `gone` was is the lines that took its place, on the first
            // page.
            "▼ Not covered",
            "M src/main.rs",
            "· other lines",
            "▼ Tests (1)",
            "M tests/api.rs",
            "b api",
        ]
    );
}

/// Where two files have one name, a change says which folder its file is in.
#[test]
fn files_of_one_name_say_their_folder() {
    let files = [
        ("src/handler.rs", "fn a() {}\n", "fn a() { 1; }\n"),
        ("tests/handler.rs", "fn b() {}\n", "fn b() { 1; }\n"),
        ("src/fresh/alone.rs", "fn c() {}\n", "fn c() { 1; }\n"),
    ];
    let names = [
        "src/handler.rs function:a",
        "tests/handler.rs function:b",
        "src/fresh/alone.rs function:c",
    ];
    let mut f = Fixture::paged(&files, &[("All", &names)]);
    f.keys("gjl");
    let rows = f.rows();
    assert_eq!(
        rows[2..5],
        ["b a src/handler.rs", "b b tests/handler.rs", "b c alone.rs"]
    );
}

/// On a page's row the diff shows its first change under a box with what the
/// agent says of it, as on each change in that file. The file's threads and
/// the text box come under it.
#[test]
fn a_page_is_explained_at_the_top_of_its_first_file() {
    let mut f = Fixture::paged(&FILES, &PAGES);
    f.keys("gj");
    insta::assert_snapshot!(f.diff());
    let explained = |f: &mut Fixture, title: &str| {
        let says = format!("Because of {title}.");
        f.diff().contains(&says)
    };
    f.keys("l");
    for _ in 0..2 {
        f.keys("j");
        assert!(explained(&mut f, "Read flags early"), "{}", f.diff());
    }
    f.keys("j");
    assert_eq!(f.app.doc.document.pos.file, 2, "src/main.rs");
    assert!(
        !explained(&mut f, "Read flags early"),
        "at its first file alone"
    );
    f.press(Key::Esc);
    f.press(Key::Esc);
    f.press(Key::Tab);
    f.keys("j");
    assert!(explained(&mut f, "Words"), "{}", f.diff());
    f.keys("j");
    assert!(!f.diff().contains("Because of"), "on those on no page");
    f.keys("k`");
    assert!(!f.diff().contains("Because of"), "{}", f.diff());
    f.keys("`");
    assert!(explained(&mut f, "Words"), "{}", f.diff());

    // A comment on the file comes under it, and its box.
    f.press(Key::Tab);
    f.keys("C");
    typed(&mut f.app, "On the file");
    let under = |f: &mut Fixture, text: &str| {
        let shown = f.diff();
        let at = |text: &str| {
            shown
                .find(text)
                .unwrap_or_else(|| panic!("{text}: {shown}"))
        };
        assert!(at("Because of Words.") < at(text));
    };
    under(&mut f, "whole file");
    f.press(Key::Enter);
    under(&mut f, "On the file");
    f.keys("Mm");
    assert!(f.app.doc.focused().is_some(), "m goes past the box");
    f.keys(":");
    let shown = f.diff();
    assert!(
        !shown.contains("Because of") && shown.contains("On the file"),
        "{shown}"
    );
}

/// Pages that come put the cursor on one, and the diff shows it as it does
/// when the cursor is moved there: from the top of its first change's file.
/// The diff is left alone while it has the keys.
#[test]
fn pages_that_come_show_the_one_the_cursor_is_on() {
    let file = |f: &Fixture| f.app.doc.document.pos.file;
    let pages: [Titled; 2] = [
        (
            "Read flags early",
            &[
                "src/flags.rs function:early_flags",
                "src/main.rs function:main",
            ],
        ),
        ("Words", &["README.md"]),
    ];
    for (shown, shows, title) in [
        (3, 1, "Read flags early"),
        (2, 1, "Read flags early"),
        (0, 0, "Words"),
    ] {
        for focused in [true, false] {
            let mut f = Fixture::with(&FILES, &[], (120, 24));
            for _ in 0..shown {
                f.keys("f");
            }
            f.keys("::");
            if !focused {
                f.press(Key::Tab);
                f.keys("j");
            }
            let before = f.app.doc.document.pos;
            keep(&f.repo, &[], &given(&pages));
            f.app.event(Event::WalkthroughFile);
            f.settle();
            assert_eq!(f.rows()[1], "▶ 1 Read flags early (2)");
            if !focused {
                assert_eq!(f.app.doc.document.pos, before);
                continue;
            }
            assert_eq!(file(&f), shows);
            let diff = f.diff();
            assert!(diff.contains(&format!("Because of {title}.")), "{diff}");
        }
    }
}

/// On a narrow screen the pages are over what's said of them: the status bar
/// says which key shows it, and it stays once they're out of the way.
#[test]
fn a_narrow_screen_says_how_to_read_of_a_page() {
    let mut f = Fixture::paged(&FILES, &PAGES);
    f.app.resize(60, 24);
    f.quiet();
    let shown = f.status();
    assert!(shown.contains("tab explains it"), "{shown}");
    assert!(shown.contains("enter opens it"), "{shown}");
    f.press(Key::Tab);
    let shown = screen(&mut f.app);
    assert!(shown.contains("Because of Words."), "{shown}");
    assert!(!shown.contains("Outline"), "{shown}");
}

/// What's said of a page goes while the pages aren't there: the tree hidden,
/// or the comments in its place.
#[test]
fn a_pages_words_go_with_its_panel() {
    let mut f = Fixture::paged(&FILES, &PAGES);
    let explained = |f: &mut Fixture| f.diff().contains("Because of Words.");
    assert!(explained(&mut f));
    f.keys("t");
    assert!(!explained(&mut f), "{}", f.diff());
    f.keys("t");
    assert!(explained(&mut f));
    f.keys("i");
    assert!(!explained(&mut f), "{}", f.diff());
    f.keys("i");
    assert!(explained(&mut f), "{}", f.diff());
}

/// The title says how many files are still read, if only one: its changes
/// aren't among the pages' yet.
#[test]
fn the_title_says_how_many_files_are_left_to_read() {
    let mut f = Fixture::paged(&FILES, &PAGES);
    f.app.doc.document.reread(1);
    f.app.read_uses();
    let pass = f.app.take_outline_pass().expect("a pass");
    assert_eq!(pass.len(), 1);
    assert!(f.panel()[0].contains("reading 1 file "), "{:?}", f.panel());
    f.app.read_uses();
    f.settle();
    assert!(!f.panel()[0].contains("reading"), "{:?}", f.panel());
}

/// A change edited since stays on its page, said to be so, the cursor
/// staying on it. A file gone from the diff takes its changes along.
#[test]
fn an_edited_change_stays_on_its_page() {
    let mut f = Fixture::paged(&FILES, &PAGES);
    f.keys("gjljj");
    assert_eq!(f.held().as_deref(), Some("early_flags"));
    let flags = FILES[1].2;
    f.edit(
        "src/flags.rs",
        &flags.replace("early_flags() {}", "early_flags() { 1; }"),
    );
    let rows = f.rows();
    assert_eq!(rows[1], "▼ 1 Read flags early");
    assert!(
        rows[3].starts_with("A early_flags") && rows[3].contains("changed since"),
        "{rows:?}"
    );
    assert_eq!(f.held().as_deref(), Some("early_flags"));
    assert!(f.diff().contains("Because of Read flags early."));
    f.edit("src/flags.rs", flags);
    assert!(!f.rows().concat().contains("changed since"));
    f.edit("README.md", FILES[0].1);
    assert!(!f.rows().concat().contains("Words"), "{:?}", f.rows());
    assert_eq!(f.held().as_deref(), Some("early_flags"));
}

/// The filter keeps the pages' changes by their file, showing them folded or
/// not.
#[test]
fn the_filter_keeps_the_pages_changes_by_file() {
    let mut f = Fixture::paged(&FILES, &PAGES);
    f.keys("/main");
    f.press(Key::Enter);
    assert_eq!(
        f.rows(),
        [
            "claude · 2h ago",
            "▼ 1 Read flags early",
            "b main main.rs",
            "▼ Not covered",
            "M src/main.rs",
            "· other lines",
        ]
    );
    assert_eq!(f.app.doc.document.pos.file, 2, "the first it keeps");
    f.press(Key::Esc);
    // Unfolded for the change selected.
    assert_eq!(
        f.rows()[2..],
        [
            "M flags flags.rs",
            "A early_flags flags.rs",
            "b main main.rs",
            "▶ 2 Words (1)",
            "▶ Not covered (2)",
        ]
    );
}

/// The diff's keys move the selection to a row of the file shown: its
/// page's, folded, or its change's.
#[test]
fn the_pages_follow_the_diff() {
    let mut f = Fixture::paged(&FILES, &PAGES);
    f.press(Key::Tab);
    f.keys("fFF");
    assert_eq!(f.app.doc.document.pos.file, 0);
    assert!(f.diff().contains("Because of Words."), "{}", f.diff());
    f.keys("f");
    assert!(
        f.diff().contains("Because of Read flags early."),
        "{}",
        f.diff()
    );
    f.keys("ff");
    assert_eq!(f.app.doc.document.pos.file, 3);
    assert_eq!(
        f.app.tree.item(),
        Some(Item::Page {
            open: false,
            file: 2,
            line: None
        }),
        "Not covered"
    );
    assert!(!f.diff().contains("Because of"), "{}", f.diff());
}

/// What an agent says may hold anything: it's drawn as text.
#[test]
fn an_agents_words_are_drawn_as_text() {
    let mut f = Fixture::paged(&FILES, &[("\\u001b[31mred\\nline", &["README.md"])]);
    let grid = f.app.screen.text();
    assert!(!grid.contains('\u{1b}'));
    assert!(f.rows()[1].starts_with("▶ 1 ^[[31mred"), "{:?}", f.rows());
}

/// Unchanged code in a file of the diff: its row leaves the diff where it is,
/// `enter` shows every line of it, and `esc` goes back to the part.
#[test]
fn unchanged_code_in_the_diff_shows_whole() {
    let body = |first: &str| {
        let rest: Vec<String> = (2..=90).map(|n| format!("// {n}\n")).collect();
        format!("{first}\n{}", rest.concat())
    };
    let (old, new) = (body("// 1"), body("// one"));
    let f = Fixture::with(&[("a.rs", &old, &new)], &[], (120, 40));
    let page = r#"{"title":"Part","line":"L.","text":"Its words.","changes":[
        {"path":"a.rs","start":1,"end":1},
        {"path":"a.rs","start":40,"end":51,"unchanged":true}]}"#;
    keep(
        &f.repo,
        &[],
        &format!(r#"{{"what":"W.","pages":[{page}]}}"#),
    );
    let mut f = Fixture::open(f.dir, &[], (120, 40));
    f.keys("::gjlj");
    let before = f.app.doc.document.pos;
    f.keys("j");
    assert_eq!(f.app.tree.item(), Some(Item::Beside), "{}", f.screen());
    assert_eq!(f.app.doc.document.pos, before);
    f.press(Key::Enter);
    let shown = f.diff();
    for line in 40..=51 {
        assert!(shown.contains(&format!("// {line}")), "{line}:\n{shown}");
    }
    assert!(f.status().contains("esc part"), "{}", f.status());
    f.press(Key::Esc);
    assert!(f.status().contains("in Part"), "{}", f.status());
    assert!(f.diff().contains("// one"), "{}", f.diff());
}

/// Code that a page names though the change leaves it alone is a row of its
/// own, said to be unchanged, which opens that file at its line.
#[test]
fn unchanged_code_opens_at_its_line() {
    let f = Fixture::with(&FILES, &[], (120, 24));
    let lines: Vec<String> = (1..=80).map(|n| format!("// {n}\n")).collect();
    std::fs::write(f.dir.path().join("src/near.rs"), lines.concat()).expect("write");
    super::overview::git(f.dir.path(), &["add", "src/near.rs"]);
    super::overview::git(f.dir.path(), &["commit", "-q", "-m", "near"]);
    let page = r#"{"title":"Flags","line":"L.","text":"T.","changes":[
        {"path":"src/flags.rs"},
        {"path":"src/near.rs","start":60,"end":62,"unchanged":true}]}"#;
    let given = format!(r#"{{"what":"W.","pages":[{page}]}}"#);
    keep(&f.repo, &[], &given);
    let mut f = Fixture::reopened(f.dir);
    f.keys("gjl");
    assert_eq!(
        f.rows()[2..4],
        ["M flags.rs src", "· near.rs:60-62 unchanged"]
    );
    f.keys("jj");
    assert!(f.status().contains("unchanged"), "{}", f.status());
    let opened = press(&mut f.app, Key::Enter);
    let Some(Action::OpenOther { path, .. }) = opened else {
        panic!("{opened:?}");
    };
    assert_eq!(path, "src/near.rs");
}

/// Opened from a part's diagram on the overview, `esc` goes back there. Where
/// the file can't be opened the overview stays, with why, and the file opened
/// later by itself shows from its top.
#[test]
fn unchanged_code_opened_from_the_overview_goes_back_there() {
    let f = Fixture::with(&FILES, &[], (120, 50));
    let lines: Vec<String> = (1..=80).map(|n| format!("// {n}\n")).collect();
    let near = f.dir.path().join("src/near.rs");
    std::fs::write(&near, lines.concat()).expect("write");
    super::overview::git(f.dir.path(), &["add", "src/near.rs"]);
    super::overview::git(f.dir.path(), &["commit", "-q", "-m", "near"]);
    let page = r#"{"title":"Flags","line":"L.","text":"T.","changes":[
        {"path":"src/flags.rs"},
        {"path":"src/near.rs","start":60,"end":62,"unchanged":true}],
        "diagram":{"boxes":[{"label":"Near","path":"src/near.rs","start":60,"end":62,"unchanged":true}]}}"#;
    let given = format!(r#"{{"what":"W.","pages":[{page}]}}"#);
    keep(&f.repo, &[], &given);
    for found in [true, false] {
        let mut f = Fixture::open(std::rc::Rc::clone(&f.dir), &[], (120, 50));
        f.keys(":gjl");
        let opened = press(&mut f.app, Key::Enter);
        let Some(Action::OpenOther { path, at, side }) = opened else {
            panic!("{opened:?}\n{}", f.screen());
        };
        let path = path.as_ref();
        let is = f.repo.side_at(at, path).expect("reads");
        if found {
            f.app.other_found(path, side, Ok(is));
            f.settle();
            assert!(f.diff().contains("// 60"), "{}", f.screen());
            assert!(f.status().contains("esc overview"), "{}", f.status());
            f.press(Key::Esc);
            assert!(f.app.overview_shown(), "{}", f.screen());
            continue;
        }
        f.app.other_found(path, side, Ok(None));
        f.settle();
        assert!(f.app.overview_shown(), "{}", f.screen());
        let status = f.status();
        assert!(status.contains("src/near.rs isn't in"), "{status}");
        f.press(Key::Esc);
        f.keys("q");
        f.app.other_found(path, side, Ok(is));
        f.settle();
        assert!(f.diff().contains("│ // 1 "), "{}", f.screen());
        assert!(!f.status().contains("esc overview"), "{}", f.status());
    }
}

/// A tap on the row of who wrote the pages does what `enter` does.
#[test]
fn a_tap_on_the_author_shows_the_overview() {
    let mut f = Fixture::paged(&FILES, &PAGES);
    assert!(!f.app.overview_shown());
    let (x, y) = cell_of(&mut f.app, "claude · ");
    f.app.event(Event::Input(Input::Click { x, y }));
    f.app.event(Event::Input(Input::Release { x, y }));
    f.settle();
    assert!(f.app.overview_shown(), "{}", f.screen());
}

/// Pages written again leave open what was: the parts, and what none covers
/// with its kinds of files.
#[test]
fn what_was_unfolded_stays_so_with_other_pages() {
    let mut f = Fixture::paged(&FILES, &PAGES);
    f.keys("GlGl");
    let open = ["▼ Not covered", "▼ Tests (1)"];
    let shows = |f: &mut Fixture| {
        let rows = f.rows();
        open.iter()
            .all(|row| rows.iter().any(|of| of.starts_with(row)))
    };
    assert!(shows(&mut f), "{:?}", f.rows());
    keep(&f.repo, &[], &given(&PAGES[..1]));
    f.walkthrough_written();
    f.settle();
    assert!(shows(&mut f), "{:?}", f.rows());
    assert!(!f.screen().contains("2 Words"));
}

/// What none covers opens on what changed since it was read among the files
/// that are listed: not by a place that counts one that's gone.
#[test]
fn what_changed_is_told_by_the_files_there_are() {
    let files = [
        ("a.rs", "fn a() {}\n", "fn a() { 1; }\n"),
        ("b.rs", "fn b() {}\n", "fn b() { 1; }\n"),
        ("c.rs", "fn c() {}\n", "fn c() { 1; }\n"),
    ];
    let mut f = Fixture::paged(&files, &[("One", &["c.rs"])]);
    f.keys("Gv");
    f.edit("b.rs", "fn b() { 2; }\n");
    let first = |f: &Fixture| f.app.tree.first_changed(&tree::LensOf::Rest);
    assert_eq!(first(&f), Some(1), "{}", f.app.screen.text());
    f.edited("a.rs", "fn a() {}\n");
    assert_eq!(first(&f), None, "not until they're sorted again");
    f.settle();
    assert_eq!(first(&f), Some(0));
}

/// Files of one name in folders of one name have as much of their path as
/// tells them apart.
#[test]
fn a_file_is_called_by_as_much_as_tells_it() {
    let (was, now) = ("fn a() {}\n", "fn a() { 1; }\n");
    let files = [
        ("crates/a/src/lib.rs", was, now),
        ("crates/b/src/lib.rs", was, now),
        ("crates/b/src/one.rs", was, now),
        ("lib.rs", was, now),
        ("x/one.rs", was, now),
    ];
    let names: Vec<String> = (files.iter())
        .map(|(path, ..)| format!("{path} function:a"))
        .collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut f = Fixture::paged(&files, &[("All", &names)]);
    f.keys("gjl");
    let rows = f.rows();
    assert_eq!(
        rows[2..7],
        [
            "b a a/src/lib.rs",
            "b a b/src/lib.rs",
            "b a src/one.rs",
            "b a lib.rs",
            "b a x/one.rs"
        ]
    );
}
