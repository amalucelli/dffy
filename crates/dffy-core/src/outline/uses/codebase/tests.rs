use std::path::Path;
use std::process::Command;

use proptest::prelude::*;

use super::super::super::tests::{GRAMMARS, diff};
use super::super::{Reached, Risk, Silent};
use super::*;
use crate::navigate::{Diff, Shared, changes_between};
use crate::view;

/// A repository that had the files `old`, each with its text, and now has
/// `new` of them.
pub(in super::super) struct Fixture {
    _dir: tempfile::TempDir,
    pub(in super::super) uses: Uses,
    pub(in super::super) codebase: Codebase,
}

fn write(dir: &Path, files: &[(&str, &str)]) {
    for (path, text) in files {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("mkdir");
        std::fs::write(path, text).expect("write");
    }
}

impl Fixture {
    pub(in super::super) fn new(old: &[(&str, &str)], new: &[(&str, &str)]) -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let git = |args: &[&str]| {
            let out = Command::new("git")
                .arg("-C")
                .arg(dir.path())
                .args(["-c", "user.name=t", "-c", "user.email=t@t"])
                .args(["-c", "commit.gpgsign=false"])
                .args(args)
                .output()
                .expect("git runs");
            assert!(out.status.success(), "git {args:?}");
        };
        git(&["init", "-q", "-b", "main"]);
        write(dir.path(), old);
        git(&["add", "-A"]);
        git(&["commit", "-q", "-m", "files"]);
        write(dir.path(), new);

        let repo = Repo::discover(dir.path()).expect("a repository");
        let spec = repo.resolve(&[], false, false).expect("resolves");
        let snapshots = spec.snapshots(false).expect("two sides");
        let changes = changes_between(&repo, snapshots).expect("lists");
        let diff = Diff {
            snapshots,
            changes: &changes,
            options: Options::default(),
        };
        let side = view::Side::New;
        let navigator = Navigator::new(&repo, &GRAMMARS, &Shared::new(), &diff, side);
        let navigator = navigator.expect("lists");
        let mut uses = Uses::default();
        for change in &changes {
            let read = repo.file_diff(change.clone(), &diff.options);
            let read = read.expect("diffs");
            let outline = Outline::of(&read, &GRAMMARS).expect("compiles");
            let mentions = Mentions::of(&read, &outline, &GRAMMARS);
            uses.put(change.path.clone(), &outline, mentions);
        }
        Self {
            codebase: Codebase::read(&repo, &navigator, &GRAMMARS, || false).expect("few files"),
            uses,
            _dir: dir,
        }
    }
}

/// `name` as a function of a few lines that calls `calls`.
fn function(name: &str, calls: &str) -> String {
    format!("pub fn {name}() {{\n    {calls};\n    more();\n}}\n\n")
}

/// The code and the tests that the change leaves alone tell of the rest.
#[test]
fn all_of_a_side_is_read_for_its_tests() {
    let code = |calls: &str| function("tested_one", calls) + &function("another_one", calls);
    let (old, new) = (code("1"), code("2"));
    let f = Fixture::new(
        &[
            ("src/a.rs", &old),
            ("src/between.rs", &function("between_them", "tested_one()")),
            ("tests/a.rs", "#[test]\nfn t() {\n    between_them();\n}\n"),
        ],
        &[
            ("src/a.rs", &new),
            ("src/new.rs", &function("new_one", "1")),
        ],
    );
    let shown = |reached: Vec<Reached>| -> Vec<String> {
        let shown = reached
            .iter()
            .map(|of| format!("{} {:?}", of.id.name, of.reach));
        shown.collect()
    };
    assert_eq!(
        shown(f.uses.reached(None)),
        ["tested_one Unknown", "another_one Unknown", "new_one No"]
    );
    assert_eq!(
        shown(f.uses.reached(Some(&f.codebase))),
        ["tested_one Through", "another_one No", "new_one No"]
    );
}

fn said(silent: &[Silent]) -> Vec<String> {
    let said = silent.iter().map(|of| {
        let Risk {
            what, reach, files, ..
        } = of.risk;
        format!("{} {what:?} {files} {reach:?}", of.id.name)
    });
    said.collect()
}

/// Code that the change leaves alone relies on what it changes inside, the
/// most of it first, and of that first what no test reaches.
#[test]
fn what_changes_silently_is_told_by_what_relies_on_it() {
    let code = |x: &str| {
        let long = format!("{x};\n{}", "    step();\n".repeat(20));
        [
            function("two_files", x),
            function("three_files", x),
            function("tested_one", x),
            function("nobodys", x),
            function("mostly_kept", &long),
            format!("pub fn new_signature(a: u{x}) {{\n    1;\n    2;\n}}\n"),
            format!("/// Says {x}.\npub fn said_anew() {{\n    1;\n    2;\n}}\n"),
            format!("pub fn noted() {{\n    // {x}\n    1;\n    2;\n}}\n"),
            format!("pub const A_LIMIT: u32 = {x};\n"),
            format!("pub const A_TYPE: u{x} = 1;\n"),
        ]
        .concat()
    };
    let mut files = vec![
        ("src/a.rs".to_owned(), code("8")),
        (
            "tests/a.rs".to_owned(),
            "#[test]\nfn t() {\n    tested_one();\n}\n".to_owned(),
        ),
    ];
    for (name, count) in [
        ("two_files()", 2),
        ("three_files()", 3),
        ("tested_one()", 3),
        ("mostly_kept()", 3),
        ("new_signature(1)", 4),
        ("said_anew()", 4),
        ("noted()", 4),
        ("let a = A_LIMIT", 1),
        ("let a = A_TYPE", 4),
    ] {
        for _ in 0..count {
            let i = files.len();
            files.push((
                format!("src/user{i}.rs"),
                function(&format!("user{i}"), name),
            ));
        }
    }
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, text)| (&**path, &**text))
        .collect();
    let f = Fixture::new(&files, &[("src/a.rs", &code("16"))]);
    assert_eq!(
        said(&f.uses.silent(Some(&f.codebase))),
        [
            "three_files Body 3 No",
            "two_files Body 2 No",
            "A_LIMIT Value 1 No",
            "mostly_kept Body 3 No",
            "tested_one Body 3 Directly",
        ]
    );
    assert_eq!(f.uses.silent(None), []);
}

const TEXTS: [&str; 5] = [
    "pub fn one_a() {\n    two_b();\n    1;\n}\n\npub struct Type;\n",
    "pub fn two_b() {\n    three_c();\n    1;\n}\n\npub fn one_a() {}\n",
    "pub fn three_c() {\n    one_a();\n    undefined();\n}\n",
    "#[test]\nfn t() {\n    one_a();\n}\n",
    "impl Type {\n    pub fn two_b() {\n        one_a();\n        1;\n    }\n}\n",
];

const PATHS: [&str; 5] = ["a.rs", "b.rs", "c/a.rs", "c/b.rs", "tests/a.rs"];

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Several threads read the files, which come in any order.
    #[test]
    fn the_order_of_the_files_does_not_tell(
        texts in prop::collection::vec(0..TEXTS.len(), PATHS.len()),
        order in Just((0..PATHS.len()).collect::<Vec<_>>()).prop_shuffle(),
    ) {
        let of = |order: &[usize]| {
            let mut uses = Uses::default();
            for &i in order {
                let diff = diff(PATHS[i], "", TEXTS[texts[i]]);
                let outline = Outline::of(&diff, &GRAMMARS).expect("compiles");
                let mentions = Mentions::of(&diff, &outline, &GRAMMARS);
                uses.put(PATHS[i].into(), &outline, mentions);
            }
            Codebase::of(&uses)
        };
        let (one, another) = (of(&[0, 1, 2, 3, 4]), of(&order));
        prop_assert_eq!(one.files, another.files);
        prop_assert_eq!(one.undefined, another.undefined);
    }
}

/// What's gone may be named still where no build would tell. Not when
/// something else has the name.
#[test]
fn what_is_gone_and_still_named_changed_silently() {
    let code = |gone: &str| format!("{gone}def kept():\n    a()\n    b()\n");
    let gone = "def is_gone():\n    a()\n    b()\n\n\ndef has_another():\n    a()\n    b()\n\n\n";
    let user = "def user():\n    is_gone()\n    has_another()\n";
    let other = "def has_another():\n    c()\n    d()\n";
    let f = Fixture::new(
        &[
            ("a.py", &code(gone)),
            ("user.py", user),
            ("other.py", other),
        ],
        &[("a.py", &code(""))],
    );
    assert_eq!(
        said(&f.uses.silent(Some(&f.codebase))),
        ["is_gone Gone 1 Unknown"]
    );
}

/// A package says whether others use what's public in it. Where nothing
/// does, they're taken not to.
#[test]
fn a_package_is_published_unless_it_says_otherwise() {
    let lib = "pub mod shown;\nmod hidden;\n";
    let f = Fixture::new(
        &[
            (
                "one/Cargo.toml",
                "[package]\nname = \"one\"\npublish = false\n",
            ),
            ("one/src/lib.rs", lib),
            ("two/Cargo.toml", "[package]\nname = \"two\"\n"),
            ("two/src/lib.rs", lib),
            ("three/package.json", "{\n  \"private\": true\n}\n"),
            ("four/package.json", "{}\n"),
        ],
        &[],
    );
    for (path, want) in [
        ("one/src/lib.rs", false),
        ("one/src/shown.rs", false),
        ("two/src/lib.rs", true),
        ("two/src/shown.rs", true),
        ("two/src/shown/deep.rs", true),
        ("two/src/hidden.rs", false),
        ("two/build.rs", false),
        ("three/a.ts", false),
        ("four/a.ts", true),
        ("a.go", false),
    ] {
        assert_eq!(f.codebase.is_published(path.into()), want, "{path}");
    }
}
