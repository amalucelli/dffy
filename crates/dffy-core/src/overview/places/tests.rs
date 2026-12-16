use std::fmt::Write as _;
use std::sync::LazyLock;

use proptest::prelude::*;

use super::super::Imports;
use super::*;
use crate::diff::{Options, Text, hunks};
use crate::git::{FileChange, FileDiff, Stat, Status};
use crate::highlight::Registry;
use crate::outline::Mentions;

static GRAMMARS: LazyLock<Registry> = LazyLock::new(Registry::builtin);

fn diff(path: &str, old: &str, new: &str) -> FileDiff {
    let [old, new] = [old, new].map(|text| Text::new(text.as_bytes().to_vec()));
    FileDiff {
        change: FileChange {
            path: path.into(),
            status: match (old.is_empty(), new.is_empty()) {
                (true, false) => Status::Added,
                (false, true) => Status::Deleted,
                _ => Status::Modified,
            },
            old: None,
            new: None,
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

/// A file of a change: its path, its text before and after, and what it
/// imports before and after.
type Put<'a> = (&'a str, [&'a str; 2], [&'a [&'a str]; 2]);

struct Change {
    overview: Overview,
    uses: Uses,
    codebase: Option<Codebase>,
}

impl Change {
    fn new(files: &[Put]) -> Self {
        let listed = files.iter().map(|(path, [old, new], _)| {
            let diff = diff(path, old, new);
            let lines = |text: &str| text.lines().count();
            let stat = Stat {
                added: lines(new),
                removed: lines(old),
                binary: None,
            };
            File::new(&diff.change, &stat, &GRAMMARS)
        });
        let mut out = Self {
            overview: Overview::new(listed.collect()),
            uses: Uses::default(),
            codebase: None,
        };
        for file in files {
            out.put(file);
        }
        out
    }

    /// The same, with all the code of its new side: the files and these,
    /// which it leaves alone.
    fn with_the_rest(files: &[Put], rest: &[(&str, &str)]) -> Self {
        let mut out = Self::new(files);
        let mut all = Uses::default();
        let changed = files.iter().map(|(path, [_, new], _)| (*path, *new));
        for (path, text) in changed.chain(rest.iter().copied()) {
            let diff = diff(path, "", text);
            let outline = crate::outline::Outline::of(&diff, &GRAMMARS).expect("compiles");
            let mentions = Mentions::of(&diff, &outline, &GRAMMARS);
            all.put(path.into(), &outline, mentions);
        }
        out.codebase = Some(Codebase::of(&all));
        out
    }

    fn put(&mut self, (path, [old, new], imports): &Put) {
        let diff = diff(path, old, new);
        let (outline, reading) = Reading::of(&diff, &GRAMMARS).expect("compiles");
        let mentions = Mentions::of(&diff, &outline, &GRAMMARS);
        self.uses.put((*path).into(), &outline, mentions);
        self.overview.read((*path).into(), reading);
        let imports = imports.map(|side| side.iter().map(|&path| path.into()).collect());
        self.overview.import((*path).into(), Imports(imports));
    }

    fn places(&self) -> Vec<Spot> {
        self.overview.places(&self.uses, self.codebase.as_ref())
    }

    /// Each place with its reasons.
    fn shown(&self) -> Vec<String> {
        (self.places().iter())
            .map(|of| {
                let at = match &of.at {
                    At::Definition { path, id, .. } => format!("{path} {}", id.name),
                    At::File(path) => path.to_string(),
                    At::Part(path) => format!("part {path}"),
                };
                format!("{at}: {:?}", of.reasons)
            })
            .collect()
    }
}

/// Lines of code that declare nothing.
fn lines(n: usize) -> String {
    "// A line.\n".repeat(n)
}

/// A new function of twelve lines, which nothing uses.
fn untested(name: &str) -> String {
    format!("pub fn {name}() {{\n{}}}\n", "    step();\n".repeat(10))
}

/// A call that takes what it calls at its word.
fn user(of: &str) -> String {
    format!("fn user() {{\n    {of}(1);\n}}\n")
}

const OLD: &str = "pub fn shared_one(a: u8) {}\n\npub fn shared_two(a: u8) {}\n";
const NEW: &str = "pub fn shared_one(a: u16) {}\n\npub fn shared_two(a: u16) {}\n";

#[test]
fn the_places_come_in_order() {
    let [one, two] = [user("shared_one"), user("shared_one")];
    let slight = user("shared_two");
    let (untested, long) = (untested("untested"), lines(400));
    let change = Change::new(&[
        ("base/a.rs", [OLD, NEW], [&[], &[]]),
        ("use/one.rs", ["\n", &one], [&[], &[]]),
        ("use/two.rs", ["\n", &two], [&[], &[]]),
        ("use/three.rs", ["\n", &slight], [&[], &[]]),
        ("use/four.rs", ["\n", &untested], [&[], &[]]),
        ("fresh/a.rs", ["", &lines(300)], [&[], &[]]),
        ("edited/a.rs", ["\n", &long], [&[], &["fresh/a.rs"]]),
        ("edited/b.rs", ["\n", &long], [&[], &[]]),
        ("edited/c.rs", ["\n", &long], [&[], &[]]),
        ("docs/a.md", ["", &long], [&[], &[]]),
    ]);
    assert_eq!(
        change.shown(),
        [
            "part fresh/a: [ImportedBy(1)]",
            "use/four.rs untested: [Unreached(1)]",
            "edited/a.rs: [Edited]",
            "edited/b.rs: [Edited]",
            "edited/c.rs: [Edited]",
            "base/a.rs shared_one: [BuiltWith(2)]",
            "base/a.rs shared_two: [BuiltWith(1)]",
        ]
    );
}

/// The places a person looks at are files and parts: a definition is its
/// file, with its reasons. A file that changes most has the stronger
/// reasons there are of it first, and one that has none goes last.
#[test]
fn the_files_to_look_at_have_their_definitions_reasons() {
    let [one, two] = [user("shared_one"), user("shared_one")];
    let long = lines(400);
    let runs =
        format!("{long}fn run() {{\n    std::process::Command::new(\"ssh\").status();\n}}\n");
    let unreached = format!("{long}{}", untested("unreached"));
    let change = Change::new(&[
        ("base/a.rs", [OLD, NEW], [&[], &[]]),
        ("use/one.rs", ["\n", &one], [&[], &[]]),
        ("use/two.rs", ["\n", &two], [&[], &[]]),
        ("edited/a.rs", ["\n", &long], [&[], &[]]),
        ("edited/b.rs", ["\n", &runs], [&[], &[]]),
        ("edited/c.rs", ["\n", &unreached], [&[], &[]]),
    ]);
    let mut overview = change.overview;
    let evidence = super::super::Evidence::of(&diff("edited/b.rs", "\n", &runs), &GRAMMARS);
    overview.witness("edited/b.rs".into(), evidence);
    let sure = overview.sure(&change.uses, None);
    let spots = overview.files_to_look_at(&change.uses, None, &sure);
    let shown: Vec<String> = (spots.iter())
        .map(|of| {
            let at = match &of.at {
                At::Definition { path, id, .. } => format!("{path} {}", id.name),
                At::File(path) => path.to_string(),
                At::Part(path) => format!("part {path}"),
            };
            format!("{at}: {:?}", of.reasons)
        })
        .collect();
    assert_eq!(
        shown,
        [
            "edited/b.rs: [Powers(1), Edited]",
            "edited/c.rs: [Unreached(1), Edited]",
            "base/a.rs: [BuiltWith(2), Exposed]",
            "edited/a.rs: [Edited]",
        ]
    );
}

/// What `sure` says no test calls directly in a file that changes most is
/// a reason of the file's, as tests may reach it through other code.
#[test]
fn a_file_that_changes_most_has_its_untested_functions() {
    use super::super::{Fact, Kind, Seen};
    let long = lines(400);
    let change = Change::new(&[("edited/a.rs", ["\n", &long], [&[], &[]])]);
    let seen = |line: usize| Seen {
        path: "edited/a.rs".into(),
        side: crate::view::Side::New,
        lines: line..line + 1,
        text: "".into(),
        about: Some("count_newer".into()),
    };
    let sure = Sure {
        look: vec![Fact {
            kind: Kind::Untested,
            places: vec![seen(10), seen(20)],
        }],
        ..Sure::default()
    };
    let spots = (change.overview).files_to_look_at(&change.uses, None, &sure);
    let reasons: Vec<&[Because]> = spots.iter().map(|of| &*of.reasons).collect();
    assert_eq!(reasons, [&[Because::Untested(2), Because::Edited][..]]);
}

/// A declaration that nothing checks the uses of comes first, then what
/// changed silently, and last what a build finds.
#[test]
fn what_no_build_finds_comes_first() {
    let body = |x: &str, name: &str| format!("pub fn {name}() {{\n    {x};\n    2;\n}}\n");
    let [one, two] = ["1", "2"].map(|x| body(x, "silent_one"));
    let callers = ["a", "b", "c"].map(|name| body("silent_one()", name));
    let [a, b, c] = &callers;
    let rest = [("rest/a.rs", &**a), ("rest/b.rs", b), ("rest/c.rs", c)];
    let python = ["(a)", "(a, b)"].map(|args| format!("def scripted_one{args}:\n    a()\n"));
    let long = lines(400);
    let change = Change::with_the_rest(
        &[
            ("base/a.rs", [OLD, NEW], [&[], &[]]),
            ("base/b.rs", [&one, &two], [&[], &[]]),
            ("py/a.py", [&python[0], &python[1]], [&[], &[]]),
            (
                "py/b.py",
                ["\n", "from .a import scripted_one\nscripted_one(1)\n"],
                [&[], &[]],
            ),
            ("use/one.rs", ["\n", &user("shared_one")], [&[], &[]]),
            ("edited/a.rs", ["\n", &long], [&[], &[]]),
            ("edited/b.rs", ["\n", &long], [&[], &[]]),
            ("edited/c.rs", ["\n", &long], [&[], &[]]),
        ],
        &rest,
    );
    let shown = change.shown();
    let named: Vec<&str> = (shown.iter())
        .filter_map(|of| of.split_once(['(', '{', '[']).map(|(name, _)| name))
        .collect();
    assert_eq!(
        named,
        [
            "py/a.py scripted_one: ",
            "base/b.rs silent_one: ",
            "edited/a.rs: ",
            "edited/b.rs: ",
            "edited/c.rs: ",
            "base/a.rs shared_one: ",
            "base/a.rs shared_two: ",
        ]
    );
    assert!(shown[1].contains("Silent(Risk { what: Body"), "{shown:?}");
}

/// What changed silently and others rely on is code whose declaration
/// didn't change, which a list of what could break says by that, and it
/// says whether only a function's body did.
#[test]
fn what_others_rely_on_kept_its_declaration() {
    let body = |x: &str, name: &str| format!("pub fn {name}() {{\n    {x};\n    2;\n}}\n");
    let [one, two] = ["1", "2"].map(|x| body(x, "silent_one"));
    let both = [
        body("1", "both_one"),
        body("1", "both_one").replace("()", "(a: u8)"),
    ];
    let both = [both[0].as_str(), &both[1].replace("1;", "a;")];
    let callers = ["a", "b", "c"].map(|name| body("silent_one(); both_one(1)", name));
    let [a, b, c] = &callers;
    let rest = [("rest/a.rs", &**a), ("rest/b.rs", b), ("rest/c.rs", c)];
    let change = Change::with_the_rest(
        &[
            ("base/b.rs", [&one, &two], [&[], &[]]),
            ("base/c.rs", both, [&[], &[]]),
        ],
        &rest,
    );
    let relied = (change.overview).relied_on(&change.uses, change.codebase.as_ref());
    let said: Vec<(&str, bool)> = (relied.iter())
        .map(|of| (&*of.id.name, of.body_only))
        .collect();
    assert_eq!(said, [("silent_one", true)], "{relied:?}");
}

/// An import that a part starts to make, at the file that makes it.
#[test]
fn a_new_arrow_is_a_place() {
    let long = lines(50);
    let (a, b) = (["\n", &*long], ["\n", &*long]);
    let change = Change::new(&[
        ("api/a.rs", a, [&[], &["store/a.rs"]]),
        ("store/a.rs", b, [&["api/a.rs"], &["api/a.rs"]]),
    ]);
    // Until the files left alone say it isn't, it's taken to have been there.
    assert_eq!(
        change.shown(),
        ["api/a.rs: [Edited]", "store/a.rs: [Edited]"]
    );
    let files = [("api/a.rs", a), ("store/a.rs", b)];
    let mut overview = change.overview;
    let dir = tempfile::tempdir().expect("tempdir");
    let repo = repository(dir.path(), &files.map(|(path, [old, _])| (path, old)));
    let spec = repo.resolve(&["HEAD"], false, false).expect("resolves");
    let snapshots = spec.snapshots(false).expect("two sides");
    let diff = crate::navigate::Diff {
        snapshots,
        changes: &[],
        options: Options::default(),
    };
    let shared = crate::navigate::Shared::new();
    let side = crate::view::Side::Old;
    let navigator = crate::navigate::Navigator::new(&repo, &GRAMMARS, &shared, &diff, side);
    overview.settle(&repo, &navigator.expect("lists"), &GRAMMARS);
    let settled = Change {
        overview,
        uses: change.uses,
        codebase: None,
    };
    assert_eq!(settled.shown()[0], "api/a.rs: [Imports(1), Edited]");
}

fn repository(dir: &std::path::Path, files: &[(&str, &str)]) -> crate::git::Repo {
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .output()
            .expect("git runs");
        assert!(out.status.success(), "git {args:?}");
    };
    git(&["init", "-q", "-b", "main"]);
    for (path, text) in files {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("mkdir");
        std::fs::write(path, text).expect("write");
    }
    git(&["add", "-A"]);
    git(&["commit", "-q", "-m", "files"]);
    crate::git::Repo::discover(dir).expect("a repository")
}

/// What's in a file or a part that's a place is a reason of that.
#[test]
fn places_that_overlap_are_one() {
    let [one, two] = [user("shared_one"), user("shared_one")];
    let code = [untested("one"), untested("two")].concat();
    let base = format!("{OLD}{}", lines(90));
    let now = format!("{NEW}{}", lines(180));
    let change = Change::new(&[
        ("base/a.rs", [&base, &now], [&[], &[]]),
        ("use/one.rs", ["\n", &one], [&[], &[]]),
        ("use/two.rs", ["\n", &two], [&[], &[]]),
        ("fresh/a.rs", ["", &code], [&[], &[]]),
        ("fresh/b.rs", ["", &code], [&[], &[]]),
    ]);
    assert_eq!(
        change.shown(),
        [
            "part fresh: [New, Unreached(4)]",
            "base/a.rs: [Edited, BuiltWith(2), Exposed]",
            "use/one.rs: [Edited]",
            "use/two.rs: [Edited]",
        ]
    );
}

#[test]
fn a_change_of_docs_has_no_places() {
    let long = lines(50);
    let change = Change::new(&[("README.md", ["", &long], [&[], &[]])]);
    assert_eq!(change.shown(), [""; 0]);
    assert_eq!(Change::new(&[]).shown(), [""; 0]);
}

/// The digests of the places of a change with one line in each of these: a
/// definition, a part and a file. The file has that beside the definition
/// too.
fn digests(definition: &str, part: &str, file: &str) -> Vec<Option<u64>> {
    let [one, two] = [user("shared_one"), user("shared_one")];
    let base = format!("pub fn shared_one(a: u16) {{ {definition} }}\n{file}\n");
    let fresh = format!("{part}\n{}", lines(300));
    let (long, edited) = (lines(400), format!("{}{file}\n", lines(400)));
    let change = Change::new(&[
        ("base/a.rs", [OLD, &base], [&[], &[]]),
        ("use/one.rs", ["\n", &one], [&[], &[]]),
        ("use/two.rs", ["\n", &two], [&[], &[]]),
        ("fresh/a.rs", ["", &fresh], [&[], &[]]),
        ("fresh/b.rs", ["", "x\n"], [&[], &[]]),
        ("edited/a.rs", ["\n", &edited], [&[], &[]]),
        ("edited/b.rs", ["\n", &long], [&[], &[]]),
        ("edited/c.rs", ["\n", &long], [&[], &[]]),
    ]);
    let (shown, places) = (change.shown(), change.places());
    let named = [
        "base/a.rs shared_one: [BuiltWith(2)]",
        "part fresh: [New]",
        "edited/a.rs: [Edited]",
    ];
    let at = named.map(|name| shown.iter().position(|of| of == name).expect(name));
    at.map(|at| places[at].digest).to_vec()
}

/// A place's digest changes with its own code, whatever else does: a
/// definition's, and the changed lines of a file or a part, whether or not
/// they're in a definition.
#[test]
fn a_digest_is_of_the_places_code() {
    let was = digests("1;", "// One.", "// One.");
    assert!(was.iter().all(Option::is_some), "{was:?}");
    assert_eq!(digests("1;", "// One.", "// One."), was);
    for (now, want) in [
        (digests("2;", "// One.", "// One."), [true, false, false]),
        (digests("1;", "// Two.", "// One."), [false, true, false]),
        (digests("1;", "// One.", "// Two."), [false, false, true]),
    ] {
        let differs: Vec<bool> = now.iter().zip(&was).map(|(now, was)| now != was).collect();
        assert_eq!(differs, want);
    }
}

/// Until all it holds is read, what a place's code is isn't known.
#[test]
fn a_place_not_all_read_has_no_digest() {
    let long = lines(300);
    let files: [Put; 3] = [
        ("fresh/a.rs", ["", &long], [&[], &[]]),
        ("fresh/b.rs", ["", "x\n"], [&[], &[]]),
        ("use/a.rs", ["\n", &lines(1000)], [&[], &["fresh/a.rs"]]),
    ];
    let mut change = Change::new(&files);
    assert_eq!(change.shown()[0], "part fresh: [ImportedBy(1)]");
    assert!(change.places()[0].digest.is_some());
    change.uses.remove("fresh/b.rs".into());
    assert_eq!(change.places()[0].digest, None);
}

/// By part, the one with the most that no test reaches first.
#[test]
fn what_tests_reach_is_counted_by_part() {
    let one = untested("one_a");
    let two = [untested("two_a"), untested("two_b")].concat();
    let long = |text: &str| format!("{text}{}", lines(90));
    let test = "#[test]\nfn t() {\n    two_a();\n}\n";
    let changed = untested("old_a").replacen("step", "other", 1);
    let change = Change::new(&[
        ("one/a.rs", ["\n", &long(&one)], [&[], &[]]),
        ("two/a.rs", ["\n", &long(&two)], [&[], &[]]),
        (
            "three/a.rs",
            [&untested("old_a"), &long(&changed)],
            [&[], &[]],
        ),
        ("tests/a.rs", ["", test], [&[], &[]]),
    ]);
    let reached = change.uses.reached(None);
    let found: Vec<String> = (change.overview.checked(&reached).iter())
        .map(|of| {
            let part = of.part.map(|part| &change.overview.parts()[part]);
            let name = part.and_then(|part| part.name.as_deref());
            let counts = [of.reached, of.unknown, of.unreached];
            format!("{} {counts:?}", name.unwrap_or_default())
        })
        .collect();
    assert_eq!(
        found,
        ["two/a [1, 0, 1]", "one/a [0, 0, 1]", "three/a [0, 1, 0]"]
    );
}

/// Texts of files, some of which use others.
const TEXTS: [&str; 6] = [
    OLD,
    NEW,
    "fn user() {\n    shared_one(1);\n    shared_two(1);\n}\n",
    "#[test]\nfn t() {\n    shared_one(1);\n}\n",
    "",
    "pub fn untested() {\n    a();\n    b();\n    c();\n    d();\n    e();\n    f();\n    g();\n    h();\n}\n",
];

const PATHS: [&str; 6] = [
    "one/a.rs",
    "one/b.rs",
    "two/a.rs",
    "two/b/c.rs",
    "tests/a.rs",
    "three.rs",
];

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Files that come in any order, and come again, have the places they'd
    /// have had had they come once, in order.
    #[test]
    fn places_depend_on_the_files_alone(
        files in prop::collection::vec((0..TEXTS.len(), 0..TEXTS.len(), 0..PATHS.len()), PATHS.len()),
        before in prop::collection::vec((0..PATHS.len(), 0..TEXTS.len()), 0..6),
        order in Just((0..PATHS.len()).collect::<Vec<_>>()).prop_shuffle(),
    ) {
        let import = PATHS.map(|path| [path]);
        let of: Vec<Put> = (files.iter().zip(PATHS))
            .map(|(&(old, new, to), path)| (path, [TEXTS[old], TEXTS[new]], [&[][..], &import[to][..]]))
            .collect();
        let once = Change::new(&of);
        let mut again = Change::new(&of);
        for (file, text) in before {
            again.put(&(PATHS[file], ["", TEXTS[text]], [&[], &[]]));
        }
        for at in order {
            again.put(&of[at]);
        }
        let (once, again) = (once.places(), again.places());
        prop_assert!(once.len() <= MOST);
        for (i, spot) in once.iter().enumerate() {
            prop_assert!(!spot.reasons.is_empty());
            prop_assert!(once[..i].iter().all(|other| other.at != spot.at));
        }
        let mut text = String::new();
        let _ = write!(text, "{once:?}");
        prop_assert_eq!(&once, &again, "{}", text);
    }
}
