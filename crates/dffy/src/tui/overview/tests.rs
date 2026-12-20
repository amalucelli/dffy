use super::*;
use dffy_core::diff::{Text as Lines, hunks};
use dffy_core::git::{Mode, Side as GitSide, Status};
use dffy_core::outline::Mentions;

/// The file at `path`, gone from `old` to `new`; added or deleted when
/// either is empty.
fn edit(path: &str, old: &str, new: &str) -> FileDiff {
    let side = Some(GitSide::Worktree {
        mode: Mode::File,
        id: None,
    });
    let (old_side, new_side) = (
        side.filter(|_| !old.is_empty()),
        side.filter(|_| !new.is_empty()),
    );
    let (old, new) = (Lines::new(old.into()), Lines::new(new.into()));
    FileDiff {
        change: FileChange {
            path: path.into(),
            status: match (old_side, new_side) {
                (None, _) => Status::Added,
                (_, None) => Status::Deleted,
                _ => Status::Modified,
            },
            old: old_side,
            new: new_side,
            staging: None,
        },
        hunks: hunks(&old, &new, &Options::default()),
        old,
        new,
        binary: false,
        too_large: false,
        note: None,
    }
}

/// What's made of `files`, each read as a worker reads it, or of the list
/// alone.
fn model(files: &[FileDiff], read: bool) -> Model {
    let (gather, links) = (Gather::default(), Links::default());
    let registry = crate::grammars();
    let list = files.iter().map(|diff| {
        let added = diff.hunks.iter().flat_map(|hunk| &hunk.lines);
        let added = added.filter(|line| line.kind == dffy_core::diff::LineKind::Added);
        let counts = Counts {
            added: added.count(),
            removed: 0,
        };
        (diff.change.clone(), counts)
    });
    gather.list(list.collect());
    let sides = Sides::new(None);
    if read {
        for diff in files {
            let (outline, reading) = Reading::of(diff, registry).expect("compiles");
            let mentions = Mentions::of(diff, &outline, registry);
            let path = &diff.change.path;
            links.read(path.clone(), Arc::new(outline), mentions);
            let facts = Facts {
                reading,
                ..Facts::default()
            };
            gather.read(path.clone(), facts);
        }
    }
    let options = Options::default();
    let whole = Whole {
        sides: &sides,
        options: &options,
        places: true,
        subject: None,
        only: None,
        others: &Others::default(),
    };
    gather.model(&links, read.then_some(&whole), (None, &[]), None, registry)
}

/// The size and the parts come from the list, and the rest once every file
/// is read.
#[test]
fn the_list_tells_the_size_and_the_parts() {
    let files = [
        edit("src/a.rs", "fn a() {}\n", "fn a(x: u8) {}\n"),
        edit("new/b.rs", "", "fn b() { a(1); }\n"),
        edit("README.md", "# a\n", "# b\n"),
    ];
    let listed = model(&files, false);
    assert_eq!(listed.sure.size.code.files, 2);
    assert_eq!(listed.sure.size.docs.files, 1);
    let parts: Vec<_> = listed.parts.iter().map(|p| (&*p.name, p.state)).collect();
    assert_eq!(parts, [("new/b", State::New), ("a", State::Changed)]);
    assert!(listed.told.is_none());

    let read = model(&files, true);
    let told = read.told.expect("every file's read");
    assert_eq!(told.edits, [0, 1]);
    let of: Vec<_> = (told.breaks.iter()).map(|b| (&*b.name, &*b.at)).collect();
    assert_eq!(of, [("a", "used in another file")]);
    let Text::Changed([old, new]) = &told.breaks[0].text else {
        panic!("{:?}", told.breaks[0].text)
    };
    assert_eq!([&*old.text, &*new.text], ["()", "(x: u8)"]);
    let places = told.places.expect("they're read too");
    let said = places
        .iter()
        .map(|place| format!("{}: {}: {}", place.name, place.means, place.why));
    assert_eq!(
        said.collect::<Vec<_>>(),
        [
            "new/b: new, 1 line: much of what's new",
            "src/a.rs: +1 line: used in another file · among the files changed most",
        ]
    );
}

/// A place whose code changed silently, and whose declarations other files
/// use, says both measures in one reason, each as what could break says it.
#[test]
fn a_place_used_two_ways_says_both_at_once() {
    use dffy_core::outline::{Reach, Risk, Silently};
    use dffy_core::overview::{At, Because, Spot};
    let risk = |users| Risk {
        what: Silently::Body,
        slight: false,
        files: 3,
        users,
        reach: Reach::Directly,
    };
    let spot = |reasons| Spot {
        at: At::File("src/a.rs".into()),
        reasons,
    };
    let spots = [
        spot(vec![Because::Silent(risk(23)), Because::BuiltWith(3)]),
        spot(vec![Because::Silent(risk(1)), Because::Edited]),
        spot(vec![Because::Edited, Because::BuiltWith(1)]),
    ];
    let said: Vec<String> = places::places(&spots, &Overview::default())
        .into_iter()
        .map(|place| place.why)
        .collect();
    assert_eq!(
        said,
        [
            "used by 23 functions and in 3 files",
            "used by 1 function · among the files changed most",
            "among the files changed most · used in another file",
        ]
    );
}

/// What could break is one list of what other files use: the declarations
/// that changed, and the code that changed silently, each once, the most
/// used first and what only its own file uses last.
#[test]
fn what_could_break_is_one_list() {
    let files = [
        edit("src/a.rs", "fn a() {}\n", "fn a(x: u8) {}\n"),
        edit("new/b.rs", "", "fn b() { a(1); }\n"),
    ];
    let (gather, links) = (Gather::default(), Links::default());
    let registry = crate::grammars();
    gather.list(
        (files.iter())
            .map(|diff| (diff.change.clone(), Counts::default()))
            .collect(),
    );
    for diff in &files {
        let (outline, reading) = Reading::of(diff, registry).expect("compiles");
        let mentions = Mentions::of(diff, &outline, registry);
        links.read(diff.change.path.clone(), Arc::new(outline), mentions);
        let facts = Facts {
            reading,
            ..Facts::default()
        };
        gather.read(diff.change.path.clone(), facts);
    }
    gather.model(&links, None, (None, &[]), None, registry);
    let relied = |name: &str, files: usize, what| Relied {
        body_only: name != "known",
        path: "src/c.rs".into(),
        id: Id {
            container: None,
            kind: DefinitionKind::Function,
            name: name.into(),
            nth: 0,
        },
        place: dffy_core::outline::Place {
            side: Side::New,
            lines: 0..1,
        },
        risk: Risk {
            what,
            slight: false,
            files,
            users: 4,
            reach: dffy_core::outline::Reach::No,
        },
    };
    let relied = [
        relied("alone", 0, Silently::Body),
        relied("most", 3, Silently::Body),
        relied("valued", 1, Silently::Value),
        relied("known", 2, Silently::Body),
    ];
    let joined = lock(&gather.joined);
    let told = links.told(|uses| Told::new(&joined.overview, uses, Some(&relied)));
    let of: Vec<String> = (told.breaks.iter())
        .map(|b| {
            let text = match &b.text {
                Text::Words(says) => says.clone(),
                Text::Changed(_) => "changed".to_owned(),
                Text::Removed(_) => "removed".to_owned(),
            };
            format!("{} · {} · {text}", b.name, b.at)
        })
        .collect();
    assert_eq!(
        of,
        [
            "most · used in 3 files · same signature, new body",
            "known · used in 2 files · its code changed",
            "a · used in another file · changed",
            "valued · used in another file · same declaration, new value",
            "alone · used by 4 functions in its file · same signature, new body",
        ]
    );
    // The heading counts what's listed.
    assert_eq!((told.breakable, told.used), (5, 4));
    assert_eq!(told.declarations, [5, 4]);
}

/// The places are of the files as they are: not before the code that the
/// change leaves alone is read, nor once a file's another.
#[test]
fn the_places_wait_for_the_rest_of_the_code() {
    let (gather, links) = (Gather::default(), Links::default());
    let (sides, options) = (Sides::new(None), Options::default());
    let file = edit("src/a.rs", "", "pub fn a() {}\n");
    gather.list(vec![(file.change, Counts::default())]);
    let known = |places| {
        let whole = Whole {
            sides: &sides,
            options: &options,
            places,
            subject: None,
            only: None,
            others: &Others::default(),
        };
        let model = gather.model(&links, Some(&whole), (None, &[]), None, crate::grammars());
        model.told.expect("every file's read").places.is_some()
    };
    assert_eq!(
        [known(false), known(true), known(false)],
        [false, true, true]
    );
    gather.read("src/a.rs".into(), Facts::default());
    assert!(!known(false));
    sides.stop();
    assert!(!known(true), "nobody wants them");
}

/// A file read before the list has it, as one that's back in the diff, is
/// read all the same.
#[test]
fn a_file_may_be_read_before_it_is_listed() {
    let (gather, links) = (Gather::default(), Links::default());
    let (sides, options) = (Sides::new(None), Options::default());
    let file = edit("src/a.rs", "pub fn a() {}\n", "pub fn a(x: u8) {}\n");
    let edits = || {
        let whole = Whole {
            sides: &sides,
            options: &options,
            places: false,
            subject: None,
            only: None,
            others: &Others::default(),
        };
        let model = gather.model(&links, Some(&whole), (None, &[]), None, crate::grammars());
        model.told.expect("told").edits
    };
    let (_, reading) = Reading::of(&file, crate::grammars()).expect("compiles");
    let facts = Facts {
        reading,
        ..Facts::default()
    };
    gather.read("src/a.rs".into(), facts);
    assert_eq!(edits(), Vec::<usize>::new());
    gather.list(vec![(file.change, Counts::default())]);
    assert_eq!(edits(), [1]);
}

/// A file that couldn't be read is counted, until it's read or goes.
#[test]
fn files_that_could_not_be_read_are_counted() {
    let files = [
        edit("src/a.rs", "fn a() {}\n", "fn a(x: u8) {}\n"),
        edit("src/b.rs", "fn b() {}\n", "fn b(x: u8) {}\n"),
    ];
    let (gather, links) = (Gather::default(), Links::default());
    let list = |files: &[FileDiff]| {
        let counts = Counts::default();
        files.iter().map(|f| (f.change.clone(), counts)).collect()
    };
    let (sides, options) = (Sides::new(None), Options::default());
    let unread = || {
        let whole = Whole {
            sides: &sides,
            options: &options,
            places: false,
            subject: None,
            only: None,
            others: &Others::default(),
        };
        let model = gather.model(&links, Some(&whole), (None, &[]), None, crate::grammars());
        model.told.expect("told").unread
    };
    gather.list(list(&files));
    for file in &files {
        gather.read(file.change.path.clone(), Facts::unread());
    }
    assert_eq!(unread(), 2);
    gather.read("src/a.rs".into(), Facts::default());
    assert_eq!(unread(), 1);
    gather.list(list(&files[..1]));
    assert_eq!(unread(), 0);
}

/// A change of one file alone, or of none of code, has nothing to break.
#[test]
fn what_is_new_breaks_nothing() {
    let read = model(&[edit("src/a.rs", "", "pub fn a() {}\n")], true);
    let told = read.told.expect("read");
    assert_eq!((told.breakable, told.breaks.len()), (0, 0));
}

/// A name that's part of another word isn't taken for it, and what comes
/// before it that differs shows.
#[test]
fn a_declaration_starts_after_its_name() {
    let texts = |old: &str, new: &str, name: &str| match declared(old, Some(new), name) {
        Text::Changed([old, new]) => [old.text, new.text],
        other => panic!("{other:?}"),
    };
    assert_eq!(
        texts("pub fn b(x: u8)", "pub fn b()", "b"),
        ["(x: u8)", "()"]
    );
    assert_eq!(texts("pub b: u8", "pub b: u16", "b"), ["u8", "u16"]);
    assert_eq!(
        texts("int f(a)", "void f(a)", "f"),
        ["int f(a)", "void f(a)"]
    );
    assert_eq!(
        texts("pub(crate) a", "pub a", "a"),
        ["pub(crate) a", "pub a"]
    );
}

#[test]
fn authors_text_is_escaped() {
    let Text::Changed([old, _]) = declared("fn a(\u{1b}[31m)", Some("fn a(x)"), "a") else {
        panic!("changed")
    };
    assert_eq!(old.text, "(^[[31m)");
}

/// What differs is marked as the diff marks it. Where the diff would mark
/// nothing, too little being alike, all between what both start and end
/// with is, in whole words.
#[test]
fn what_differs_is_marked_however_little_is_alike() {
    let of = |old: &str, new: &str| {
        compared(old.to_owned(), new.to_owned()).map(|m| {
            let marks = m.emphasis.iter().map(|r| m.text[r.clone()].to_owned());
            marks.collect::<Vec<_>>()
        })
    };
    assert_eq!(of("(x: u8)", "(x: u16)"), [["u8"], ["u16"]]);
    let [old, new] = of("(x: u8)", "(x: u8) -> Result<Vec<String>, std::io::Error>");
    assert_eq!(old.len(), 0);
    assert_eq!(new, [" -> Result<Vec<String>, std::io::Error>"]);
    assert_eq!(of("alpha", "(x: Vec<u8>)"), [["alpha"], ["(x: Vec<u8>)"]]);
    assert_eq!(
        of(
            "Vec<(u64, plugin::agent::Request)>",
            "Vec<(u64, AgentRequest, Cwd)>"
        ),
        [["plugin::agent::Request"], ["AgentRequest, Cwd"]]
    );
    assert_eq!(of("u8", "u16"), [["u8"], ["u16"]]);
    assert_eq!(of("naïve", "naïveté"), [["naïve"], ["naïveté"]]);
}

/// It's known where two differ, whether that's marked or not.
#[test]
fn what_differs_is_known() {
    let of = |old: &str, new: &str| {
        compared(old.to_owned(), new.to_owned()).map(|m| {
            (
                m.emphasis.len(),
                m.shown
                    .iter()
                    .map(|r| m.text[r.clone()].to_owned())
                    .collect::<Vec<_>>(),
            )
        })
    };
    let [(_, old), (_, new)] = of("(x: u8, y: u8)", "(x: u16, y: u8)");
    assert_eq!((old, new), (vec!["u8".to_owned()], vec!["u16".to_owned()]));
    let [(marks, at), _] = of("(x: u8)", "(x: u8, y: u8)");
    assert_eq!(
        (marks, at.concat()),
        (0, String::new()),
        "where there's more"
    );
    let [(_, old), (_, new)] = of("alpha", "(x: Vec<u8>) -> bool");
    assert_eq!(
        [old.concat(), new.concat()],
        ["alpha", "(x: Vec<u8>) -> bool"]
    );
}

#[test]
fn a_file_is_named_with_its_folder() {
    for (path, name) in [
        ("a.rs", "a.rs"),
        ("src/a.rs", "src/a.rs"),
        ("crates/dffy/src/tui/a.rs", "tui/a.rs"),
    ] {
        assert_eq!(file_name(path.into()), name);
    }
}

/// Files that a list names alike are named by more of their folders, as
/// many as tell them apart, and the others as they are.
#[test]
fn files_listed_together_are_named_apart() {
    let paths_of = [
        "crates/dffy/src/tui/overview/places.rs",
        "crates/dffy-core/src/overview/places.rs",
        "crates/dffy/src/tui/app.rs",
        "src/places.rs",
    ];
    let paths: Vec<&BStr> = (paths_of.iter())
        .map(|path| path.as_bytes().as_bstr())
        .collect();
    assert_eq!(
        file_names(&paths),
        [
            "tui/overview/places.rs",
            "src/overview/places.rs",
            "tui/app.rs",
            "src/places.rs",
        ]
    );
    let same = ["a/b.rs".as_bytes().as_bstr(); 2];
    assert_eq!(file_names(&same), ["a/b.rs", "a/b.rs"]);
    let spot = |path: &str| Spot {
        at: overview::At::File(path.into()),
        reasons: vec![overview::Because::Edited],
    };
    let spots = [spot(paths_of[0]), spot(paths_of[1])];
    let named = places::places(&spots, &Overview::default());
    let named: Vec<&str> = named.iter().map(|place| place.name.as_str()).collect();
    assert_eq!(named, ["tui/overview/places.rs", "src/overview/places.rs"]);
}
