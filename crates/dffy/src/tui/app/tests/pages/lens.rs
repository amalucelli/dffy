use super::*;
use crate::tui::worker;
use dffy_core::document::Side as On;
use dffy_core::git::{Edit, Picked};

const KEPT: &str = "// k1\n// k2\n// k3\n// k4\n// k5\n// k6\n// k7\n// k8\n// k9\n";

/// Three files: in `src/a.rs`, one hunk has `first` edited and `extra`
/// added, another `second` edited and `last` added; `src/b.rs` has `main`
/// edited; `src/c.rs` is added.
fn files() -> [(&'static str, String, String); 3] {
    [
        (
            "src/a.rs",
            format!(
                "fn first() {{\n    let a = 1;\n}}\n\n{KEPT}\nfn second() {{\n    let b = 3;\n}}\n"
            ),
            format!(
                "fn first() {{\n    let a = 10;\n}}\n\nfn extra() {{\n    7;\n    8;\n}}\n\n{KEPT}\n\
                 fn second() {{\n    let b = 30;\n}}\n\nfn last() {{\n    9;\n}}\n"
            ),
        ),
        (
            "src/b.rs",
            "fn main() {\n    old();\n}\n".to_owned(),
            "fn main() {\n    first();\n}\n".to_owned(),
        ),
        ("src/c.rs", String::new(), "fn alone() {}\n".to_owned()),
    ]
}

const FIRSTS: &[&str] = &["src/a.rs function:first", "src/b.rs function:main"];
const OTHERS: &[&str] = &["src/a.rs function:extra", "src/a.rs function:second"];

/// [`files`] on two pages, `last` and `alone` on none, with the first page
/// selected.
fn sorted() -> Fixture {
    of(&[("Firsts", FIRSTS), ("Others", OTHERS)])
}

/// [`files`] on `pages`, the first selected.
fn of(pages: &[Titled]) -> Fixture {
    let files = files();
    let files: Vec<_> = (files.iter())
        .map(|(path, old, new)| (*path, &old[..], &new[..]))
        .collect();
    let mut f = Fixture::paged(&files, pages);
    f.keys("gj");
    f.quiet();
    f
}

/// Opens the page selected and goes to its first change.
fn enter(f: &mut Fixture) {
    f.press(Key::Enter);
    f.keys("j");
    f.press(Key::Enter);
}

/// [`sorted`] with the first page open as a lens, the keys on the diff.
fn opened() -> Fixture {
    let mut f = sorted();
    enter(&mut f);
    f
}

/// Where the panel's row of `title` has it.
fn row_cell(f: &mut Fixture, title: &str) -> (u16, u16) {
    let shown = f.screen();
    let at = shown.lines().enumerate().skip(1).find_map(|(y, row)| {
        let panel = row.trim_start_matches('│').split('│').next()?;
        Some((panel[..panel.find(title)?].chars().count() + 1, y))
    });
    let (x, y) = at.unwrap_or_else(|| panic!("{title}:\n{shown}"));
    let at = |n: usize| u16::try_from(n).expect("on screen");
    (at(x), at(y))
}

/// A press and a release on a part's row, so many columns into its `title`.
fn tap_row(f: &mut Fixture, title: &str, right: u16) {
    let (x, y) = row_cell(f, title);
    tap_at(f, (x + right, y));
}

/// A press and a release on `text`, so many columns into it.
fn tap(f: &mut Fixture, text: &str, right: u16) {
    let (x, y) = cell_of(&mut f.app, text);
    tap_at(f, (x + right, y));
}

fn tap_at(f: &mut Fixture, (x, y): (u16, u16)) {
    f.app.event(Event::Input(Input::Click { x, y }));
    f.app.event(Event::Input(Input::Release { x, y }));
    f.settle();
}

/// The diff's rows with something on them, less the frame.
fn code(f: &mut Fixture) -> Vec<String> {
    let shown = f.diff();
    let rows = shown.lines().skip(1);
    rows.take_while(|row| !row.ends_with('┘'))
        .map(|row| row.trim_end_matches(['│', '┃', '█']).trim().to_owned())
        .filter(|row| !row.is_empty() && !row.contains("claude"))
        .collect()
}

/// The folds on screen, as their rows read.
fn folds(f: &mut Fixture) -> Vec<String> {
    let mut rows = code(f);
    rows.retain(|row| row.starts_with("──"));
    rows
}

fn title(f: &mut Fixture) -> String {
    f.diff().lines().next().unwrap_or_default().to_owned()
}

fn shows(f: &mut Fixture, text: &str) -> bool {
    f.diff().contains(text)
}

/// `enter` on a change of a page goes to it in the diff, the changes that
/// aren't the page's folded. `n` goes through the page's, from one file to
/// another, its row selected, and stays on the last, saying so. The panel
/// and the title count what shows of what there is.
#[test]
fn a_page_opens_as_a_lens() {
    let mut f = opened();
    assert_eq!(f.app.pane, Pane::Diff);
    let status = f.status();
    assert!(status.contains("1/2 in Firsts"), "{status}");
    assert!(status.contains("esc shows all"), "{status}");
    assert!(f.panel()[0].contains("2 of 3 files"), "{:?}", f.panel());
    assert!(
        title(&mut f).contains("+2 -1 of +11 -2"),
        "{}",
        title(&mut f)
    );
    assert_eq!(
        folds(&mut f),
        ["── 10 other changed lines · x shows them ──"]
    );
    assert!(shows(&mut f, "let a = 10"));
    assert!(!shows(&mut f, "fn extra") && !shows(&mut f, "let b = 30"));
    // The panel has its changes, on the one the diff is on.
    assert_eq!(f.rows()[1], "▼ 1 Firsts");
    assert_eq!(f.held().as_deref(), Some("first"));

    f.keys("n");
    let status = f.status();
    assert!(status.contains("2/2 in Firsts"), "{status}");
    assert!(status.contains("→ now in src/b.rs"), "{status}");
    f.keys("F");
    assert!(!f.status().contains("now in"), "{}", f.status());
    f.keys("f");
    assert_eq!(f.app.doc.document.pos.file, 1);
    assert_eq!(f.held().as_deref(), Some("main"));
    let before = f.app.doc.document.pos;
    f.keys("n");
    let status = f.status();
    assert!(status.contains("that's all of it"), "{status}");
    assert_eq!(f.app.doc.document.pos, before);
    f.keys("F");
    assert_eq!(f.app.doc.document.pos.file, 0);
    assert!(f.status().contains("1/2 in Firsts"), "{}", f.status());
    f.keys("f");
    assert_eq!(f.app.doc.document.pos.file, 1);
    f.keys("f");
    assert_eq!(f.app.doc.document.pos.file, 1, "c.rs has none of it");
    assert!(
        f.status().contains("that's the last file"),
        "{}",
        f.status()
    );
}

/// Two changes of a part with the same name in the same file have what each is
/// in beside them, and one that's alone in that hasn't.
#[test]
fn what_its_in_tells_one_from_another() {
    let code = |n: u8| {
        let of = |name: &str| {
            format!(
                "struct {name};\n\nimpl {name} {{\n    fn allowed() {{\n        {n};\n    }}\n}}\n\n"
            )
        };
        format!(
            "{}{}fn alone() {{\n    {n};\n}}\n",
            of("Plugin"),
            of("Host")
        )
    };
    let files = [("a.rs", &*code(1), &*code(2))];
    let names: &[&str] = &[
        "a.rs method:Plugin:allowed",
        "a.rs method:Host:allowed",
        "a.rs function:alone",
    ];
    let mut f = Fixture::paged(&files, &[("Who", names)]);
    f.keys("gj");
    f.press(Key::Enter);
    let panel = f.panel().join("\n");
    for text in ["Plugin", "Host", "alone"] {
        assert!(panel.contains(text), "{text}:\n{panel}");
    }
}

/// File view with a part open starts at the part's first change, turned on
/// there or before it opened, and the others' changes have a dim bar.
#[test]
fn file_view_is_of_the_part_thats_open() {
    let far = "// far\n".repeat(60);
    let code =
        |n: u8| format!("fn top() {{\n    {n};\n}}\n\n{far}\nfn low() {{\n    {n}{n};\n}}\n");
    let files = [("a.rs", code(1), code(2))];
    let files: Vec<_> = (files.iter())
        .map(|(path, old, new)| (*path, &old[..], &new[..]))
        .collect();
    let pages: &[Titled] = &[("Low", &["a.rs function:low"])];
    let bars = |f: &mut Fixture| {
        f.screen();
        let dim = f.app.theme.style(Role::Dim);
        let grid = f.app.screen.shown_grid();
        let rows = (0..grid.height()).filter_map(|y| {
            let text = grid.row_text(y);
            let is = |of: &str| text.contains(of).then(|| of.to_owned());
            let code = is(" 2;").or_else(|| is(" 22;"))?;
            let bar = grid.row(y).iter().find(|cell| cell.text() == "┃")?;
            Some((code, bar.style() == dim))
        });
        rows.collect::<Vec<_>>()
    };
    for first in [false, true] {
        let mut f = Fixture::paged(&files, pages);
        if first {
            f.press(Key::Tab);
            f.keys("l");
            f.press(Key::Tab);
        }
        f.keys("gj");
        f.press(Key::Enter);
        f.press(Key::Tab);
        if !first {
            f.keys("l");
        }
        assert_eq!(bars(&mut f), [(" 22;".to_owned(), false)], "{}", f.diff());
        f.keys("g");
        assert_eq!(bars(&mut f), [(" 2;".to_owned(), true)], "{}", f.diff());
    }
}

/// With a part open the status bar says what reads on until that was pressed,
/// and the command panel has it first, and after it what `v` does where the
/// keys are.
#[test]
fn what_reads_on_is_said_until_its_known() {
    let mut f = opened();
    assert!(
        f.status().contains("n reads on · esc shows all"),
        "{}",
        f.status()
    );
    let here = |f: &mut Fixture| {
        let (title, entries) = f.app.command_entries();
        let first = entries.into_iter().take(2);
        let first = first.map(|of| format!("{} {}", of.direct.unwrap_or(of.key), of.label));
        (title, first.collect::<Vec<_>>())
    };
    let says = |rows: [&str; 2]| ("In this part".to_owned(), rows.map(str::to_owned).to_vec());
    assert_eq!(here(&mut f), says(["n Read on", "v Select lines"]));
    f.press(Key::Tab);
    assert_eq!(here(&mut f), says(["n Read on", "v Mark read"]));
    f.press(Key::Tab);
    f.keys("n");
    let status = f.status();
    assert!(
        status.contains("esc shows all") && !status.contains("reads on"),
        "{status}"
    );
    f.keys(" ");
    f.shows(&["In this part", "  Read on", "  Select lines"]);
}

/// A page's row is a folder's: `enter`, `l` or a tap unfolds it and shows
/// its changes alone, the keys staying in the panel, and again folds it,
/// with the lens on until something ends it. The status bar says what the
/// key does. `j` goes through the changes, each showing, and `enter` or a
/// tap on one goes into the diff at it.
#[test]
fn a_pages_row_opens_as_a_folder_does() {
    let opens: [fn(&mut Fixture); 3] = [
        |f| f.press(Key::Enter),
        |f| f.keys("l"),
        |f| tap(f, " 1 Firsts", 8),
    ];
    for open in opens {
        let mut f = sorted();
        assert!(f.status().contains("enter opens it"), "{}", f.status());
        open(&mut f);
        assert_eq!(f.rows()[1], "▼ 1 Firsts");
        assert_eq!(f.app.pane, Pane::Tree);
        assert!(f.panel()[0].contains("2 of 3 files"), "{:?}", f.panel());
        assert!(shows(&mut f, "let a = 10") && !shows(&mut f, "fn extra"));
        let status = f.status();
        assert!(status.contains("enter folds it · esc diff"), "{status}");
        open(&mut f);
        assert_eq!(f.rows()[1], "▶ 1 Firsts (2)");
        assert!(f.app.lens.is_some(), "it stays on");
        open(&mut f);
        f.keys("jj");
        assert_eq!(f.app.pane, Pane::Tree);
        assert_eq!(f.app.doc.document.pos.file, 1, "it shows");
        assert!(f.status().contains("enter reads it"), "{}", f.status());
        f.press(Key::Enter);
        assert_eq!(f.app.pane, Pane::Diff);
        assert!(f.status().contains("2/2 in Firsts"), "{}", f.status());
    }
    let mut f = sorted();
    f.keys("l");
    tap(&mut f, "main", 0);
    assert_eq!(f.app.pane, Pane::Diff);
    assert_eq!(f.app.doc.document.pos.file, 1);
}

/// Folding the row of the page that shows moves nothing in the diff, and
/// neither does unfolding it with its words at the top, whether its first
/// change is on the screen with them or further down.
#[test]
fn folding_a_pages_row_moves_nothing() {
    let folds: [fn(&mut Fixture); 3] = [
        |f| f.press(Key::Enter),
        |f| f.keys("h"),
        |f| tap(f, " 1 Far", 6),
    ];
    let opens: [fn(&mut Fixture); 3] = [
        |f| f.press(Key::Enter),
        |f| f.keys("l"),
        |f| tap(f, " 1 Far", 6),
    ];
    let far = "// far\n".repeat(60);
    let new = format!("fn near() {{}}\n\n{far}\nfn first() {{\n    1;\n}}\n");
    // Too many before them to have theirs diffed as dffy opens.
    let before: Vec<String> = (0..30).map(|i| format!("a{i}.rs")).collect();
    let mut files: Vec<_> = (before.iter())
        .map(|path| (&path[..], "fn a() {}\n", "fn a() { 1; }\n"))
        .collect();
    files.push(("src/a.rs", "", &new[..]));
    files.push(("src/b.rs", "fn b() {}\n", "fn b() { 1; }\n"));
    // The first of its changes is further down than its second, or is at the
    // top of the file.
    let further: &[&str] = &[
        "src/a.rs function:first",
        "src/a.rs function:near",
        "src/b.rs function:b",
    ];
    let whole: &[&str] = &["src/a.rs", "src/b.rs"];
    for (names, height) in [(further, 40), (further, 8), (whole, 40), (whole, 8)] {
        for from_overview in [false, true] {
            for (how, (fold, open)) in folds.into_iter().zip(opens).enumerate() {
                let mut f = Fixture::paged(&files, &[("Far", names)]);
                f.app.resize(120, height);
                if from_overview {
                    f.keys(":");
                    f.keys(":");
                    f.settle();
                    f.press(Key::Enter);
                    f.settle();
                    f.press(Key::Tab);
                } else {
                    f.keys("gj");
                    open(&mut f);
                }
                let at = format!("{} {height} {from_overview} {how}", names[0]);
                assert!(shows(&mut f, "Because of Far."), "{at}:\n{}", f.screen());
                let before = f.app.doc.document.pos;
                for (what, act) in [("fold", fold), ("unfold", open), ("fold", fold)] {
                    f.app.clicks = None;
                    act(&mut f);
                    f.quiet();
                    assert_eq!(f.app.doc.document.pos, before, "{what} {at}");
                    assert!(shows(&mut f, "Because of Far."), "{}", f.screen());
                }
            }
        }
    }
}

/// With a page's row selected its words are what shows: unfolded again with
/// its lens on and the diff somewhere else, and gone up to from one of its
/// changes.
#[test]
fn a_pages_row_shows_its_words() {
    let mut f = sorted();
    f.press(Key::Enter);
    f.press(Key::Enter);
    f.press(Key::Tab);
    f.keys("n");
    assert_eq!(f.app.doc.document.pos.file, 1);
    f.press(Key::Tab);
    f.keys("gj");
    f.press(Key::Enter);
    assert!(shows(&mut f, "Because of Firsts."), "{}", f.screen());

    f.keys("jj");
    assert!(!shows(&mut f, "Because of Firsts."), "{}", f.screen());
    f.keys("h");
    assert!(f.app.tree.on_page());
    assert!(shows(&mut f, "Because of Firsts."), "{}", f.screen());
}

/// Where the panel and the diff are before a click: on another part, on a
/// change of the one clicked or of another, and in the diff of a part that
/// the overview opened, each with the part clicked folded or not.
fn places() -> Vec<(String, Fixture)> {
    let long = "    0;\n".repeat(60);
    let deep = format!("fn near() {{\n{long}}}\n\nfn first() {{\n    1;\n}}\n");
    let files = [
        ("src/a.rs", "", &deep[..]),
        ("src/b.rs", "fn b() {}\n", "fn b() { 1; }\n"),
        ("src/c.rs", "", "fn c() {}\nfn d() {}\n"),
    ];
    let pages: &[Titled] = &[
        ("One", &["src/b.rs function:b"]),
        (
            "Two",
            &["src/a.rs function:near", "src/a.rs function:first"],
        ),
    ];
    let mut out = Vec::new();
    for open in [false, true] {
        let fixture = || {
            let mut f = Fixture::paged(&files, pages);
            f.keys("gjj");
            if open {
                f.keys("l");
            }
            f
        };
        let mut another = fixture();
        another.keys("gj");
        another.press(Key::Enter);
        let mut own = fixture();
        own.keys("l");
        own.press(Key::Tab);
        own.keys("n");
        if !open {
            own.press(Key::Tab);
            own.keys("hh");
            own.press(Key::Tab);
        }
        let mut others = fixture();
        others.keys("gjlj");
        others.press(Key::Enter);
        let mut overview = fixture();
        overview.keys("::");
        overview.settle();
        overview.press(Key::Enter);
        let mut add = |from: &str, mut f: Fixture| {
            f.settle();
            f.quiet();
            f.app.clicks = None;
            out.push((format!("{from}, open: {open}"), f));
        };
        add("another", another);
        add("its own", own);
        add("another's", others);
        add("overview", overview);
    }
    out
}

/// A click on the title of a part that isn't the row selected selects it,
/// unfolds it and shows its words at the top of its first file, and never
/// folds it. What no part covers is the same, dffy's words for it. On the
/// one selected a click folds and unfolds it, the diff staying.
#[test]
fn a_click_on_a_parts_title_shows_it() {
    for (from, mut f) in places() {
        for (title, words, file) in [
            (" 2 Two", "Because of Two.", 0),
            (
                " Not covered",
                "What none of the parts is about: 1 code file",
                2,
            ),
            (" 1 One", "Because of One.", 1),
            (" 2 Two", "Because of Two.", 0),
        ] {
            f.app.clicks = None;
            tap_row(&mut f, title, 4);
            let at = format!("{title} from {from}:\n{}", f.screen());
            let row = |f: &mut Fixture, sign: &str| {
                f.rows()
                    .iter()
                    .any(|row| row.starts_with(&format!("{sign} {}", title.trim_start())))
            };
            assert!(row(&mut f, "▼"), "unfolded: {at}");
            assert!(shows(&mut f, words), "{words}: {at}");
            assert_eq!(f.app.doc.document.pos.file, file, "{at}");
            assert_eq!(f.app.pane, Pane::Tree, "{at}");
            let pos = f.app.doc.document.pos;
            for sign in ["▶", "▼"] {
                f.app.clicks = None;
                tap_row(&mut f, title, 4);
                assert!(row(&mut f, sign), "{sign} {at}");
                assert_eq!(f.app.doc.document.pos, pos, "{sign} {at}");
            }
        }
    }
}

/// A click on the sign of a part's row folds or unfolds it and no more: the
/// selection and the diff stay, but for a change selected in what folds,
/// whose part's row is selected then.
#[test]
fn a_click_on_a_fold_sign_moves_nothing() {
    for (from, mut f) in places() {
        for title in ["2 Two", "Not covered"] {
            for _ in 0..2 {
                let sign = |f: &mut Fixture| {
                    let mut rows = f.rows().into_iter();
                    let row = rows.find(|row| row.contains(title));
                    row.unwrap_or_default().chars().next()
                };
                let (was, pos) = (sign(&mut f), f.app.doc.document.pos);
                let (selected, lens) = (f.app.tree.lens_here(), f.app.lens_of());
                // Any click takes the mark of the line gone to away, and the
                // status bar is the panel's after it.
                let diff = |f: &mut Fixture| {
                    let shown = f.diff().replace('❯', " ");
                    let (rows, _) = shown.trim_end().rsplit_once('\n').expect("rows");
                    rows.to_owned()
                };
                let shown = diff(&mut f);
                let (x, y) = row_cell(&mut f, title);
                f.app.event(Event::Input(Input::Click { x: x - 2, y }));
                f.app.event(Event::Input(Input::Release { x: x - 2, y }));
                f.settle();
                let at = format!("{title} from {from}:\n{}", f.screen());
                assert_ne!(sign(&mut f), was, "{at}");
                assert_eq!(f.app.doc.document.pos, pos, "{at}");
                assert_eq!(f.app.lens_of(), lens, "{at}");
                assert_eq!(diff(&mut f), shown, "{at}");
                let now = f.app.tree.lens_here();
                assert_eq!(
                    now.as_ref().map(|(of, _)| of),
                    selected.as_ref().map(|(of, _)| of),
                    "{at}"
                );
                let folded_over = was == Some('▼')
                    && selected
                        .as_ref()
                        .is_some_and(|(of, on)| on.is_some() && title.contains(&of.title()));
                if folded_over {
                    assert!(f.app.tree.on_page(), "{at}");
                } else {
                    assert_eq!(now, selected, "{at}");
                }
            }
        }
    }
}

/// Moving onto a part's row shows its words, from a change deep in a long
/// file too, and `enter` there folds and unfolds it.
#[test]
fn the_keys_show_a_parts_words_from_deep_in_a_file() {
    for up in ["k", "h"] {
        let (_, mut f) = places().remove(0);
        f.app.clicks = None;
        tap(&mut f, " 2 Two", 4);
        f.keys("jj");
        assert!(!shows(&mut f, "Because of Two."), "{}", f.screen());
        f.keys(if up == "k" { "kk" } else { "h" });
        assert!(f.app.tree.on_page());
        assert!(shows(&mut f, "Because of Two."), "{up}:\n{}", f.screen());
        let pos = f.app.doc.document.pos;
        for sign in ["▶ 2 Two", "▼ 2 Two"] {
            f.press(Key::Enter);
            assert!(f.rows().iter().any(|row| row.starts_with(sign)));
            assert_eq!(f.app.doc.document.pos, pos);
        }
        f.keys("G");
        while !f.rows().iter().any(|row| row.starts_with("▶ Not covered")) {
            f.keys("h");
        }
        f.keys("kG");
        assert!(
            shows(&mut f, "What none of the parts is about"),
            "{}",
            f.screen()
        );
    }
}

/// `esc` in the panel gives the keys to the diff and leaves the lens on.
#[test]
fn esc_in_the_panel_leaves_the_lens_on() {
    let mut f = sorted();
    f.press(Key::Enter);
    f.press(Key::Esc);
    assert_eq!(f.app.pane, Pane::Diff);
    assert!(f.app.lens.is_some());
    assert!(f.status().contains("esc shows all"), "{}", f.status());
    f.press(Key::Esc);
    assert!(f.app.lens.is_none());
}

/// Where the panel covers the diff, a page opens in it too, and `enter` on a
/// change closes it.
#[test]
fn a_panel_over_the_diff_closes_for_a_change() {
    let mut f = sorted();
    f.app.resize(60, 24);
    f.press(Key::Enter);
    assert!(f.app.tree_shown && f.app.lens.is_some());
    assert!(f.status().contains("enter folds it"), "{}", f.status());
    f.keys("j");
    f.press(Key::Enter);
    assert!(!f.app.tree_shown);
    assert!(f.status().contains("1/2 in Firsts"), "{}", f.status());
}

/// What an agent says of a page is at the top of its first file alone, not
/// again in its others.
#[test]
fn a_pages_words_are_at_its_first_file() {
    let mut f = sorted();
    f.press(Key::Enter);
    assert!(shows(&mut f, "Because of Firsts."), "{}", f.diff());
    f.keys("jj");
    assert_eq!(f.app.doc.document.pos.file, 1);
    assert!(!shows(&mut f, "Because of Firsts."), "{}", f.diff());
}

/// While a lens is on, the panel's moves go through it, switch it for
/// another page's or for what's on none, and end it on the row that's in
/// neither. With none on they open none.
#[test]
fn moves_in_the_panel_take_the_lens_along() {
    let mut f = sorted();
    f.keys("j");
    assert!(f.app.lens.is_none());
    f.keys("k");
    f.press(Key::Enter);
    f.keys("jj");
    assert_eq!(f.held().as_deref(), Some("main"));
    assert_eq!(f.app.doc.document.pos.file, 1);
    f.keys("j");
    assert_eq!(f.app.pane, Pane::Tree);
    assert!(f.panel()[0].contains("1 of 3 files"), "{:?}", f.panel());
    f.press(Key::Tab);
    assert!(f.status().contains("2 changes in Others"), "{}", f.status());
    assert!(shows(&mut f, "fn extra") && !shows(&mut f, "let a = 10"));
    f.press(Key::Tab);
    f.keys("G");
    f.press(Key::Tab);
    let status = f.status();
    assert!(status.contains("2 changes in Not covered"), "{status}");
    assert!(shows(&mut f, "fn last"), "{}", f.diff());
    f.press(Key::Tab);
    f.keys("g");
    assert!(f.app.lens.is_none());
    assert!(
        f.status().contains("the whole diff again"),
        "{}",
        f.status()
    );
    assert!(!f.panel()[0].contains(" of "), "{:?}", f.panel());
}

/// `esc` in the diff ends the lens once nothing nearer is left to back out
/// of, the line at the top staying there.
#[test]
fn esc_ends_the_lens_last() {
    let mut f = opened();
    f.keys("v");
    assert!(!f.status().contains("esc shows all"), "{}", f.status());
    f.press(Key::Esc);
    assert!(f.app.lens.is_some() && f.app.doc.selection.is_none());
    f.keys("/");
    typed(&mut f.app, "let");
    f.press(Key::Enter);
    f.press(Key::Esc);
    assert!(f.app.lens.is_some() && f.app.search.is_none());

    let mut f = sorted();
    f.keys("j");
    enter(&mut f);
    f.app.resize(120, 8);
    f.keys("nn");
    assert!(f.status().contains("2/2 in Others"), "{}", f.status());
    let top = f.app.doc.top_lines();
    assert!(top[1].is_some_and(|line| line > 10), "{}", f.diff());
    f.press(Key::Esc);
    assert!(f.app.lens.is_none());
    assert_eq!(f.app.doc.top_lines(), top);
    assert!(
        f.status().contains("the whole diff again"),
        "{}",
        f.status()
    );
    assert_eq!(folds(&mut f), Vec::<String>::new());
    assert_eq!(f.app.doc.document.places(), []);
}

/// `backspace` goes back to the view left, the lens it was in or the whole
/// diff.
#[test]
fn back_goes_to_the_lens_it_left() {
    let mut f = sorted();
    f.press(Key::Tab);
    f.keys("f");
    f.press(Key::Tab);
    f.keys("gjlj");
    f.press(Key::Enter);
    assert!(f.app.lens.is_some());
    f.press(Key::Tab);
    // Others, then the change of it that's second.
    f.keys("jjljj");
    f.press(Key::Enter);
    assert!(f.status().contains("2/2 in Others"), "{}", f.status());
    f.press(Key::Backspace);
    f.quiet();
    assert!(f.status().contains("in Firsts"), "{}", f.status());
    assert!(shows(&mut f, "let a = 10") && !shows(&mut f, "fn extra"));
    f.press(Key::Backspace);
    assert!(f.app.lens.is_none(), "{}", f.status());
    assert_eq!(f.app.doc.document.pos.file, 1);
    f.press(Key::Char('\\'));
    f.quiet();
    assert!(f.status().contains("in Firsts"), "{}", f.status());
    assert!(shows(&mut f, "let a = 10") && !shows(&mut f, "fn extra"));
}

/// `x` opens the first fold on screen, whose row stays with the way back,
/// and folds it again.
#[test]
fn x_opens_a_fold_and_folds_it_again() {
    let mut f = opened();
    let before = code(&mut f);
    f.keys("x");
    assert!(shows(&mut f, "fn extra"), "{}", f.diff());
    assert_eq!(
        folds(&mut f),
        ["── 10 other changed lines below · x folds them ──"]
    );
    f.keys("x");
    assert_eq!(code(&mut f), before);

    // From the top of the screen too, where the row stays in sight.
    f.press(Key::Tab);
    f.keys("G");
    f.press(Key::Tab);
    f.app.resize(120, 20);
    f.app.doc.document.top();
    let fold = folds(&mut f);
    assert!(!fold.is_empty(), "{}", f.screen());
    assert!(fold[0].contains("x shows them"), "{fold:?}");
    f.keys("x");
    assert!(
        folds(&mut f)[0].contains("x folds them"),
        "{:?}",
        folds(&mut f)
    );
    f.keys("x");
    assert_eq!(folds(&mut f), fold);
}

/// A click on a fold's row opens it, and on the row it leaves folds it
/// again.
#[test]
fn a_click_opens_a_fold_and_folds_it_again() {
    let mut f = opened();
    let before = code(&mut f);
    tap(&mut f, "other changed", 0);
    assert!(shows(&mut f, "fn extra"), "{}", f.diff());
    assert!(folds(&mut f)[0].contains("x folds them"));
    // Not as a double click.
    f.app.clicks = None;
    tap(&mut f, "other changed", 0);
    assert_eq!(code(&mut f), before);
}

/// What `key` stages, unstages or discards: the lines picked.
fn picks(f: &mut Fixture, key: char) -> Picked {
    f.app.set_uncommitted(Some(Uncommitted::Plain));
    f.app.editing = false;
    match again(&mut f.app, key) {
        Some(Action::EditLines { picked, edit, .. }) => {
            assert_eq!(edit, Edit::Stage);
            picked
        }
        Some(Action::PlanDiscard { picked, .. }) => picked,
        other => panic!("{other:?}"),
    }
}

/// A part of `lines`, counted from 1, of the new side of a file with `old`
/// and `new`, open with the keys on the diff.
fn part_of(old: &str, new: &str, (start, end): (usize, usize)) -> Fixture {
    let files = [("a.rs", old, new), ("kept.txt", "k\n", "k\n")];
    let f = Fixture::with(&files, &[], (160, 24));
    let change = format!(r#"{{"path":"a.rs","start":{start},"end":{end}}}"#);
    let page = format!(r#"{{"title":"One","line":"L.","text":"T.","changes":[{change}]}}"#);
    let given = format!(r#"{{"what":"W.","pages":[{page}]}}"#);
    keep(&f.repo, &[], &given);
    let mut f = Fixture::reopened(f.dir);
    f.app.resize(160, 24);
    f.keys("gj");
    f.press(Key::Enter);
    f.press(Key::Tab);
    f
}

/// Staging and discarding with nothing selected take the page's lines of the
/// hunk and no others, but for the rest of a block that replaced lines the
/// diff can't pair: no new line goes without what it took the place of.
/// Those of no page or another's show and are said first.
#[test]
fn staging_takes_the_pages_lines_and_what_they_replaced() {
    let old = "fn one() {\n    alpha();\n    beta();\n}\n\nfn two() {}\n";
    let new = "fn one() {\n    let x = 9 * 7;\n    while true {}\n}\n\nfn two() {}\n\nfn more() {\n    1;\n}\n";
    let mut f = part_of(old, new, (3, 3));
    for (key, verb) in [('A', "stages"), ('D', "discards")] {
        f.app.set_uncommitted(Some(Uncommitted::Plain));
        f.app.editing = false;
        assert_eq!(press(&mut f.app, Key::Char(key)), None);
        let says = format!("3 more lines go with this, shown now · {key} again {verb} all 4");
        assert!(f.status().contains(&says), "{}", f.status());
        assert!(shows(&mut f, "let x = 9"), "{}", f.diff());
        let picked = picks(&mut f, key);
        assert_eq!((picked.old, picked.new), (vec![1, 2], vec![1, 2]), "{key}");
    }
}

/// What the key does when it's pressed again, and the keys of a question, are
/// never cut: the words before them are.
#[test]
fn the_keys_of_a_question_are_never_cut() {
    let old = "fn one() {\n    alpha();\n    beta();\n}\n";
    let new = "fn one() {\n    let x = 9 * 7;\n    while true {}\n}\n";
    for width in [48, 78, 120] {
        let mut f = part_of(old, new, (3, 3));
        f.app.resize(width, 24);
        f.app.set_uncommitted(Some(Uncommitted::Plain));
        assert_eq!(press(&mut f.app, Key::Char('A')), None);
        let status = f.status();
        assert!(status.contains("A again stages all 4"), "{width}: {status}");
        let asks = format!("discard 4 lines of {}? y/n", "a/long/way/".repeat(12));
        f.app.ask_user(asks, Confirmed::FixAll(Vec::new()), "kept");
        let status = f.status();
        assert!(
            status.contains("discard 4 lines of") && status.contains("? y/n"),
            "{width}: {status}"
        );
    }
}

/// What's only new beside an edit stays out of what the edit's part takes,
/// and the other way around: the diff has the other version of the removed
/// line.
#[test]
fn what_is_only_new_stays_out_of_an_edit() {
    let old = "fn one() { alpha(1); }\n";
    let new = "fn one() { alpha(2); }\nfn more() { let x = 7; }\nfn last() {}\n";
    let mut f = part_of(old, new, (1, 1));
    let picked = picks(&mut f, 'A');
    assert_eq!((picked.old, picked.new), (vec![0], vec![0]));
    let mut f = part_of(old, new, (2, 2));
    let picked = picks(&mut f, 'D');
    assert_eq!((picked.old, picked.new), (vec![], vec![1]));
}

/// Discarding in an untracked file deletes it, with the code of other parts:
/// that shows first.
#[test]
fn an_untracked_files_other_parts_show_before_its_deleted() {
    let new = "fn one() {\n    1;\n}\n\nfn two() {\n    2;\n    3;\n}\n";
    let mut f = part_of("", new, (1, 3));
    assert!(!shows(&mut f, "fn two"), "{}", f.diff());
    f.app.set_uncommitted(Some(Uncommitted::Plain));
    assert_eq!(press(&mut f.app, Key::Char('D')), None);
    let says = "5 more lines go with this, shown now · D again discards all 8";
    assert!(f.status().contains(says), "{}", f.status());
    assert!(shows(&mut f, "fn two"), "{}", f.diff());
    assert_eq!(picks(&mut f, 'D').new.len(), 8);
    f.app.editing = false;
    assert_eq!(
        picks(&mut f, 'A').new,
        [0, 1, 2],
        "staging takes the part's"
    );
}

/// The lines of no page or another's that show stay out too: one alone among
/// the page's, which never folds, and those of a fold opened with `x`. In
/// file view they're the same.
#[test]
fn staging_goes_by_the_parts_lines_and_not_by_what_shows() {
    let new = "fn one() {\n    a();\n    b();\n    c();\n}\n";
    let page = |lines: &str| {
        format!(
            r#"{{"what":"W.","pages":[{{"title":"One","line":"L.","text":"T.","changes":[{lines}]}}]}}"#
        )
    };
    let given = page(r#"{"path":"a.rs","start":2,"end":2},{"path":"a.rs","start":4,"end":4}"#);
    let old = "fn one() {\n}\n";
    let more = format!("{new}\nfn two() {{\n    d();\n    e();\n}}\n");
    let f = Fixture::with(&[("a.rs", old, &more)], &[], (160, 24));
    keep(&f.repo, &[], &given);
    let mut f = Fixture::reopened(f.dir);
    f.keys("gj");
    f.press(Key::Enter);
    f.press(Key::Tab);
    assert!(shows(&mut f, "b();"), "{}", f.diff());
    assert_eq!(picks(&mut f, 'D').new, [1, 3]);
    f.keys("x");
    assert!(shows(&mut f, "d();"), "{}", f.diff());
    assert_eq!(picks(&mut f, 'D').new, [1, 3]);
    f.app.editing = false;
    f.keys("l");
    assert!(f.app.doc.document.reading().is_some());
    assert_eq!(picks(&mut f, 'D').new, [1, 3]);
    f.app.editing = false;
    f.edited("a.rs", &format!("// top\n{more}"));
    assert_eq!(again(&mut f.app, 'A'), None);
    let status = f.status();
    assert!(status.contains("still reading what changed"), "{status}");
}

/// A part that names lines has only those just after an edit too: until
/// they're looked for again nothing is staged.
#[test]
fn lines_a_part_names_are_looked_for_again_after_an_edit() {
    let new = "fn one() {\n    a();\n    b();\n    c();\n}\n";
    let mut f = part_of("fn one() {\n}\n", new, (3, 3));
    assert_eq!(picks(&mut f, 'A').new, [2]);
    f.app.editing = false;
    f.edited("a.rs", "fn one() {\n    a1();\n    b();\n    c1();\n}\n");
    for job in f.app.jobs() {
        if matches!(job, Job::Diff { .. }) {
            let done = worker::run(job, Some(&f.repo), &Fixture::settings());
            f.app.event(Event::Diffed(done));
        }
    }
    assert_eq!(again(&mut f.app, 'A'), None);
    let status = f.status();
    assert!(status.contains("still reading what changed"), "{status}");
    f.settle();
    assert_eq!(picks(&mut f, 'A').new, [2]);
}

/// A file that changed on disk with no word of it since its outline was read,
/// as without `--watch`: what a walkthrough names in it is looked for in the
/// file as it is, not where the outline had it.
#[test]
fn a_file_changed_unseen_is_read_again() {
    let long = "fn b() {\n    1;\n}\n\nfn gone() {\n    2;\n}\n";
    let (before, now) = (
        format!("{}{long}", "// far\n".repeat(40)),
        "fn b() {\n    3;\n}\n",
    );
    for shown in [false, true] {
        // With many before it, it isn't diffed as dffy opens.
        let others: Vec<String> = (0..if shown { 1 } else { 30 })
            .map(|i| format!("a{i}.rs"))
            .collect();
        let mut files: Vec<_> = (others.iter())
            .map(|path| (&path[..], "fn a() {}\n", "fn a() { 1; }\n"))
            .collect();
        files.push(("b.rs", "", &before[..]));
        let mut f = Fixture::with(&files, &[], (120, 24));
        f.keys("1");
        let path = f.dir.path().join("b.rs");
        std::fs::write(path, now).expect("write");
        let page = r#"{"title":"One","line":"L.","text":"T.","changes":[{"path":"b.rs","id":"function:b"},{"path":"a0.rs"}]}"#;
        let given = format!(r#"{{"what":"W.","pages":[{page}]}}"#);
        keep(&f.repo, &[], &given);
        f.walkthrough_written();
        f.settle();
        f.keys("gj");
        f.press(Key::Enter);
        f.keys("j");
        f.press(Key::Enter);
        f.settle();
        let picked = picks(&mut f, 'A');
        // The diff that shows is the one opened, or with none yet the file's.
        let is: Vec<usize> = (0..if shown { 43 } else { 3 }).collect();
        assert_eq!(picked.new, is, "{}", f.screen());
    }
}

/// A selection stops at a closed fold, by the keys and the mouse, and the
/// status bar says why; what's staged is what's selected.
#[test]
fn a_selection_stops_at_a_fold() {
    let mut f = opened();
    f.keys("v");
    let says = "the selection ends at folded lines";
    f.keys("jjjjjjjj");
    assert!(f.status().contains(says), "{}", f.status());
    let picked = picks(&mut f, 'A');
    assert!(!picked.new.iter().any(|&line| line > 3), "{picked:?}");

    let (x, y) = cell_of(&mut f.app, "let a = 10");
    let (_, to) = cell_of(&mut f.app, "other changed");
    f.app.event(Event::Input(Input::Click { x, y }));
    f.app.event(Event::Input(Input::Drag { x, y: to + 3 }));
    assert!(f.app.doc.selected_lines().is_none_or(|(.., last)| last < 4));
}

/// Search counts a file's matches in folds and goes past them.
#[test]
fn search_counts_what_is_folded() {
    let mut f = opened();
    f.keys("/");
    typed(&mut f.app, "let");
    f.press(Key::Enter);
    let status = f.status();
    assert!(status.contains("match 1/2"), "{status}");
    assert!(status.contains("2 more in folds"), "{status}");
    f.press(Key::Esc);
    f.press(Key::Esc);
    f.keys("/");
    typed(&mut f.app, "fn");
    f.press(Key::Enter);
    let status = f.status();
    assert!(
        status.contains("/6") && !status.contains("folds"),
        "{status}"
    );
}

/// A comment on a folded line shows under its fold's row and leaves it
/// closed; `m` goes to it and opens the fold.
#[test]
fn m_opens_the_fold_its_thread_is_in() {
    let mut f = sorted();
    let file = review::local_file(&f.repo).expect("a file").expect("one");
    let anchor = r#"{"before":[],"lines":["    8;"],"after":[]}"#;
    let comment = format!(
        r#"{{"id":"x","path":"src/a.rs","side":"new","start":{{"old":null,"new":7}},"end":{{"old":null,"new":7}},"text":"Why eight?","created":"2026-11-17T09:00:00Z","anchor":{anchor}}}"#
    );
    f.press(Key::Enter);
    std::fs::write(&file, format!(r#"{{"version":1,"comments":[{comment}]}}"#)).expect("write");
    f.app.event(Event::Comments);
    f.settle();
    assert_eq!(folds(&mut f).len(), 1, "{}", f.diff());
    assert!(shows(&mut f, "Why eight?"), "{}", f.diff());
    assert!(!shows(&mut f, "fn extra"));
    f.keys("m");
    assert_eq!(focused(&f.app), Some("x"));
    assert!(shows(&mut f, "fn extra"), "{}", f.diff());
    assert!(f.app.lens.is_some());
}

/// Going to a thread in a file that the lens has nothing of ends it, by any
/// way there, and the status bar says so.
#[test]
fn a_thread_elsewhere_ends_the_lens() {
    for way in ["m", "panel"] {
        let mut f = sorted();
        let file = review::local_file(&f.repo).expect("a file").expect("one");
        let anchor = r#"{"before":[],"lines":["fn alone() {}"],"after":[]}"#;
        let comment = format!(
            r#"{{"id":"x","path":"src/c.rs","side":"new","start":{{"old":null,"new":1}},"end":{{"old":null,"new":1}},"text":"Why?","created":"2026-11-17T09:00:00Z","anchor":{anchor}}}"#
        );
        std::fs::write(&file, format!(r#"{{"version":1,"comments":[{comment}]}}"#)).expect("write");
        f.app.event(Event::Comments);
        f.settle();
        enter(&mut f);
        f.quiet();
        assert!(f.app.lens.is_some());
        match way {
            "m" => f.keys("m"),
            _ => f.app.follow_thread("x"),
        }
        f.settle();
        assert!(f.app.lens.is_none(), "{way}: {}", f.screen());
        let shown = f.screen();
        assert_eq!(focused(&f.app), Some("x"), "{way}: {shown}");
        assert!(
            f.status().contains("the whole diff again"),
            "{way}: {}",
            f.status()
        );
    }
}

/// An edit above the lens's changes leaves them and the line at the top
/// where they are, before and after a worker told its lines apart, with the
/// panel hidden too. Nothing is staged in between.
#[test]
fn an_edit_moves_nothing_in_the_lens() {
    let mut f = sorted();
    let [(path, _, a), ..] = files();
    f.keys("j");
    enter(&mut f);
    f.keys("t");
    f.app.resize(120, 8);
    f.keys("nn");
    f.quiet();
    // The first row under the title, less its numbers.
    let top = |f: &mut Fixture| {
        let shown = screen(&mut f.app);
        let row = shown.lines().nth(1).expect("a row");
        let code = row.rsplit('│').next().expect("code");
        code.trim_end_matches(['█', '▐', '┃']).trim().to_owned()
    };
    let (before, lines) = (top(&mut f), f.app.doc.top_lines());
    assert_eq!(lines[1], Some(18), "{}", screen(&mut f.app));
    let chosen = |f: &Fixture| f.app.doc.document.chosen(0)?.lines.clone();
    let was = chosen(&f).expect("some");
    f.edited(path, &format!("// top\n{a}"));
    // The diff comes before what's the page's of it does.
    let settings = Fixture::settings();
    f.app.draw();
    let jobs = f.app.jobs().into_iter();
    for job in jobs.filter(|job| matches!(job, Job::Diff { file: 0, .. })) {
        let done = worker::run(job, Some(&f.repo), &settings);
        f.app.event(Event::Diffed(done));
    }
    let moved = lines.map(|line| line.map(|line| line + 1));
    let stays = |f: &mut Fixture| {
        assert_eq!(top(f), before);
        assert_eq!(f.app.doc.top_lines()[1], moved[1]);
        let now = chosen(f).expect("some");
        // Of `second`, edited: the old line, and the new one a line down.
        assert!(was.contains(On::New, 20) && now.contains(On::New, 21));
        assert!(!now.contains(On::New, 20) && now.contains(On::Old, 15));
    };
    stays(&mut f);
    f.app.set_uncommitted(Some(Uncommitted::Plain));
    assert_eq!(press(&mut f.app, Key::Char('A')), None);
    assert!(f.status().contains("still reading"), "{}", f.status());
    f.settle();
    stays(&mut f);
    f.quiet();
    assert!(f.status().contains("in Others"), "{}", f.status());
    let picked = picks(&mut f, 'A');
    assert!(picked.new.contains(&21), "{picked:?}");
}

/// A change whose name is another now leaves the lens, which says so, where
/// an edited one stays. With none left the lens ends.
#[test]
fn an_edit_takes_its_change_out_of_the_lens() {
    let mut f = opened();
    let [(path, old, a), (main, ..), _] = files();
    f.edit(main, "fn main() {\n    second();\n}\n");
    f.quiet();
    assert!(f.status().contains("1/2 in Firsts"), "{}", f.status());
    f.edit(main, "fn main() {\n    old();\n}\n");
    f.edit(path, &a.replace("let a = 10", "let a = 1"));
    assert!(f.app.lens.is_none(), "{old}");
    let status = f.status();
    assert!(status.contains("Firsts has no changes left"), "{status}");

    let mut f = sorted();
    f.keys("j");
    enter(&mut f);
    f.quiet();
    assert!(f.status().contains("/2 in Others"), "{}", f.status());
    f.edit(path, &a.replace("fn extra", "fn other"));
    f.quiet();
    assert!(f.status().contains("1 change in Others"), "{}", f.status());

    // Lines that a part names are gone once they say something else.
    let (a, b) = ("fn a() {\n    1;\n}\n", "fn b() {\n    2;\n}\n");
    let f = Fixture::with(&[("a.rs", "\n", a), ("b.rs", "\n", b)], &[], (160, 24));
    let changes = r#"{"path":"a.rs"},{"path":"b.rs","start":1,"end":2}"#;
    let page = format!(r#"{{"title":"One","line":"L.","text":"T.","changes":[{changes}]}}"#);
    let given = format!(r#"{{"what":"W.","pages":[{page}]}}"#);
    keep(&f.repo, &[], &given);
    let mut f = Fixture::reopened(f.dir);
    f.keys("gj");
    enter(&mut f);
    f.edit("b.rs", &b.replace('2', "other()"));
    let status = f.status();
    assert!(
        status.contains("1 edited change went to Not covered"),
        "{status}"
    );
}

/// A lens opened before the changes of its files are read fills in as they
/// come, and is on the change asked for once its lines are known. With none
/// open, none are worked out.
#[test]
fn a_lens_fills_in_as_its_files_are_read() {
    let lenses = |f: &mut Fixture| {
        f.app.dirty = true;
        f.app.draw();
        let jobs = f.app.jobs().into_iter();
        jobs.filter(|job| matches!(job, Job::Lens(_))).count()
    };
    let mut f = sorted();
    assert_eq!(lenses(&mut f), 0);
    for c in "ljj".chars() {
        press(&mut f.app, Key::Char(c));
    }
    press(&mut f.app, Key::Enter);
    assert_eq!(lenses(&mut f), 2);
    assert_eq!(f.app.doc.document.pos.file, 1);
    f.settle();
    assert_eq!(lenses(&mut f), 0);
    assert!(f.status().contains("2/2 in Firsts"), "{}", f.status());
    f.press(Key::Esc);
    assert_eq!(lenses(&mut f), 0);
    // Known by now.
    f.press(Key::Tab);
    f.keys("k");
    press(&mut f.app, Key::Enter);
    assert_eq!(lenses(&mut f), 0);
    assert!(f.status().contains("1/2 in Firsts"), "{}", f.status());
}

/// Short of room, the lens's title is cut first, and its count stays with
/// the way back.
#[test]
fn a_narrow_status_bar_cuts_the_lenses_title() {
    let mut f = of(&[("Firsts come before everything else here", FIRSTS)]);
    enter(&mut f);
    // All of it goes before any of what's said does.
    let said = "said ".repeat(12);
    f.app.message(said.trim());
    let status = f.status();
    assert!(
        status.contains("1/2") && status.contains(said.trim()),
        "{status}"
    );
    f.quiet();
    f.app.resize(60, 24);
    let status = f.status();
    assert!(
        status.contains("1/2 in Firsts come") && status.contains("… "),
        "{status}"
    );
    assert!(status.contains("esc shows all"), "{status}");
    f.app.resize(34, 24);
    let status = f.status();
    assert!(
        status.contains("1/2") && status.contains("esc shows all"),
        "{status}"
    );
    let shown = screen(&mut f.app);
    assert!(shown.contains("‹ 1/2 a.rs › +2 -1 of +11 -2"), "{shown}");
    f.app.resize(24, 24);
    let shown = screen(&mut f.app);
    assert!(shown.contains("‹ 1/2 a.rs › +11 -2"), "{shown}");
}

/// Opening a file that the lens has nothing of ends it; its own files don't.
#[test]
fn a_file_without_any_of_it_ends_the_lens() {
    let mut f = opened();
    f.app.open(1);
    assert!(f.app.lens.is_some());
    f.app.open(2);
    assert!(f.app.lens.is_none());
    assert!(
        f.status().contains("the whole diff again"),
        "{}",
        f.status()
    );
}

/// Turning to the outline's files, or to the files, ends the lens: nothing
/// says what it's of any more.
#[test]
fn a_lens_goes_with_the_pages() {
    for key in ["`", ":"] {
        let mut f = opened();
        f.press(Key::Tab);
        f.keys(key);
        assert!(f.app.lens.is_none(), "{key}");
        assert_eq!(f.app.doc.document.places(), []);
    }
}

/// The lens's changes are of both sides: the line edited and what it was.
#[test]
fn an_edited_line_shows_with_what_it_was() {
    let mut f = opened();
    let chosen = f.app.doc.document.chosen(0).expect("some");
    let lines = chosen.lines.clone().expect("some of them");
    assert!(lines.contains(On::Old, 1) && lines.contains(On::New, 1));
    assert!(shows(&mut f, "let a = 1;") && shows(&mut f, "let a = 10;"));
}
