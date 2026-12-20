use super::support::*;
use crate::tui::tree::Under;
use crate::tui::worker::Read;

/// `src/lib.rs` with a changed declaration at line 1, a function gone from
/// old line 45 and another changed declaration past it, then
/// `src/more.rs` and a test.
fn outline_app(width: usize, height: usize) -> App {
    let files = [lib(), diff("src/more.rs"), diff("tests/api.rs")];
    app_of_files(&files, (width, height))
}

/// A viewer of `files`, the first diffed.
fn app_of_files(files: &[FileDiff], (width, height): (usize, usize)) -> App {
    let mut app = App::new(
        &Config::default(),
        Theme::default_theme(),
        "working tree".to_owned(),
        None,
        (width, height),
        Indicators::Classic,
    );
    for fd in files {
        app.event(Event::Enumerated(fd.change.clone()));
    }
    app.event(Event::EnumerationDone(None));
    let mut listed = app.doc.document.files().iter();
    let first = listed.position(|entry| entry.change().path == files[0].change.path);
    let done = diffed(&app, first.expect("listed"), files[0].clone());
    app.event(Event::Diffed(done));
    app.draw();
    app
}

/// The file at `path`, gone from `old` to `new`.
fn edit(path: &str, old: &str, new: &str) -> FileDiff {
    let (old, new) = (Text::new(old.into()), Text::new(new.into()));
    FileDiff {
        hunks: hunks(&old, &new, &Options::default()),
        old,
        new,
        ..diff(path)
    }
}

fn read(fd: &FileDiff) -> Result<Read, String> {
    Read::of(fd, crate::grammars())
}

fn lib() -> FileDiff {
    let lines = |of: &str| {
        let lines: Vec<String> = (0..40).map(|i| format!("// {of} {i}\n")).collect();
        lines.concat()
    };
    let (one, two) = (lines("one"), lines("two"));
    let old = format!(
        "fn early(x: u8) {{\n    x\n}}\n\n{one}fn gone() {{\n    one();\n}}\n{two}fn late() {{}}\n"
    );
    let new = format!("fn early(x: u16) {{\n    x\n}}\n\n{one}{two}fn late(x: u8) {{}}\n");
    edit("src/lib.rs", &old, &new)
}

/// The outlines the viewer asks for, read as the pool reads them.
fn read_outlines(app: &mut App) {
    read_files(app, &[lib(), diff("src/more.rs"), diff("tests/api.rs")]);
}

/// What the outline asks of the pool done, until there's no more: the
/// files are `files`.
fn read_files(app: &mut App, files: &[FileDiff]) {
    loop {
        app.dirty = true;
        app.draw();
        let mut done = Vec::new();
        for job in app.jobs() {
            match job {
                Job::Outline {
                    file,
                    version,
                    change,
                    ..
                } => {
                    let fd = files.iter().find(|fd| fd.change.path == change.path);
                    done.push(Done::Outline {
                        file,
                        version,
                        result: read(fd.expect("one of the files")),
                    });
                }
                Job::Uses(job) => done.push(Done::Uses {
                    id: job.id,
                    answers: job.links.answer(&job.asks),
                }),
                _ => {}
            }
        }
        if done.is_empty() {
            return;
        }
        for done in done {
            app.event(Event::Diffed(done));
        }
    }
}

/// The pool's pass over the files left to read for uses, if it's to start
/// one, as their places in the list.
fn pass(app: &mut App) -> Option<Vec<usize>> {
    let files = app.take_outline_pass()?;
    Some(files.iter().map(|(file, ..)| *file).collect())
}

/// The files whose outlines are asked for.
fn asked(app: &App) -> Vec<usize> {
    (app.jobs().iter())
        .filter_map(|job| match job {
            Job::Outline { file, .. } => Some(*file),
            _ => None,
        })
        .collect()
}

fn under(app: &App) -> bool {
    matches!(app.tree.item(), Some(Item::Under { .. }))
}

/// `:` goes past the overview to the tree as the outline, showing it with
/// the keys, and back to the files; it isn't remembered, and off it asks
/// the workers for nothing.
#[test]
fn colon_turns_the_tree_into_the_outline_and_back() {
    let mut app = outline_app(120, 20);
    key(&mut app, 't');
    app.take_remembered(true);
    assert!(!app.tree_shown && asked(&app).is_empty());
    typed(&mut app, "::");
    let shown = screen(&mut app);
    assert!(shown.contains("┌ Outline · 3"), "{shown}");
    assert!(shown.contains("▶ Tests (1)"), "{shown}");
    assert_eq!(app.pane, Pane::Tree);
    assert!(
        status(&mut app).contains("outline · : back to the files"),
        "{}",
        status(&mut app)
    );
    // Hidden, it's shown rather than turned off.
    key(&mut app, 't');
    app.draw();
    assert!(asked(&app).is_empty(), "hidden");
    key(&mut app, ':');
    assert!(screen(&mut app).contains("┌ Outline · 3"));
    key(&mut app, ':');
    let shown = screen(&mut app);
    assert!(shown.contains("┌ Files · 3"), "{shown}");
    assert!(!shown.contains("Tests (1)") && asked(&app).is_empty());
    assert_eq!(app.pane, Pane::Tree);
    let remembered = app.take_remembered(true);
    assert!(
        remembered.iter().all(|(key, _)| *key == "tree"),
        "{remembered:?}"
    );
}

/// A file whose code marks tests moves to the tests once its outline is
/// read, whatever its name: until then its path places it.
#[test]
fn a_file_of_marked_tests_goes_to_the_tests_once_read() {
    let tests = "public class FooTests {\n    [Fact]\n    public void A() {}\n}\n";
    let files = [lib(), edit("App.Tests/FooTests.cs", "", tests)];
    let mut app = app_of_files(&files, (120, 20));
    app.outline_at_once();
    let shown = screen(&mut app);
    assert!(!shown.contains("Tests (1)"), "{shown}");
    read_files(&mut app, &files);
    let shown = screen(&mut app);
    assert!(shown.contains("▶ Tests (1)"), "{shown}");
}

/// `l` opens a file to its changes, and moving onto one shows its lines in
/// the diff, on the side it's on. The diff following the tree leaves the
/// tree on it, until the diff is on another file. `h` closes the file.
#[test]
fn moving_onto_a_change_shows_it_in_the_diff() {
    let mut app = outline_app(120, 20);
    app.outline_at_once();
    read_outlines(&mut app);
    key(&mut app, 'l');
    assert_eq!(app.pane, Pane::Tree);
    let shown = screen(&mut app);
    for row in ["M2  D1", "M early", "D gone", "M late"] {
        assert!(shown.contains(row), "{row}: {shown}");
    }
    key(&mut app, 'j');
    assert_eq!(app.doc.landed(), Some((document::Side::New, 0)));
    key(&mut app, 'j');
    assert_eq!(app.doc.landed(), Some((document::Side::Old, 44)));
    assert!(screen(&mut app).contains("fn gone() {"));
    press(&mut app, Key::Tab);
    key(&mut app, 'j');
    screen(&mut app);
    assert!(under(&app), "{:?}", app.tree.item());
    key(&mut app, 'f');
    screen(&mut app);
    assert_eq!(app.tree.item(), Some(Item::File(1)));
    key(&mut app, 'F');
    press(&mut app, Key::Tab);
    for _ in 0..3 {
        key(&mut app, 'j');
    }
    assert!(under(&app));
    key(&mut app, 'h');
    assert_eq!(app.tree.item(), Some(Item::File(0)));
    assert!(!screen(&mut app).contains("D gone"));
    // Closed, `h` goes to its folder, as without the outline.
    key(&mut app, 'h');
    assert_eq!(app.tree.item(), Some(Item::Dir { open: true }));
}

/// A method listed as its type's name changed, its own lines the same and
/// hidden, shows as any other, on the side it's on.
#[test]
fn a_change_on_lines_no_hunk_has_shows_in_the_diff() {
    let file = |of: &str| {
        let methods: Vec<String> = (0..40).map(|i| format!("    fn m{i}() {{}}\n")).collect();
        format!("impl {of} {{\n{}}}\n", methods.concat())
    };
    let files = [edit("src/lib.rs", &file("S"), &file("T"))];
    for reading in [false, true] {
        let mut app = app_of_files(&files, (120, 14));
        if reading {
            key(&mut app, 'l');
        }
        app.outline_at_once();
        read_files(&mut app, &files);
        assert!(reading || !screen(&mut app).contains("fn m30()"));
        typed(&mut app, "gjl");
        let of = |app: &App, wanted: document::Side| {
            (app.tree.definition())
                .is_some_and(|(_, name, side, _)| name == "m30" && side == wanted)
        };
        for side in [document::Side::Old, document::Side::New] {
            press(&mut app, Key::Home);
            while !of(&app, side) {
                let before = app.tree.item();
                key(&mut app, 'j');
                if app.tree.item() == before {
                    // The rest are under the row of them.
                    press(&mut app, Key::Enter);
                }
            }
            assert_eq!(app.doc.landed(), Some((side, 31)));
            let shown = screen(&mut app);
            assert!(shown.contains("❯"), "{side:?} {reading}: {shown}");
            assert!(shown.contains("fn m30() {}"), "{side:?} {reading}: {shown}");
        }
    }
}

/// `K` looks a definition up by the name code has for it, and says so when
/// there's none.
#[test]
fn k_looks_up_the_name_code_writes() {
    use crate::tui::app::outline::named_in_code;

    for (name, language, named) in [
        ("save!", "ruby", Some("save")),
        ("valid?", "ruby", Some("valid")),
        ("x=", "ruby", Some("x")),
        ("[]=", "ruby", None),
        ("==", "ruby", None),
        ("#count", "javascript", Some("count")),
        ("$el", "javascript", Some("$el")),
        ("exports", "javascript", Some("exports")),
        ("default", "javascript", None),
        ("größe", "rust", Some("größe")),
    ] {
        assert_eq!(named_in_code(name, language), named, "{name}");
    }

    let old = "export default function () {\n  return 1;\n}\n";
    let files = [edit("src/a.js", old, &old.replace('1', "2"))];
    let mut app = app_of_files(&files, (120, 20));
    app.outline_at_once();
    read_files(&mut app, &files);
    typed(&mut app, "gjlj");
    assert_eq!(
        app.tree.definition().map(|d| d.1).as_deref(),
        Some("default")
    );
    key(&mut app, 'K');
    let said = status(&mut app);
    assert!(
        said.contains("default isn't a name code uses: nothing to look up"),
        "{said}"
    );
    assert_eq!(app.pane, Pane::Diff);
    assert_eq!(app.doc.landed(), Some((document::Side::New, 0)));
    assert!(app.doc.def_peek().is_none());
}

/// `enter` on a change goes to it in the diff, and back returns to where
/// the tree was entered; on a file with no definitions to open it goes to
/// the diff.
#[test]
fn enter_on_a_change_goes_to_it() {
    // Short, so the change isn't on the first screen.
    let mut app = outline_app(120, 8);
    app.outline_at_once();
    read_outlines(&mut app);
    press(&mut app, Key::Enter);
    key(&mut app, 'j');
    key(&mut app, 'j');
    press(&mut app, Key::Enter);
    assert_eq!(app.pane, Pane::Diff);
    assert_eq!(app.doc.landed(), Some((document::Side::Old, 44)));
    app.draw();
    press(&mut app, Key::Backspace);
    let said = status(&mut app);
    assert!(said.contains("back to src/lib.rs:1 "), "{said}");
    press(&mut app, Key::Tab);
    for _ in 0..6 {
        if app.tree.item() != Some(Item::File(1)) {
            key(&mut app, 'j');
        }
    }
    assert_eq!(app.tree.item(), Some(Item::File(1)));
    press(&mut app, Key::Enter);
    assert_eq!(app.pane, Pane::Diff);
}

/// A change in a file whose diff isn't loaded shows once it is, unless the
/// tree moved on before.
#[test]
fn a_change_waits_for_its_files_diff() {
    for moved_on in [false, true] {
        let mut app = outline_app(120, 20);
        app.outline_at_once();
        read_outlines(&mut app);
        key(&mut app, 'f');
        app.doc.document.evict(0, &(1..2));
        key(&mut app, 'F');
        typed(&mut app, "ljj");
        assert!(app.doc.document.files()[0].file().is_none());
        if moved_on {
            typed(&mut app, "kk");
            assert_eq!(app.tree.item(), Some(Item::File(0)));
        }
        let done = diffed(&app, 0, lib());
        app.event(Event::Diffed(done));
        let landed = (!moved_on).then_some((document::Side::Old, 44));
        assert_eq!(app.doc.landed(), landed);
    }
}

/// A change in a file that changed since its diff was loaded shows once
/// the newer diff is in, and no more once that failed.
#[test]
fn a_change_waits_for_its_files_newer_diff() {
    let grown = || {
        let fd = lib();
        let [old, new] = [&fd.old, &fd.new].map(|text| String::from_utf8_lossy(text.bytes()));
        edit("src/lib.rs", &old, &("// top\n".repeat(150) + &new))
    };
    for failed in [false, true] {
        let mut app = outline_app(120, 20);
        app.outline_at_once();
        read_outlines(&mut app);
        key(&mut app, 'f');
        app.doc.document.reread(0);
        app.event(Event::Diffed(Done::Outline {
            file: 0,
            version: app.version(0),
            result: read(&grown()),
        }));
        app.message = None;
        key(&mut app, 'F');
        typed(&mut app, "lj");
        assert_eq!(app.doc.landed(), None);
        assert!(app.message.is_none(), "{}", status(&mut app));
        if failed {
            app.event(Event::Diffed(Done::Diff {
                file: 0,
                version: app.version(0),
                result: Err("gone".to_owned()),
                placed: None,
            }));
            app.doc.document.reread(0);
        }
        let done = diffed(&app, 0, grown());
        app.event(Event::Diffed(done));
        let landed = (!failed).then_some((document::Side::New, 150));
        assert_eq!(app.doc.landed(), landed);
    }
}

/// A row listed before its file changed goes where its definition is now,
/// once the file's outline is read again. With the tree hidden meanwhile,
/// the outline is read all the same.
#[test]
fn a_row_of_an_older_outline_waits_for_the_newer_one() {
    let top = |lines: usize, text: &str| "// top\n".repeat(lines) + text;
    let of = |new: &str| edit("src/lib.rs", "fn a() {}\n", new);
    let now = "fn a(x: u8) {}\nfn b() {}\n";
    for (later, landed) in [
        (top(150, now), Some((document::Side::New, 150))),
        (top(150, "fn b() {}\n"), Some((document::Side::Old, 0))),
    ] {
        for hidden in [false, true] {
            let mut app = app_of_files(&[of(now)], (120, 20));
            app.outline_at_once();
            read_files(&mut app, &[of(now)]);
            typed(&mut app, "gjl");
            assert_eq!(app.tree.item(), Some(Item::File(0)));
            app.doc.document.reread(0);
            let diff = diffed(&app, 0, of(&later));
            app.event(Event::Diffed(diff));
            app.message = None;
            key(&mut app, 'j');
            assert_eq!(app.doc.landed(), None, "its line isn't known");
            if hidden {
                press(&mut app, Key::Enter);
                key(&mut app, 't');
                app.message = None;
            }
            assert_eq!(asked(&app), [0]);
            let outline = Event::Diffed(Done::Outline {
                file: 0,
                version: app.version(0),
                result: read(&of(&later)),
            });
            app.event(outline);
            assert_eq!(app.doc.landed(), landed, "{hidden}");
            assert_eq!(asked(&app), [] as [usize; 0]);
        }
    }
}

/// Changes that use each other: `src/flags.rs` with two new functions, one
/// used by the other file, another gone that's still named there and one
/// moved there, and a declaration changed. The other file imports all of
/// it, so what it names there is matched by name.
fn using() -> [FileDiff; 2] {
    let moved = "fn carried(x: u8) {\n    let y = x;\n    let z = y;\n}\n";
    let main = "use crate::flags::*;\nstruct Config;\nimpl Config {\n";
    [
        edit(
            "src/flags.rs",
            &format!("fn flags() {{}}\npub fn gone() {{}}\n{moved}"),
            "fn flags(x: u8) {}\npub fn early_flags() {}\nfn own() { early_flags(); }\n",
        ),
        edit(
            "src/main.rs",
            &format!("{main}    fn load() {{}}\n}}\nfn main() {{}}\n"),
            &format!(
                "{main}    fn load() {{ early_flags(); }}\n}}\nfn main() {{ early_flags(); gone(); }}\n{moved}"
            ),
        ),
    ]
}

/// The rows of the tree's panel, 33 columns wide, the outline's legend left
/// out.
fn panel(app: &mut App) -> Vec<String> {
    let rows = panel_with_legend(app);
    rows.into_iter()
        .filter(|row| !row.starts_with("b body"))
        .collect()
}

fn panel_with_legend(app: &mut App) -> Vec<String> {
    (screen(app).lines())
        .map(|l| {
            let row: String = l.chars().take(32).collect();
            row.trim_start_matches('│').trim().to_owned()
        })
        .collect()
}

/// A row says which changed code uses it, other files' first, or where it
/// moved, and the status bar all of it for the one selected, as matched by
/// name. A new definition others use shows first, and what moved counts as
/// neither new nor removed and is under the rest.
#[test]
fn a_row_says_who_uses_it() {
    let files = using();
    let mut app = app_of_files(&files, (120, 20));
    app.outline_at_once();
    read_files(&mut app, &files);
    typed(&mut app, "gjl");
    assert_eq!(
        panel(&mut app)[2..8],
        [
            "M flags.rs       A2  M1  D1",
            "D gone still named in ch…",
            "M flags",
            "A early_flags ← 3 uses: …",
            "▶ 2 more",
            "M main.rs            M2",
        ]
    );
    app.message = None;
    key(&mut app, 'j');
    let said = status(&mut app);
    assert!(
        said.contains("by name: still named in changed code, in main"),
        "{said}"
    );
    typed(&mut app, "jj");
    // The glob import names `early_flags`'s module.
    let said = status(&mut app);
    assert!(said.contains("used by Config::load, main, own"), "{said}");
    assert!(!said.contains("by name: used"), "{said}");
    typed(&mut app, "jl");
    assert_eq!(
        panel(&mut app)[6..9],
        ["▼ 2 more", "» carried to main.rs:7", "A own"]
    );
    key(&mut app, 'j');
    let said = status(&mut app);
    assert!(said.contains("moved to src/main.rs:7"), "{said}");
}

/// A tap at the start of the tree's row that shows `text`.
fn tap_row(app: &mut App, text: &str) {
    let shown = screen(app);
    let y = (shown.lines())
        .position(|l| l.chars().take(32).collect::<String>().contains(text))
        .unwrap_or_else(|| panic!("{text}: {shown}"));
    let y = u16::try_from(y).expect("on screen");
    app.event(Event::Input(Input::Click { x: 5, y }));
}

/// An open file's row closes as an open folder's does: `enter`, `l` or a
/// tap there, the keys staying in the tree on the file the diff shows. `h`
/// on an open fold, or on a row in it, closes only that fold and goes to
/// it, and from any other row under the file closes the file and goes to
/// it.
#[test]
fn a_files_rows_close_as_a_folders_do() {
    let files = using();
    let mut app = app_of_files(&files, (120, 20));
    app.outline_at_once();
    read_files(&mut app, &files);
    typed(&mut app, "gj");
    let open = |app: &mut App| panel(app).iter().any(|row| row == "M flags");
    for close in [Key::Enter, Key::Char('l')] {
        key(&mut app, 'l');
        assert!(open(&mut app), "{}", screen(&mut app));
        press(&mut app, close);
        assert!(!open(&mut app), "{close:?}: {}", screen(&mut app));
        assert_eq!(app.tree.item(), Some(Item::File(0)));
        assert_eq!(app.pane, Pane::Tree);
    }
    tap_row(&mut app, "flags.rs");
    assert!(open(&mut app), "a tap opens it");
    tap_row(&mut app, "flags.rs");
    assert!(!open(&mut app), "and closes it");
    assert_eq!(app.tree.item(), Some(Item::File(0)));
    assert_eq!(app.pane, Pane::Tree);
    assert_eq!(app.doc.document.pos.file, 0);
    typed(&mut app, "ljjjjl");
    assert_eq!(
        panel(&mut app)[6..8],
        ["▼ 2 more", "» carried to main.rs:7"]
    );
    key(&mut app, 'h');
    let rows = panel(&mut app);
    assert_eq!(
        rows[4..7],
        ["M flags", "A early_flags ← 3 uses: …", "▶ 2 more"],
        "{rows:?}"
    );
    let more = Some(Item::Under {
        file: 0,
        at: Under::More,
    });
    assert_eq!(app.tree.item(), more);
    typed(&mut app, "lj");
    key(&mut app, 'h');
    assert_eq!(panel(&mut app)[6], "▶ 2 more", "{:?}", panel(&mut app));
    assert_eq!(app.tree.item(), more);
    key(&mut app, 'k');
    key(&mut app, 'h');
    assert!(!open(&mut app));
    assert_eq!(app.tree.item(), Some(Item::File(0)));
}

/// What was closed under an open file, and a file closed, stay so as rows
/// are read again, what they say of uses comes and the tree is rebuilt.
#[test]
fn what_was_closed_stays_closed_as_the_outline_is_read_again() {
    let files = using();
    let mut app = app_of_files(&files, (120, 20));
    app.outline_at_once();
    read_files(&mut app, &files);
    // The fold under the first file closed, the second file opened and
    // closed, and a definition of the first selected.
    typed(&mut app, "gjljjjjlhjl");
    press(&mut app, Key::Enter);
    typed(&mut app, "kk");
    let before = panel(&mut app);
    assert_eq!(
        before[5..8],
        [
            "A early_flags ← 3 uses: …",
            "▶ 2 more",
            "M main.rs            M2"
        ],
        "{before:?}"
    );
    assert_eq!(before[8], "", "{before:?}");
    for (file, fd) in files.iter().enumerate() {
        let version = app.doc.document.files()[file].version();
        app.event(Event::Diffed(Done::Outline {
            file,
            version,
            result: read(fd),
        }));
    }
    read_files(&mut app, &files);
    app.resort_tree();
    assert_eq!(panel(&mut app), before);
}

/// A new file lists first what other files use and what it exports, and
/// folds what only it can use into one row. A row counts its uses before it
/// names them, and the status bar says uses its language's rules pin aren't
/// matched by name.
#[test]
fn a_new_file_shows_what_it_gives_first() {
    let files = [
        edit(
            "src/a.rs",
            "",
            "pub fn shown() {}\n\npub(crate) fn used() {}\n\nfn helper() {}\n\nfn other() {\n    helper();\n}\n",
        ),
        edit(
            "src/b.rs",
            "fn b() {}\n",
            "use crate::a::used;\n\nfn b() {\n    used();\n}\n",
        ),
    ];
    let mut app = app_of_files(&files, (120, 20));
    app.outline_at_once();
    read_files(&mut app, &files);
    typed(&mut app, "gjl");
    let rows = panel(&mut app);
    assert_eq!(
        rows[2..6],
        [
            "M a.rs           A4",
            "A shown",
            "A used ← 2 uses: b, b.rs",
            "▶ 2 used only here",
        ],
        "{rows:?}"
    );
    typed(&mut app, "jj");
    app.message = None;
    let said = status(&mut app);
    assert!(said.contains("used by b, b.rs"), "{said}");
    assert!(!said.contains("by name"), "{said}");
}

/// A use matched by name, which its language's rules don't tell, reads apart
/// from those they do: the row counts it as a maybe and marks its name, and
/// the status bar names it after `by name:`.
#[test]
fn a_use_matched_by_name_reads_as_a_maybe() {
    let files = [
        edit(
            "src/a.rs",
            "pub struct Store;\n",
            "pub struct Store;\n\nimpl Store {\n    pub fn open_all(&self) {}\n}\n",
        ),
        edit(
            "src/b.rs",
            "",
            "use crate::a::Store;\n\nfn exact(s: &Store) {\n    Store::open_all(s);\n}\n",
        ),
        edit(
            "src/c.rs",
            "",
            "fn guess(s: Thing) {\n    s.open_all();\n}\n",
        ),
    ];
    let mut app = app_of_files(&files, (220, 20));
    app.outline_at_once();
    read_files(&mut app, &files);
    typed(&mut app, "gjl");
    let shown = screen(&mut app);
    assert!(
        shown.contains("A open_all ← 2 uses, 1 maybe: exact, ?guess"),
        "{shown}"
    );
    typed(&mut app, "jj");
    app.message = None;
    let said = status(&mut app);
    assert!(said.contains("used by exact · by name: guess"), "{said}");
}

/// A file of code lists its code first, and folds its tests and what only
/// they use into one row that counts them and names a removed one. A test
/// whose name is a sentence reads with spaces.
#[test]
fn a_files_tests_fold_after_its_code() {
    let old = "pub fn code() {}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn the_old_check_runs() {}\n}\n";
    let new = "pub fn code(x: u8) {}\n\nfn helper() {}\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n\n    #[test]\n    fn aCheckOfTheCodeIsListed() {\n        helper();\n    }\n}\n";
    let files = [edit("src/lib.rs", old, new)];
    let mut app = app_of_files(&files, (120, 20));
    app.outline_at_once();
    read_files(&mut app, &files);
    typed(&mut app, "gjl");
    let rows = panel(&mut app);
    assert_eq!(
        rows[3..5],
        ["M code", "▶ tests: 2 added, 1 chan…"],
        "{rows:?}"
    );
    app.resize(220, 20);
    let shown = screen(&mut app);
    let row = shown
        .lines()
        .find(|l| l.contains("tests:"))
        .unwrap_or_default();
    assert!(
        row.contains("▶ tests: 2 added, 1 changed, 1 removed: the old ch"),
        "{shown}"
    );
    app.resize(120, 20);
    typed(&mut app, "jjl");
    let rows = panel(&mut app);
    assert_eq!(
        rows[4..9],
        [
            "▼ tests: 2 added, 1 chan…",
            "A helper ← 1 use, 1 mayb…",
            "m tests",
            "D the old check runs",
            "A a check of the code …",
        ],
        "{rows:?}"
    );
}

/// Two changes of one name: what uses it isn't said to use either.
#[test]
fn a_row_whose_name_is_another_changes_too_says_so() {
    let files = [
        edit("a.rs", "", "fn twin() {}\n"),
        edit("b.rs", "", "fn twin() {}\n"),
        edit("c.rs", "fn main() {}\n", "fn main() { twin(); }\n"),
    ];
    let mut app = app_of_files(&files, (120, 20));
    app.outline_at_once();
    read_files(&mut app, &files);
    typed(&mut app, "glj");
    app.message = None;
    let row = &panel(&mut app)[2];
    assert!(row.starts_with("A twin ← name shared with "), "{row}");
    let said = status(&mut app);
    assert!(
        said.contains("by name: name shared with 1 other in this change"),
        "{said}"
    );
}

/// `1` goes straight to the outline, from the files or the overview, and
/// back to the files; the command panel's `2` does the same of the
/// overview.
#[test]
fn a_key_goes_to_the_outline_and_another_to_the_overview() {
    let files = using();
    let mut app = app_of_files(&files, (120, 20));
    let on = |app: &App| (app.tree.outlined(), app.overview_shown());
    typed(&mut app, "1");
    assert_eq!(on(&app), (true, false));
    typed(&mut app, "1");
    assert_eq!(on(&app), (false, false));
    typed(&mut app, " 2");
    assert!(app.overview_shown());
    typed(&mut app, "1");
    assert_eq!(on(&app), (true, false));
    assert!(!app.overview_open());
    typed(&mut app, " 2");
    assert!(app.overview_shown());
    typed(&mut app, " 2");
    assert_eq!(on(&app), (false, false));
}

/// Above its rows the outline says what its marks mean, the rarest first,
/// and a click on a row still selects that row.
#[test]
fn the_outline_says_what_its_marks_mean() {
    let files = using();
    let mut app = app_of_files(&files, (120, 20));
    app.outline_at_once();
    read_files(&mut app, &files);
    let rows = panel_with_legend(&mut app);
    assert!(
        rows[1].starts_with("b body m changed M declaration"),
        "{rows:?}"
    );
    app.event(Event::Input(Input::Click { x: 5, y: 3 }));
    assert_eq!(app.tree.item(), Some(Item::File(0)), "{rows:?}");
}

/// Tests and modules of tests aren't used by their names, which are often
/// the same: their rows say nothing of a name shared.
#[test]
fn a_test_says_nothing_of_a_name_it_shares() {
    let tests = "#[cfg(test)]\nmod tests {\n    #[test]\n    fn works() {}\n}\n";
    let files = [
        edit("a.rs", "", tests),
        edit("b.rs", "", tests),
        edit("c.rs", "fn main() {}\n", "fn main() { tests::works(); }\n"),
    ];
    let mut app = app_of_files(&files, (120, 20));
    app.outline_at_once();
    read_files(&mut app, &files);
    typed(&mut app, "gljl");
    let rows = panel(&mut app);
    assert_eq!(
        rows[2..5],
        ["▼ tests: 2 added", "A tests", "A works"],
        "{rows:?}"
    );
}

/// A name that half the diff has and calls: a row of it says why it doesn't
/// name what uses it.
#[test]
fn a_row_whose_name_is_everywhere_says_so() {
    let many = |of: &dyn Fn(usize) -> String| (0..400).map(of).collect::<Vec<_>>().concat();
    let types = many(&|i| format!("struct T{i};\nimpl T{i} {{\n    fn new() {{}}\n}}\n"));
    let calls = many(&|i| format!("fn f{i}() {{\n    T{i}::new();\n}}\n"));
    let files = [edit("a.rs", "", &types), edit("b.rs", "", &calls)];
    let mut app = app_of_files(&files, (120, 20));
    app.outline_at_once();
    read_files(&mut app, &files);
    // The rest of the first file's, under the last of its rows.
    typed(&mut app, "glGk");
    press(&mut app, Key::Enter);
    typed(&mut app, "Gkk");
    app.message = None;
    let said = status(&mut app);
    assert!(
        said.contains("by name: new is in too many places to tell what uses it"),
        "{said}"
    );
    let rows = panel(&mut app);
    assert!(
        rows.iter().any(|r| r.starts_with("A new T399 ← too many")),
        "{rows:?}"
    );
}

/// What's said of a file's uses is of the outline it was asked of, not of
/// one read since: a file edited as it's read may be read twice at one
/// version.
#[test]
fn an_answer_of_uses_is_for_the_outline_asked_about() {
    let file = |new: &str| edit("src/b.rs", "", new);
    let (one, three) = (
        file("fn a() {}\n"),
        file("fn a() {}\nfn b() {}\nfn c() {}\n"),
    );
    // Not the first, which is diffed.
    let mut app = app_of_files(&[diff("src/a.rs"), one.clone()], (120, 20));
    app.outline_at_once();
    let outline = |app: &App, fd: &FileDiff| {
        Event::Diffed(Done::Outline {
            file: 1,
            version: app.version(1),
            result: read(fd),
        })
    };
    let first = outline(&app, &one);
    app.event(first);
    app.draw();
    let asked = (app.jobs().into_iter()).find_map(|job| match job {
        Job::Uses(job) => Some(job),
        _ => None,
    });
    let asked = asked.expect("asked of the first");
    let second = outline(&app, &three);
    app.event(second);
    typed(&mut app, "gjjl");
    app.event(Event::Diffed(Done::Uses {
        id: asked.id,
        answers: asked.links.answer(&asked.asks),
    }));
    let rows = panel(&mut app);
    for row in ["A a", "A b", "A c"] {
        assert!(rows.iter().any(|r| r == row), "{row}: {rows:?}");
    }
}

/// With the outline on, the pool reads every file of code for what it uses,
/// those in folded groups too, once; a file that changes is read alone; and
/// with the outline off it stops. The panel says so while there are many.
#[test]
fn every_file_is_read_for_its_uses_while_the_outline_is_on() {
    let many: Vec<FileDiff> = (0..40)
        .map(|i| diff(&format!("src/f{i:02}.rs")))
        .chain([diff("src/notes.md"), diff("tests/a.rs")])
        .collect();
    let mut app = app_of_files(&many, (120, 20));
    assert_eq!(pass(&mut app), None, "off");
    app.outline_at_once();
    let code: Vec<usize> = (0..40).chain([41]).collect();
    assert_eq!(pass(&mut app), Some(code));
    assert_eq!(pass(&mut app), None, "handed over once");
    assert!(panel(&mut app)[0].contains("Outline · reading uses 0%"));
    let files = app.doc.document.files();
    let reads: Vec<Done> = (files.iter().enumerate())
        .map(|(file, entry)| Done::Outline {
            file,
            version: entry.version(),
            result: read(&many[file]),
        })
        .collect();
    for done in reads {
        app.event(Event::Diffed(done));
    }
    assert!(panel(&mut app)[0].contains("Outline · 42"));
    // A file changed: the list read again has it alone.
    app.doc.document.reread(7);
    app.read_uses();
    assert_eq!(pass(&mut app), Some(vec![7]));
    key(&mut app, ':');
    assert_eq!(pass(&mut app), Some(vec![]));
}

/// Results that show nothing on screen draw no frame each while the
/// rest of the diff is read.
#[test]
fn files_read_off_screen_draw_no_frames() {
    let many: Vec<FileDiff> = (0..40).map(|i| diff(&format!("src/f{i:02}.rs"))).collect();
    let mut app = app_of_files(&many, (120, 12));
    app.outline_at_once();
    let version = |app: &App, file: usize| app.version(file);
    let done = |app: &App, file: usize| {
        Event::Diffed(Done::Outline {
            file,
            version: version(app, file),
            result: read(&many[file]),
        })
    };
    let first = done(&app, 30);
    app.event(first);
    app.draw();
    let next = done(&app, 31);
    app.event(next);
    assert!(!app.dirty);
    let shown = done(&app, 1);
    app.event(shown);
    assert!(app.dirty);
}

/// While the rest of the diff is read, an open file's rows stay as they
/// are until it's all read, or the file is opened again.
#[test]
fn an_open_files_rows_wait_for_the_whole_diff() {
    for reopened in [false, true] {
        let files = using();
        let mut app = app_of_files(&files, (120, 20));
        app.outline_at_once();
        pass(&mut app);
        let outline = |app: &App, file: usize| {
            Event::Diffed(Done::Outline {
                file,
                version: app.version(file),
                result: read(&files[file]),
            })
        };
        let uses = |app: &mut App| {
            app.dirty = true;
            app.draw();
            for job in app.jobs() {
                if let Job::Uses(job) = job {
                    app.event(Event::Diffed(Done::Uses {
                        id: job.id,
                        answers: job.links.answer(&job.asks),
                    }));
                }
            }
        };
        let flags = outline(&app, 0);
        app.event(flags);
        typed(&mut app, "gjl");
        uses(&mut app);
        let before = panel(&mut app);
        assert_eq!(before[3..7], ["D gone", "D carried", "M flags", "▶ 2 more"]);
        // The file using it changes as it's read, so it's still left.
        let main = outline(&app, 1);
        app.event(main);
        app.doc.document.reread(1);
        app.read_uses();
        assert_eq!(pass(&mut app), Some(vec![1]));
        uses(&mut app);
        assert_eq!(panel(&mut app)[2..7], before[2..7], "not all read");
        if reopened {
            typed(&mut app, "hl");
        } else {
            let main = outline(&app, 1);
            app.event(main);
        }
        uses(&mut app);
        let now = panel(&mut app);
        assert!(now[5].starts_with("A early_flags ← 3 uses"), "{now:?}");
        // Read again, it keeps them until what it uses is known anew.
        app.doc.document.reread(0);
        let flags = outline(&app, 0);
        app.event(flags);
        assert_eq!(panel(&mut app)[2..7], now[2..7]);
    }
}

/// A viewer of a repository's uncommitted changes: `Cargo.toml`, which the
/// outline folds away, and two files of code.
fn watched(dir: &Path) -> (App, ChangeSet) {
    let git = |args: &[&str]| {
        let ok = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .status()
            .expect("git runs")
            .success();
        assert!(ok, "git {args:?}");
    };
    let write = |text: &str| {
        for path in ["Cargo.toml", "src/a.rs", "src/b.rs"] {
            std::fs::write(dir.join(path), text).expect("write");
        }
    };
    git(&["init", "-q", "-b", "main"]);
    std::fs::create_dir(dir.join("src")).expect("mkdir");
    write("a = 1\n");
    git(&["add", "-A"]);
    git(&["commit", "-q", "-m", "first"]);
    write("a = 2\n");
    let repo = Repo::discover(dir).expect("repo");
    let spec = repo.resolve(&[], false, false).expect("resolves");
    let mut set = ChangeSet::new(repo, spec, Revisions::default(), &[], false);
    let mut app = App::new(
        &Config::default(),
        Theme::default_theme(),
        "working tree".to_owned(),
        None,
        (120, 20),
        Indicators::Classic,
    );
    set.enumerate(|change| {
        app.event(Event::Enumerated(change));
        ControlFlow::Continue(())
    })
    .expect("enumerates");
    (app, set)
}

/// A list read again, or to its end, leaves the selection on its row, with
/// the file shown in a folded group.
#[test]
fn a_refresh_leaves_the_selection_where_it_is() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (mut app, mut set) = watched(dir.path());
    let top = Some(Item::Dir { open: true });
    app.outline_at_once();
    // Out of order, so the list is sorted at its end.
    app.event(Event::Enumerated(diff("src/0.rs").change));
    app.event(Event::EnumerationDone(None));
    screen(&mut app);
    assert_eq!(app.tree.item(), top, "listed to its end");
    for path in ["src/b.rs", "Cargo.toml"] {
        std::fs::write(dir.path().join(path), "a = 3\n").expect("write");
        let update = set.refresh(&[path.into()]).expect("refreshes");
        app.event(Event::Refreshed(update.expect("a change")));
        screen(&mut app);
        assert_eq!(app.tree.item(), top, "{path}");
    }
    // The diff's keys: the tree follows what's shown.
    press(&mut app, Key::Tab);
    screen(&mut app);
    assert_eq!(app.tree.item(), Some(Item::Dir { open: false }));
}

/// Outlines are asked for after everything the diff wants, once per
/// version, and one of an older version is dropped.
#[test]
fn outlines_are_read_last_and_once_per_version() {
    let mut app = outline_app(120, 20);
    app.outline_at_once();
    app.draw();
    let jobs = app.jobs();
    let first = jobs.iter().position(|j| matches!(j, Job::Outline { .. }));
    let first = first.expect("outlines asked for");
    assert!(first > 0, "the next file's diff comes first");
    assert!(
        jobs[first..]
            .iter()
            .all(|j| matches!(j, Job::Outline { .. }))
    );
    assert_eq!(asked(&app), [0, 1], "the folded test isn't");
    app.event(Event::Diffed(Done::Outline {
        file: 0,
        version: app.version(0) + 1000,
        result: read(&lib()),
    }));
    assert_eq!(asked(&app), [0, 1]);
    read_outlines(&mut app);
    assert_eq!(asked(&app), [] as [usize; 0]);
    app.doc.document.reread(1);
    assert_eq!(asked(&app), [1]);
}

/// A tap on a file opens it, on a change goes to it and on the more row
/// opens the rest; a right click on one lists its file's keys.
#[test]
fn the_mouse_works_on_the_outlines_rows() {
    let mut app = outline_app(120, 20);
    app.outline_at_once();
    read_outlines(&mut app);
    let click = |app: &mut App, text: &str| {
        let (x, y) = cell_of(app, text);
        app.event(Event::Input(Input::Click { x, y }));
        app.event(Event::Input(Input::Release { x, y }));
    };
    click(&mut app, "M lib.rs");
    assert_eq!(app.pane, Pane::Tree);
    click(&mut app, "D gone");
    assert_eq!(app.pane, Pane::Diff);
    assert_eq!(app.doc.landed(), Some((document::Side::Old, 44)));
    right_click(&mut app, "M late");
    let rows = menu_rows(&app);
    assert_eq!(rows[0], "Uses K");
    assert!(rows.contains(&"Mark viewed v".to_owned()), "{rows:?}");
    choose(&mut app, "Mark viewed");
    assert!(!app.doc.document.files()[0].viewed(), "only that change");
    right_click(&mut app, "M late");
    assert!(menu_rows(&app).contains(&"Mark unviewed v".to_owned()));
}

/// The row of the rest opens them in place and closes them again.
#[test]
fn the_more_row_opens_the_rest() {
    let fd = edit(
        "src/lib.rs",
        "fn a() {}\nfn b() {}\n",
        "fn a(x: u8) {}\nfn b() { 1 }\n",
    );
    let files = [fd.clone(), diff("src/more.rs"), diff("tests/api.rs")];
    let mut app = app_of_files(&files, (120, 20));
    app.outline_at_once();
    let version = app.version(0);
    app.event(Event::Diffed(Done::Outline {
        file: 0,
        version,
        result: read(&fd),
    }));
    typed(&mut app, "ljj");
    let more = Some(Item::Under {
        file: 0,
        at: Under::More,
    });
    assert_eq!(app.tree.item(), more);
    assert!(screen(&mut app).contains("▶ 1 more"));
    key(&mut app, 'l');
    let row = |app: &mut App| panel(app).iter().any(|row| row == "b b");
    assert!(row(&mut app), "{}", screen(&mut app));
    press(&mut app, Key::Enter);
    assert!(!row(&mut app));
    assert_eq!(app.tree.item(), more);
}

/// The outline takes the place of all files, which come back after it, and
/// all files end it; what's remembered of all files stays.
#[test]
fn the_outline_and_all_files_take_each_others_place() {
    let mut app = outline_app(120, 20);
    app.set_snapshots(Some([Snapshot::Index, Snapshot::Worktree]));
    press(&mut app, Key::Tab);
    key(&mut app, 'a');
    assert!(screen(&mut app).contains("All files"));
    app.take_remembered(true);
    typed(&mut app, "::");
    assert!(screen(&mut app).contains("┌ Outline · 3"));
    key(&mut app, ':');
    assert!(screen(&mut app).contains("All files"));
    assert_eq!(app.take_remembered(true), []);
    app.outline_at_once();
    key(&mut app, 'a');
    assert!(screen(&mut app).contains("All files"));
    key(&mut app, 'a');
    let shown = screen(&mut app);
    assert!(shown.contains("┌ Files · 3"), "{shown}");
}

/// In file view, a function gone from the version read shows where its
/// lines were.
#[test]
fn a_removed_function_shows_where_it_was_in_file_view() {
    let mut app = outline_app(120, 12);
    key(&mut app, 'l');
    app.outline_at_once();
    read_outlines(&mut app);
    typed(&mut app, "ljj");
    let shown = screen(&mut app);
    assert!(shown.contains("3 lines removed"), "{shown}");
}

/// With a file of a folded group shown, the outline starts at its top
/// rather than on the group, which a large diff has far below.
#[test]
fn the_outline_starts_at_the_top_with_a_groups_file_shown() {
    let mut app = outline_app(120, 20);
    key(&mut app, 'f');
    key(&mut app, 'f');
    assert_eq!(app.doc.document.pos.file, 2, "tests/api.rs");
    app.outline_at_once();
    assert_eq!(app.tree.item(), Some(Item::Dir { open: true }));
    key(&mut app, 'j');
    assert_eq!(app.tree.item(), Some(Item::File(0)));
}
