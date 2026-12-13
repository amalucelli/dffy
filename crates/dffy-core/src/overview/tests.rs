use proptest::prelude::*;

use super::*;
use crate::outline::Codebase;

mod soup;

/// A file of `path` with `lines` added.
fn file(path: &str, lines: usize) -> File {
    File {
        path: path.into(),
        from: None,
        group: Group::of(path.into(), &Registry::builtin()),
        state: State::Changed,
        added: lines,
        removed: 0,
        generated: false,
        marked: false,
    }
}

fn overview(files: &[(&str, usize)]) -> Overview {
    Overview::new(files.iter().map(|&(p, n)| file(p, n)).collect())
}

/// Each part's name with its files.
fn shown(overview: &Overview) -> Vec<String> {
    (overview.parts().iter())
        .map(|part| {
            let files: Vec<String> = (part.files.iter())
                .map(|&f| overview.files()[f].path.to_string())
                .collect();
            format!(
                "{}: {}",
                part.name.as_deref().unwrap_or("others"),
                files.join(" ")
            )
        })
        .collect()
}

/// What can't be said to have no code: the files in no language dffy knows,
/// by their extensions, those of the most files first. Docs, data and
/// generated files are in one it knows, a binary file changes no line, and
/// one without an extension has none to say.
#[test]
fn files_in_no_known_language_go_by_their_extensions() {
    let mut files: Vec<File> = [
        "src/App.vue",
        "src/Button.svelte",
        "src/Nav.vue",
        "src/pages/index.astro",
        "README.md",
        "guide.rst",
        "data.json",
        "LICENSE",
        ".gitignore",
        "web/vendor.bin",
        "logo.png",
    ]
    .iter()
    .map(|path| file(path, 1))
    .collect();
    files[9].generated = true;
    files[10].added = 0;
    let overview = Overview::new(files);
    assert_eq!(overview.unknown(&Registry::builtin()), [".vue", ".svelte"]);
    let known = Overview::new(vec![file("README.md", 1), file("a.json", 1)]);
    assert_eq!(known.unknown(&Registry::builtin()), [""; 0]);
}

/// An Astro site's change: each component's script is TypeScript, so the
/// components are code, in parts, with an arrow where one imports another.
/// What a script can do is worth a look, as it isn't proven for Astro.
#[test]
fn an_astro_change_is_read_by_its_scripts() {
    let card = "---\ninterface Props {\n  title: string;\n}\nconst { title } = Astro.props;\n---\n<h2>{title}</h2>\n";
    let layout =
        "---\nconst { title } = Astro.props;\n---\n<html><title>{title}</title><slot /></html>\n";
    let page = "---\nimport Layout from \"../layouts/Base.astro\";\nimport Card from \"../components/Card.astro\";\nconst posts = await fetch(\"https://api.acme.io/posts\");\n---\n<Layout title=\"Home\"><Card title=\"a\" /></Layout>\n<p>fetch(\"https://other.acme.io\")</p>\n";
    let post = "---\ntitle: Hello\n---\nimport Card from \"../../components/Card.astro\";\n\n# Hello\n\n<Card title=\"b\" />\n";
    let change = Change::of(
        &[],
        &[
            ("src/components/Card.astro", card),
            ("src/layouts/Base.astro", layout),
            ("src/pages/index.astro", page),
            ("src/content/blog/hello.mdx", post),
        ],
    );
    assert_eq!(
        shown(&change.overview),
        [
            "components/Card: src/components/Card.astro",
            "pages: src/pages/index.astro",
            "layouts/Base: src/layouts/Base.astro",
        ]
    );
    assert_eq!(
        change.arrows(),
        ["pages -> components/Card new", "pages -> layouts/Base new"]
    );
    let sure = change.overview.sure(&change.uses, change.codebase.as_ref());
    let hosts = |facts: &[Fact]| -> Vec<String> {
        let hosts = facts
            .iter()
            .filter(|fact| matches!(fact.kind, Kind::Host | Kind::HostFirst));
        let places = hosts.flat_map(|fact| &fact.places);
        places
            .map(|seen| {
                format!(
                    "{}:{} {}",
                    seen.path,
                    seen.lines.start + 1,
                    seen.about.as_deref().unwrap_or_default()
                )
            })
            .collect()
    };
    assert_eq!(hosts(&sure.facts), [""; 0]);
    assert_eq!(hosts(&sure.look), ["src/pages/index.astro:4 api.acme.io"]);
}

#[test]
fn the_size_tells_code_from_the_rest() {
    let mut files = vec![
        file("src/a.rs", 10),
        file("src/new.rs", 20),
        file("src/tests.rs", 30),
        file("README.md", 4),
        file("Cargo.lock", 5),
    ];
    files[1].state = State::New;
    let overview = Overview::new(files);
    let size = *overview.size();
    let lines = |lines: Lines| (lines.files, lines.added);
    assert_eq!(lines(size.code), (2, 30));
    assert_eq!(lines(size.new), (1, 20));
    assert_eq!(lines(size.tests), (1, 30));
    assert_eq!(lines(size.docs), (1, 4));
    assert_eq!(lines(size.other), (1, 5));
    // Of some of the files.
    let some = overview.size_of(|path| path.starts_with(b"src/"));
    assert_eq!(lines(some.code), (2, 30));
    assert_eq!(lines(some.tests), (1, 30));
    assert_eq!(lines(some.docs), (0, 0));
    assert_eq!(lines(some.other), (0, 0));
}

#[test]
fn a_change_of_one_file_is_one_part() {
    assert_eq!(shown(&overview(&[("src/a.rs", 3)])), ["a: src/a.rs"]);
    assert_eq!(shown(&overview(&[("README.md", 3)])), [""; 0]);
}

/// A module's file and folder are one part, and the part they leave is
/// theirs no more.
#[test]
fn a_module_is_its_file_and_its_folder() {
    let mut files = vec![
        file("crates/x/src/outline.rs", 900),
        file("crates/x/src/outline/uses.rs", 500),
        file("crates/x/src/lib.rs", 300),
        file("crates/x/src/other.rs", 300),
        file("crates/y/src/main.rs", 400),
        file("crates/y/src/outline/a.rs", 1),
    ];
    for file in &mut files[..2] {
        file.state = State::New;
    }
    // Most of the change, so that it splits unless there's more.
    files.push(file("crates/z/src/a.rs", 3000));
    let overview = Overview::new(files);
    let parts = shown(&overview);
    let outline = "x/outline: crates/x/src/outline.rs crates/x/src/outline/uses.rs";
    assert!(parts.contains(&outline.to_owned()), "{parts:#?}");
    assert_eq!(
        overview.part_of("crates/x/src/outline/more/deep.rs".into()),
        overview.part_of("crates/x/src/outline.rs".into())
    );
    assert_eq!(overview.part_of("crates/w/src/a.rs".into()), None);
}

/// The folder that only holds the crates is no part while there's room for
/// the crates themselves.
#[test]
fn where_code_is_kept_is_no_part() {
    let mut files: Vec<(String, usize)> = (0..7)
        .map(|i| (format!("crates/viewer/src/m{i}.rs"), 1000))
        .collect();
    files.push(("crates/core/src/a.rs".to_owned(), 500));
    files.push(("crates/graph/src/a.rs".to_owned(), 500));
    let files = files.iter().map(|(p, n)| file(p, *n)).collect();
    let overview = Overview::new(files);
    let names: Vec<_> = overview.parts().iter().map(|p| p.name.as_deref()).collect();
    assert!(!names.contains(&Some("crates")), "{names:?}");
    let paths: Vec<_> = overview.parts().iter().map(Part::path).collect();
    assert!(paths.contains(&"crates/core/src/a".into()), "{paths:?}");
}

/// A module that's new stays whole, however much of it there is, and its
/// part is told by it.
#[test]
fn a_new_module_is_a_part_of_its_own() {
    let mut files = vec![
        file("src/tui/app.rs", 400),
        file("src/tui/view.rs", 300),
        file("src/review/mod.rs", 10),
        file("src/review/groups.rs", 200),
        file("src/review/groups/answer.rs", 150),
    ];
    for file in &mut files[3..] {
        file.state = State::New;
    }
    let overview = Overview::new(files);
    let groups = overview.part_of("src/review/groups.rs".into());
    let part = &overview.parts()[groups.expect("a part")];
    assert_eq!(part.name.as_deref(), Some("review/groups"));
    assert_eq!((part.state, part.files.len()), (State::New, 2));
    assert_eq!(overview.parts()[0].state, State::Changed);
}

#[test]
fn small_parts_that_share_no_folder_are_one() {
    let files: Vec<(String, usize)> = (0..6)
        .map(|i| (format!("small{i}/a.rs"), 1))
        .chain([("big/a.rs".to_owned(), 1000), ("big/b.rs".to_owned(), 900)])
        .collect();
    let files = files.iter().map(|(p, n)| file(p, *n)).collect();
    let overview = Overview::new(files);
    let names: Vec<_> = overview.parts().iter().map(|p| p.name.as_deref()).collect();
    assert_eq!(
        names,
        [Some("a"), Some("b"), None],
        "{:?}",
        shown(&overview)
    );
    assert_eq!(overview.parts()[2].files.len(), 6);
}

/// A part in another reads as that, so the other says it's the rest; and
/// where all of a language's code is kept says nothing of any part of it.
#[test]
fn a_part_that_holds_another_is_the_rest_of_it() {
    // Folders of three files each, most too small to split.
    let mut files: Vec<File> = [
        ("engine/core/tide/a.go", 600),
        ("engine/core/a.go", 160),
        ("engine/map/a.go", 400),
        ("engine/sail/a.go", 400),
        ("engine/hull/a.go", 400),
        ("engine/rope/a.go", 400),
        ("engine/crew/a.go", 400),
        ("site/src/chart/a.ts", 400),
        ("site/src/harbor/a.ts", 400),
        ("site/src/pages/a.ts", 400),
        ("site/src/forms/a.ts", 400),
    ]
    .iter()
    .flat_map(|(path, lines)| {
        let (folder, name) = path.rsplit_once('/').expect("a folder");
        let more = ["a", "b", "c"].map(|stem| name.replacen('a', stem, 1));
        more.map(|name| file(&format!("{folder}/{name}"), *lines))
    })
    .collect();
    for file in &mut files[..3] {
        file.state = State::New;
    }
    let overview = Overview::new(files);
    let parts = overview.parts();
    let mut rests = Vec::new();
    for part in parts {
        let path = part.path().to_string() + "/";
        let holds = (parts.iter()).any(|other| other.path().to_string().starts_with(&path));
        let name = part.name.as_deref().expect("it's in a folder");
        assert_eq!(name.starts_with("rest of "), holds, "{name}");
        assert!(
            !name.contains("engine/") && !name.contains("site/"),
            "{name}"
        );
        rests.extend(holds.then_some(name));
    }
    // What's left of a folder in another is with what's left of that.
    rests.sort_unstable();
    assert_eq!(rests, ["rest of engine", "rest of site"], "{parts:#?}");
    // A file that's called as its folder is is that.
    let one = shown(&self::overview(&[("a/b/b.go", 3)]));
    assert_eq!(one, ["a/b: a/b/b.go"]);
}

/// The files of a list read again keep what's known of them, under parts
/// that may be others.
#[test]
fn a_list_read_again_keeps_what_was_read() {
    let mut overview = overview(&[("a/a.rs", 10), ("b/b.rs", 9)]);
    let imports = |to: &str| Imports([Box::default(), Box::new([to.into()])]);
    overview.import("a/a.rs".into(), imports("b/b.rs"));
    overview.import("gone.rs".into(), imports("b/b.rs"));
    let mut files = vec![file("a/a.rs", 1), file("b/b.rs", 90), file("c/c.rs", 80)];
    files[1].state = State::New;
    overview.list(files);
    assert_eq!(arrows(&overview), ["a -> b new"]);
}

/// Folder and file names to make paths of, some the same at several depths,
/// as `a/a.rs` is.
fn paths() -> impl Strategy<Value = Vec<(String, usize, State)>> {
    let segment = prop::sample::select(vec!["a", "b", "c", "src", "mod", "tests"]);
    let path = (
        prop::collection::vec(segment, 1..5),
        prop::sample::select(vec!["rs", "c", "md"]),
    );
    let state = prop::sample::select(vec![State::New, State::Changed, State::Removed]);
    let of = (prop_oneof![0..20_usize, 0..4000_usize], state);
    prop::collection::btree_map(
        path.prop_map(|(segments, ext)| format!("{}.{ext}", segments.join("/"))),
        of,
        0..60,
    )
    .prop_map(|files| {
        (files.into_iter())
            .map(|(path, (lines, state))| (path, lines, state))
            .collect()
    })
}

fn files(of: &[(String, usize, State)]) -> Vec<File> {
    (of.iter())
        .map(|(path, lines, state)| File {
            state: *state,
            ..file(path, *lines)
        })
        .collect()
}

proptest! {
    /// Every file of code is in exactly one part, and no other file is.
    #[test]
    fn each_code_file_is_in_one_part(of in paths()) {
        let overview = Overview::new(files(&of));
        prop_assert!(overview.parts().len() <= 10);
        let mut seen: Vec<usize> = overview.parts().iter().flat_map(|p| p.files.clone()).collect();
        seen.sort_unstable();
        let code: Vec<usize> = (0..overview.files().len())
            .filter(|&f| overview.files()[f].group == Group::Code)
            .collect();
        prop_assert_eq!(seen, code);
        for (i, part) in overview.parts().iter().enumerate() {
            prop_assert!(!part.files.is_empty());
            for &f in &part.files {
                prop_assert_eq!(overview.part_of(overview.files()[f].path.as_ref()), Some(i));
            }
        }
        let mut names: Vec<_> = overview.parts().iter().map(|p| &p.name).collect();
        names.sort_unstable();
        names.dedup();
        prop_assert_eq!(names.len(), overview.parts().len(), "{:?}", shown(&overview));
    }

    /// The same files in any order have the same parts, in the same order.
    #[test]
    fn parts_depend_on_the_files_alone((one, order) in paths()
        .prop_flat_map(|of| (Just(of.clone()), Just(of).prop_shuffle())))
    {
        let of = |of: &[(String, usize, State)]| {
            let overview = Overview::new(files(of));
            let parts = overview.parts().iter().map(|part| {
                let paths = part.files.iter().map(|&f| overview.files()[f].path.to_string());
                let mut paths: Vec<String> = paths.collect();
                paths.sort_unstable();
                (part.name.clone(), paths)
            });
            parts.collect::<Vec<_>>()
        };
        prop_assert_eq!(of(&one), of(&order));
    }

    /// Files that import each other in any way have arrows between parts
    /// that have names, the same whatever order they come in, and none that
    /// others lead back along unless it says something.
    #[test]
    fn arrows_depend_on_the_imports_alone((of, imports, order) in paths()
        .prop_flat_map(|of| {
            let n = of.len().max(1);
            let pairs = prop::collection::vec((0..n, 0..n, 0..4_u8), 0..80);
            (Just(of), pairs, any::<u64>())
        }))
    {
        let listed = files(&of);
        let path = |f: usize| listed.get(f).map(|file| file.path.clone());
        let mut by: FxHashMap<usize, [Vec<BString>; 2]> = FxHashMap::default();
        for &(from, to, sides) in &imports {
            for side in 0..2 {
                if sides & (1 << side) != 0 {
                    by.entry(from).or_default()[side].extend(path(to));
                }
            }
        }
        let put = |overview: &mut Overview, from: usize| {
            let sides = by[&from].clone().map(Vec::into_boxed_slice);
            if let Some(path) = path(from) {
                overview.import(path, Imports(sides));
            }
        };
        let mut importers: Vec<usize> = by.keys().copied().collect();
        importers.sort_unstable();
        let mut overview = Overview::new(listed.clone());
        for &from in &importers {
            put(&mut overview, from);
        }
        let mut again = Overview::new(listed.clone());
        importers.sort_by_key(|&from| (from as u64).wrapping_mul(order | 1));
        for &from in importers.iter().chain(&importers) {
            put(&mut again, from);
        }
        prop_assert_eq!(overview.arrows(), again.arrows());
        let parts = overview.parts();
        let found = overview.arrows();
        for (i, arrow) in found.iter().enumerate() {
            prop_assert!(arrow.from != arrow.to);
            prop_assert!(arrow.files > 0);
            for part in [arrow.from, arrow.to] {
                prop_assert!(parts[part].name.is_some());
            }
            let back = found[..i].iter().any(|b| (b.to, b.from) == (arrow.from, arrow.to));
            prop_assert!(!back, "{:?}", found);
        }
    }
}

/// Each arrow as `from -> to link`.
fn arrows(overview: &Overview) -> Vec<String> {
    let name = |part: usize| overview.parts()[part].name.clone().unwrap_or_default();
    let mut out: Vec<String> = (overview.arrows().iter())
        .map(|arrow| {
            let link = match arrow.link {
                Link::New => "new",
                Link::Kept => "kept",
                Link::Removed => "removed",
            };
            format!("{} -> {} {link}", name(arrow.from), name(arrow.to))
        })
        .collect();
    out.sort_unstable();
    out
}

/// The overview of a change from the files `old`, each with its text, to
/// `new`, and what uses what in it.
pub(super) struct Change {
    pub(super) overview: Overview,
    pub(super) uses: Uses,
    pub(super) codebase: Option<Codebase>,
}

impl Change {
    pub(super) fn of(old: &[(&str, &str)], new: &[(&str, &str)]) -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let d = dir.path();
        let git = |args: &[&str]| {
            let out = std::process::Command::new("git")
                .arg("-C")
                .arg(d)
                .args(["-c", "user.name=t", "-c", "user.email=t@t"])
                .args(["-c", "commit.gpgsign=false"])
                .args(args)
                .output()
                .expect("git runs");
            assert!(out.status.success(), "git {args:?}");
        };
        git(&["init", "-q", "-b", "main"]);
        for files in [old, new] {
            for (path, _) in old {
                // The first time there's none.
                drop(std::fs::remove_file(d.join(path)));
            }
            for (path, text) in files {
                let path = d.join(path);
                std::fs::create_dir_all(path.parent().expect("a folder")).expect("mkdir");
                std::fs::write(path, text).expect("write");
            }
            git(&["add", "-A"]);
            git(&["commit", "-q", "--allow-empty", "-m", "files"]);
        }
        let registry = Registry::builtin();
        let repo = Repo::discover(d).expect("repo");
        let spec = (repo.resolve(&["HEAD~", "HEAD"], false, false)).expect("resolves");
        let snapshots = spec.snapshots(false).expect("two trees");
        let changes = crate::navigate::changes_between(&repo, snapshots).expect("lists");
        let changes = repo.detect_renames(changes, None).expect("pairs");
        let diff = crate::navigate::Diff {
            snapshots,
            changes: &changes,
            options: crate::diff::Options::default(),
        };
        let navigators = [crate::view::Side::Old, crate::view::Side::New].map(|side| {
            let shared = crate::navigate::Shared::new();
            Navigator::new(&repo, &registry, &shared, &diff, side).expect("lists")
        });
        let files = changes.iter().map(|change| {
            let stat = repo.stat(change, crate::diff::Whitespace::Exact);
            File::new(change, &stat.expect("counts"), &registry)
        });
        let mut overview = Overview::new(files.collect());
        let mut uses = Uses::default();
        for change in &changes {
            let path = change.path.clone();
            let diff = repo
                .file_diff(change.clone(), &diff.options)
                .expect("diffs");
            let imports = Imports::of(&diff, &repo, navigators.each_ref(), &registry);
            let (outline, reading) = Reading::of(&diff, &registry).expect("compiles");
            let mentions = crate::outline::Mentions::of(&diff, &outline, &registry);
            uses.put(path.clone(), &outline, mentions);
            overview.read(path.clone(), reading);
            overview.witness(path.clone(), Evidence::of(&diff, &registry));
            overview.import(path, imports);
        }
        overview.settle(&repo, &navigators[0], &registry);
        Self {
            overview,
            uses,
            codebase: Codebase::read(&repo, &navigators[1], &registry, || false),
        }
    }

    fn arrows(&self) -> Vec<String> {
        arrows(&self.overview)
    }

    /// Each thing that could break as `why name`.
    fn breaks(&self) -> Vec<String> {
        (self.overview.breaks(&self.uses).list.iter())
            .map(|of| {
                let names: Vec<&str> = of.of.iter().map(|b| &*b.id.name).collect();
                format!("{:?} {}", of.why, names.join(" "))
            })
            .collect()
    }
}

/// What a program writes is nothing to read, however much of it there is:
/// told by its name, or once it's read by what it opens with. A file that
/// says it of others isn't one.
#[test]
fn generated_files_are_kept_apart() {
    let go = |marker: &str, args: &str| {
        format!("{marker}package store\n\nfunc Query({args}) {{\n\trun()\n}}\n")
    };
    let marker = "// Code generated by a tool. DO NOT EDIT.\n\n";
    let star = "/**\n * @generated by a tool\n */\n";
    let says = "// Reads `@generated` files, which say \"DO NOT EDIT\".\n";
    let long = |marker: &str| format!("{marker}{}", "export const a = 1;\n".repeat(400));
    // Named as protoc names what it writes.
    let old = [
        ("store/marked.go", go(marker, "")),
        ("store/named.pb.go", go("", "")),
        ("store/real.go", go("", "")),
        ("go.sum", "a\n".to_owned()),
    ];
    let new = [
        ("store/marked.go", go(marker, "a int")),
        ("store/named.pb.go", go("", "a int")),
        ("store/real.go", go("", "a int")),
        ("go.sum", "b\n".to_owned()),
        ("web/client.min.js", long("")),
        ("web/types.ts", long(star)),
        ("web/real.ts", format!("{says}export const b = 1;\n")),
        ("web/app.ts.snap", long("")),
    ];
    let old: Vec<(&str, &str)> = old.iter().map(|(path, text)| (*path, &**text)).collect();
    let new: Vec<(&str, &str)> = new.iter().map(|(path, text)| (*path, &**text)).collect();
    let change = Change::of(&old, &new);
    let overview = &change.overview;
    let breaks = overview.breaks(&change.uses);
    let paths: Vec<_> = breaks.list.iter().map(|of| of.path.to_string()).collect();
    assert_eq!(paths, ["store/real.go"]);
    assert_eq!(breaks.changes, 2, "that and what's new in a file");
    let parts = shown(overview).join("\n");
    assert!(
        !parts.contains("named") && !parts.contains("client") && !parts.contains("types"),
        "{parts}"
    );
    let [size, generated] = [overview.size().code, overview.generated()];
    assert_eq!((size.files, size.added, size.removed), (2, 3, 1));
    let names: Vec<_> = (overview.files().iter())
        .filter(|file| file.generated)
        .map(|file| file.path.to_string())
        .collect();
    assert_eq!(
        names,
        [
            "go.sum",
            "store/marked.go",
            "store/named.pb.go",
            "web/app.ts.snap",
            "web/client.min.js",
            "web/types.ts"
        ]
    );
    assert_eq!(generated.files, 6);
    assert_eq!(overview.size().other.files, 6, "among the rest");
    let places: Vec<BString> = (overview.places(&change.uses, None).into_iter())
        .map(|spot| match spot.at {
            At::Definition { path, .. } | At::File(path) | At::Part(path) => path,
        })
        .collect();
    // One that only says it itself is to be looked at, and one that says it
    // from this change on isn't one.
    assert_eq!(places, ["web/real", "web/types.ts", "store/real.go"]);
    let marks = |old: &str, new: &str| {
        let change = Change::of(&[("a.go", old)], &[("a.go", new)]);
        (
            change.overview.files()[0].generated,
            change.overview.files()[0].marked,
        )
    };
    let (was, is) = (go("", ""), go(marker, "a int"));
    assert_eq!(marks(&was, &is), (false, false));
    assert_eq!(marks(&go(marker, ""), &is), (true, true));
    assert!(
        (overview.read_first().iter()).all(|first| match first.place {
            Where::File(file) => !overview.files()[file].generated,
            Where::Part(_) => true,
        })
    );
    let mut again = Overview::new(overview.files().to_vec());
    assert_eq!(again.size().code.files, 2, "listed as they are");
    again.read("web/real.ts".into(), Reading::default());
    assert_eq!(again.size().code.files, 2, "one not read says nothing");
}

const CARGO: &str = "[package]\nname = \"viewer\"\n\n[dependencies]\nmodel = \"1\"\n";

/// A `use`, and a path in code. Not a comment's or a test's, nor a name
/// that's a crate's only elsewhere.
#[test]
fn rust_imports_by_use_and_by_path() {
    let lib = "pub mod a;\npub fn f() {}\n";
    let old = [
        ("viewer/Cargo.toml", CARGO),
        ("model/Cargo.toml", "[package]\nname = \"model\"\n"),
        ("other/Cargo.toml", "[package]\nname = \"other\"\n"),
        ("viewer/src/lib.rs", "fn a() {}\n"),
        ("model/src/lib.rs", lib),
        ("model/src/a.rs", "pub fn g() {}\n"),
        ("other/src/lib.rs", lib),
    ];
    let changed = |viewer: &str| {
        let model = format!("{lib}pub fn h() {{}}\n");
        let mut new = old;
        new[3].1 = viewer;
        new[4].1 = &model;
        new[6].1 = &model;
        Change::of(&old, &new).arrows()
    };
    for (viewer, want) in [
        ("use model::f;\nfn a() {}\n", true),
        ("use model::{\n    a::g,\n    f,\n};\nfn a() {}\n", true),
        ("fn a() {\n    model::f();\n}\n", true),
        ("fn a() {\n    x(model::a::g);\n}\n", true),
        ("// use model::f;\nfn a() {}\n", false),
        ("/// [`model::f`]\nfn a() {}\n", false),
        ("fn a() {\n    \"model::f()\";\n}\n", false),
        (
            "fn a() {}\n\n#[cfg(test)]\nmod tests {\n    use model::f;\n}\n",
            false,
        ),
        ("mod tests;\nfn a() {\n    other::f();\n}\n", false),
    ] {
        let want: &[&str] = if want { &["viewer -> model new"] } else { &[] };
        assert_eq!(changed(viewer), want, "{viewer}");
    }
}

/// Where a file starts to import another, as each language says it.
#[test]
fn each_language_has_arrows() {
    let go_mod = ("go.mod", "module x.org/y\n");
    let init = ("store/__init__.py", "\n");
    // The importer before and after, what it imports, and another file.
    for (importer, old, new, (imported, text), other) in [
        (
            "api/a.go",
            "package api\n",
            "package api\n\nimport \"x.org/y/store\"\n",
            ("store/s.go", "package store\n"),
            go_mod,
        ),
        (
            "api/a.ts",
            "let a = 1;\n",
            "import { s } from \"../store/s\";\nlet a = 1;\n",
            ("store/s.ts", "export const s = 1;\n"),
            go_mod,
        ),
        (
            "api/a.py",
            "a = 1\n",
            "from store import s\na = 1\n",
            ("store/s.py", "s = 1\n"),
            init,
        ),
        (
            "api/a.c",
            "int a;\n",
            "#include \"../store/s.h\"\nint a;\n",
            ("store/s.h", "int s;\n"),
            go_mod,
        ),
        (
            "org/api/A.java",
            "package org.api;\n",
            "package org.api;\n\nimport org.store.S;\n",
            ("org/store/S.java", "package org.store;\n"),
            go_mod,
        ),
    ] {
        let changed = format!("{text}\n\n");
        let old = [(importer, old), (imported, text), other];
        let new = [(importer, new), (imported, &*changed), other];
        let change = Change::of(&old, &new);
        let found = change.overview.arrows();
        let [arrow] = found[..] else {
            panic!("{importer}: {:?}", change.arrows());
        };
        let part = |path: &str| change.overview.part_of(path.into());
        assert_eq!(Some(arrow.from), part(importer), "{importer}");
        assert_eq!(Some(arrow.to), part(imported), "{importer}");
        assert_eq!(arrow.link, Link::New, "{importer}");
    }
}

/// An import that's new to its file isn't to the part when another of its
/// files, which the change leaves alone, has had it.
#[test]
fn an_arrow_another_file_has_had_is_kept() {
    let import = "import { s } from \"../store/s\";\n";
    let imports = format!("{import}let a = 1;\n");
    // So that the rest of the change is too little to split.
    let large = ["let x = 1;\n".repeat(30), "let x = 2;\n".repeat(30)];
    let found = |other| {
        let old = [
            ("api/a.ts", "let a = 1;\n"),
            ("api/b.ts", "let b = 1;\n"),
            ("store/s.ts", "export const s = 1;\n"),
            ("store/t.ts", "let t = 1;\n"),
            ("large.ts", &large[0]),
            ("api/other.ts", other),
        ];
        let new = [
            ("api/a.ts", &*imports),
            ("api/b.ts", "let b = 2;\nlet c = 2;\nlet d = 2;\n"),
            ("store/s.ts", "export const s = 2;\n"),
            ("store/t.ts", "let t = 2;\nlet u = 2;\nlet v = 2;\n"),
            ("large.ts", &large[1]),
            ("api/other.ts", other),
        ];
        let change = Change::of(&old, &new);
        let parts = shown(&change.overview);
        assert_eq!(parts.len(), 3, "{parts:?}");
        change.arrows()
    };
    assert_eq!(found("let other = 1;\n"), ["api -> store new"]);
    assert_eq!(found(import), ["api -> store kept"]);
}

/// Nothing imports a little part, nor does it import any: it's with the
/// others, however often the arrows are told anew.
#[test]
fn a_little_part_with_no_arrows_is_with_the_others() {
    let text = |import: &str, lines: usize| format!("{import}{}", "let x = 1;\n".repeat(lines));
    let import = "import { s } from \"../store/s\";\n";
    let old = [("store/s.ts", "export const s = 1;\n")];
    let [api, store, lone, alone] = [text(import, 90), text("", 80), text("", 6), text("", 40)];
    let new = [
        ("api/a.ts", &*api),
        ("store/s.ts", &store),
        ("lone/l.ts", &lone),
        ("alone/a.ts", &alone),
    ];
    let mut change = Change::of(&old, &new);
    let want = [
        "api/a: api/a.ts",
        "store/s: store/s.ts",
        "alone/a: alone/a.ts",
        "others: lone/l.ts",
    ];
    assert_eq!(shown(&change.overview), want);
    let arrows = change.arrows();
    assert_eq!(arrows, ["api/a -> store/s new"]);
    assert_eq!(change.overview.part_of("lone/l.ts".into()), Some(3));
    change.overview.read("lone/l.ts".into(), Reading::default());
    assert_eq!(shown(&change.overview), want);
    // Where no import is known, no part is little for having none.
    let files = [("a/a.ts", 100), ("b/b.ts", 90), ("c/c.ts", 8)];
    assert_eq!(shown(&overview(&files)).len(), 3);
}

/// The last import of a part's is gone.
#[test]
fn an_arrow_goes_with_its_last_import() {
    let import = "import { s } from \"../store/s\";\nexport const a = 1;\n";
    let old = [
        ("api/a.ts", import),
        ("store/s.ts", "export const s = 1;\n"),
    ];
    let new = [
        ("api/a.ts", "export const a = 1;\n"),
        ("store/s.ts", "export const s = 2;\n"),
    ];
    let found = Change::of(&old, &new).arrows();
    assert_eq!(found, ["api/a -> store/s removed"]);
}

/// The old and the new text of a file renamed are its own.
#[test]
fn a_renamed_file_keeps_its_arrow() {
    let api = "import { s } from \"../store/s\";\n\nexport function a() {\n  return s;\n}\n";
    let store = "export const s = 1;\nexport const t = 2;\nexport const u = 3;\n";
    let old = [("api/a.ts", api), ("store/s.ts", store)];
    let moved = api.replace("store/s", "store/z");
    let new = [("api/a.ts", &*moved), ("store/z.ts", store)];
    let found = Change::of(&old, &new).arrows();
    assert_eq!(found, ["api/a -> store/z kept"]);
}

#[test]
fn what_could_break_comes_in_order() {
    let old = [
        (
            "a.py",
            "def gone_for_good():\n    pass\n\n\ndef shared_one(a):\n    pass\n\n\ndef quiet_one(a):\n    pass\n\n\ndef _own_one(a):\n    pass\n\n\n@once\ndef slight_one():\n    pass\n",
        ),
        ("b.py", "\n"),
    ];
    let new = [
        (
            "a.py",
            "def shared_one(a, b):\n    pass\n\n\ndef quiet_one(a, b):\n    pass\n\n\ndef _own_one(a, b):\n    pass\n\n\n@twice\ndef slight_one():\n    pass\n",
        ),
        (
            "b.py",
            "def user():\n    gone_for_good()\n    shared_one(1)\n",
        ),
    ];
    let change = Change::of(&old, &new);
    assert_eq!(
        change.breaks(),
        [
            "StillUsed gone_for_good",
            "UsedIn(Reverse(1)) shared_one",
            "Exposed quiet_one",
            "Unseen _own_one",
            "Slight slight_one",
        ]
    );
    let breaks = change.overview.breaks(&change.uses);
    assert_eq!((breaks.definitions, breaks.changes), (5, 6));
    let declaration = breaks.list[1].of[0].declaration;
    assert_eq!(&*declaration.old, "def shared_one(a)");
    assert_eq!(declaration.new.as_deref(), Some("def shared_one(a, b)"));
}

/// A change of one file from `old` to `new`, what could break by it.
fn broken(path: &str, old: &str, new: &str) -> Vec<String> {
    Change::of(&[(path, old)], &[(path, new)]).breaks()
}

/// Docs say nothing to the code that uses what they're of, wherever the
/// language has them.
#[test]
fn docs_alone_break_nothing() {
    let go = |tag: &str| format!("package a\n\ntype T struct {{\n\tName string {tag}\n}}\n");
    for (path, old, new) in [
        (
            "a.go",
            go("`yaml:\"speed\" doc:\"In knots.\"`"),
            go("`yaml:\"speed\" doc:\"In knots, over the ground.\" example:\"6\"`"),
        ),
        (
            "a.go",
            go("`yaml:\"speed\"` // In knots."),
            go("`yaml:\"speed\"` // Over the ground."),
        ),
        (
            "a.rs",
            "#[doc = \"One.\"]\npub fn f() {}\n".to_owned(),
            "#[doc = \"Two.\"]\npub fn f() {}\n".to_owned(),
        ),
        // What's for a linter, or a flag's help.
        (
            "a.rs",
            "pub fn f() {}\n".to_owned(),
            "#[expect(lint, reason = \"It's long.\")]\npub fn f() {}\n".to_owned(),
        ),
        (
            "a.rs",
            "pub enum A {\n    #[arg(long, help = \"One thing.\")]\n    B(u8),\n}\n".to_owned(),
            "pub enum A {\n    #[arg(long, help = \"Two things.\")]\n    B(u8),\n}\n".to_owned(),
        ),
        (
            "a.rs",
            "pub struct A {\n    /// One.\n    pub b: u8,\n}\n".to_owned(),
            "pub struct A {\n    /// Two.\n    pub b: u8,\n}\n".to_owned(),
        ),
        (
            "A.java",
            "class A {\n    @Schema(description = \"One\")\n    public String b;\n}\n".to_owned(),
            "class A {\n    @Schema(description = \"Two\")\n    public String b;\n}\n".to_owned(),
        ),
        (
            "a.ts",
            "export function f(\n  a: number, // One.\n): void {\n}\n".to_owned(),
            "export function f(\n  a: number, // Two.\n): void {\n}\n".to_owned(),
        ),
    ] {
        assert_eq!(broken(path, &old, &new), [""; 0], "{path}: {new}");
    }
}

/// What's written and read changes without a word from any build.
#[test]
fn a_format_that_changes_comes_first() {
    let go = |tag: &str| format!("package a\n\ntype T struct {{\n\tName string {tag}\n}}\n");
    let rust = |of: &str| format!("pub struct A {{\n    {of}\n    pub b: u8,\n}}\n");
    let java =
        |of: &str| format!("class A {{\n    @JsonProperty(\"{of}\")\n    public int b;\n}}\n");
    for (path, old, new, name) in [
        (
            "a.go",
            go("`yaml:\"speed\" check:\"positive\"`"),
            go("`yaml:\"speed,flow\"`"),
            "Name",
        ),
        (
            "a.go",
            go("`xml:\"speed\" doc:\"In knots.\"`"),
            go("`xml:\"pace\" doc:\"In meters.\"`"),
            "Name",
        ),
        // A form's decoder reads this one.
        (
            "a.go",
            go("`schema:\"speed\"`"),
            go("`schema:\"pace\"`"),
            "Name",
        ),
        (
            "a.go",
            go("`yaml:\"speed\"`\n\tSize int"),
            "package a\n\ntype T struct {\n\tSize int\n}\n".to_owned(),
            "Name",
        ),
        (
            "a.rs",
            rust("#[serde(default)]"),
            rust("#[serde(rename = \"c\")]"),
            "b",
        ),
        ("A.java", java("b"), java("c"), "b"),
    ] {
        assert_eq!(
            broken(path, &old, &new),
            [format!("Format {name}")],
            "{path}: {new}"
        );
    }
    let fields = |tag: &str| {
        format!(
            "package a\n\ntype T struct {{\n\tName string {tag}\n}}\n\nfunc SharedOne({}) {{\n}}\n",
            if tag.is_empty() { "a int" } else { "a string" }
        )
    };
    let user = "package b\n\nfunc user() {\n\ta.SharedOne(1)\n}\n";
    let change = Change::of(
        &[("a/a.go", &fields("")), ("b/b.go", "package b\n")],
        &[("a/a.go", &fields("`yaml:\"n\"`")), ("b/b.go", user)],
    );
    assert_eq!(
        change.breaks(),
        ["Format Name", "UsedIn(Reverse(1)) SharedOne"]
    );
    let breaks = change.overview.breaks(&change.uses);
    assert_eq!(breaks.list[0].caught, Caught::Never);
}

/// What was used as it is now still may be.
#[test]
fn what_only_adds_breaks_nothing() {
    for (path, old, new, want) in [
        (
            "a.ts",
            "export function f(a: number): void {}",
            "export function f(a: number, b?: string, c = 1): void {}",
            "",
        ),
        (
            "a.ts",
            "export function f(a: string): void {}",
            "export function f(a: string | number): void {}",
            "",
        ),
        (
            "a.py",
            "def f(a):\n    pass",
            "def f(a, *, b=1, **c):\n    pass",
            "",
        ),
        (
            "a.go",
            "package a\n\nfunc F(a int) {}",
            "package a\n\nfunc F(a int, b ...Option) {}",
            "",
        ),
        ("a.rs", "pub(crate) fn f() {}", "pub fn f() {}", ""),
        ("a.rs", "pub fn f(a: u8) {}", "pub fn f(mut b: u8) {}", ""),
        (
            "a.c",
            "int f(struct a *a)\n{\n}",
            "int f(const struct a *a)\n{\n}",
            "",
        ),
        // A switch may have to have every one of them.
        (
            "a.ts",
            "export type A = \"b\" | \"c\";",
            "export type A = \"b\" | \"c\" | \"d\";",
            "Slight A",
        ),
        // The same type by another path.
        (
            "a.go",
            "package a\n\nfunc F(a Anchor) error {}",
            "package a\n\nfunc F(a ship.Anchor) error {}",
            "Slight F",
        ),
        (
            "a.rs",
            "pub fn f(a: &std::path::Path) {}",
            "pub fn f(a: &Path) {}",
            "Slight f",
        ),
    ] {
        let want: Vec<&str> = [want].into_iter().filter(|w| !w.is_empty()).collect();
        assert_eq!(
            broken(path, &format!("{old}\n"), &format!("{new}\n")),
            want,
            "{path}: {new}"
        );
    }
}

/// What looks like it only adds, or like the same, and isn't.
#[test]
fn what_does_more_than_add_could_break() {
    for (path, old, new, want) in [
        (
            "a.ts",
            "export type A = \"b\" | \"c\";",
            "export type A = \"b\" | \"d\";",
            "Exposed A",
        ),
        (
            "a.py",
            "def f(a, b=1):\n    pass",
            "def f(a, b=2):\n    pass",
            "Exposed f",
        ),
        (
            "a.py",
            "def f(a):\n    pass",
            "def f(b):\n    pass",
            "Exposed f",
        ),
        (
            "a.ts",
            "export function f(a: number): string {}",
            "export function f(a: number): string | null {}",
            "Exposed f",
        ),
        (
            "a.ts",
            "export function f(a: number): void {}",
            "export function f(b: string, a: number): void {}",
            "Exposed f",
        ),
        (
            "a.go",
            "package a\n\nfunc F(a ship.Anchor) {}",
            "package a\n\nfunc F(a page.Anchor) {}",
            "Exposed F",
        ),
        (
            "a.rs",
            "impl A {\n    pub fn f(&self) {}\n}",
            "impl A {\n    pub fn f(&mut self) {}\n}",
            "Exposed f",
        ),
    ] {
        let want: Vec<&str> = [want].into_iter().filter(|w| !w.is_empty()).collect();
        assert_eq!(
            broken(path, &format!("{old}\n"), &format!("{new}\n")),
            want,
            "{path}: {new}"
        );
    }
}

/// What a compiler no longer checks is worth more than what it does.
#[test]
fn a_type_that_got_looser_comes_before_what_a_build_finds() {
    for (path, old, new) in [
        (
            "a.go",
            "package a\n\nfunc F(a []Item) {}",
            "package a\n\nfunc F(a []any) {}",
        ),
        (
            "a.go",
            "package a\n\ntype I interface {\n\tF(Item) error\n}",
            "package a\n\ntype I interface {\n\tF(interface{}) error\n}",
        ),
        (
            "a.go",
            "package a\n\ntype T struct {\n\tF Item\n}",
            "package a\n\ntype T struct {\n\tF any\n}",
        ),
        (
            "a.ts",
            "function f(a: Item): Item {}",
            "function f(a: Item): unknown {}",
        ),
        (
            "a.ts",
            "export function f(a: Item): void {}",
            "export function f(a: object): void {}",
        ),
        ("a.py", "def _f(a: Item):\n    pass", "def _f(a):\n    pass"),
    ] {
        let found = broken(path, &format!("{old}\n"), &format!("{new}\n"));
        let one = found.len() == 1 && found[0].starts_with("Looser ");
        assert!(one, "{path}: {new}: {found:?}");
    }
    for (path, old, new) in [
        (
            "a.ts",
            "export function f(a: any) {}",
            "export function f(a: Item) {}",
        ),
        (
            "a.go",
            "package a\n\nfunc F[T any](a T) {}",
            "package a\n\nfunc F[T any](a T, b Item) {}",
        ),
    ] {
        let found = broken(path, &format!("{old}\n"), &format!("{new}\n"));
        assert!(found[0].starts_with("Exposed "), "{path}: {found:?}");
    }
}

/// An interface's method and those that implement it, and a type that's
/// gone with its methods and the fields that held it, are one change.
#[test]
fn one_change_is_one_entry() {
    let go = |args: &str| {
        (
            format!("package a\n\ntype Store interface {{\n\tPut({args}) error\n}}\n"),
            format!("package a\n\nfunc (m *memory) Put({args}) error {{\n\treturn nil\n}}\n"),
            format!("package b\n\nfunc (d *Disk) Put({args}) error {{\n\treturn nil\n}}\n"),
        )
    };
    let (old, new) = (go("key string"), go("key string, value int"));
    let change = Change::of(
        &[("a/z.go", &old.0), ("a/b.go", &old.1), ("b/d.go", &old.2)],
        &[("a/z.go", &new.0), ("a/b.go", &new.1), ("b/d.go", &new.2)],
    );
    let breaks = change.overview.breaks(&change.uses);
    let [one] = &breaks.list[..] else {
        panic!("{:?}", change.breaks());
    };
    assert_eq!(one.path, "a/z.go", "the interface's");
    let also: Vec<String> = (one.also.iter())
        .map(|of| format!("{} {:?}", of.path, of.broken.id.container))
        .collect();
    assert_eq!(also, ["a/b.go Some(\"memory\")", "b/d.go Some(\"Disk\")"]);
    assert_eq!(breaks.definitions, 3);

    let old = [
        (
            "a/job.go",
            "package a\n\ntype Runner struct {\n\tN int\n}\n\nfunc (r *Runner) Start() {\n}\n\nfunc NewRunner() *Runner {\n\treturn nil\n}\n",
        ),
        (
            "b/app.go",
            "package b\n\ntype App struct {\n\tRunner *a.Runner\n\tName string\n}\n\nfunc Other() {\n}\n",
        ),
    ];
    let new = [
        ("a/job.go", "package a\n"),
        (
            "b/app.go",
            "package b\n\ntype App struct {\n\tName string\n}\n",
        ),
    ];
    let change = Change::of(&old, &new);
    let mut found = change.breaks();
    found.sort_unstable();
    assert_eq!(found, ["Exposed Other", "Exposed Runner"]);
    let breaks = change.overview.breaks(&change.uses);
    let runner = breaks.list.iter().find(|of| &*of.of[0].id.name == "Runner");
    let runner = runner.expect("the type");
    assert_eq!(runner.path, "a/job.go");
    let names: Vec<&str> = runner.also.iter().map(|of| &*of.broken.id.name).collect();
    assert_eq!(names, ["Start", "NewRunner", "Runner"]);
}

/// What only its own file uses breaks nothing that a build doesn't find
/// there: it's counted and not listed.
#[test]
fn what_only_its_own_file_uses_is_counted() {
    let found = Change::of(
        &[(
            "a.rs",
            "fn own() {}\n\npub(crate) fn near() {}\n\npub fn far() {}\n",
        )],
        &[(
            "a.rs",
            "fn own(a: u8) {}\n\npub(crate) fn near(a: u8) {}\n\npub fn far(a: u8) {}\n",
        )],
    );
    assert_eq!(found.breaks(), ["Exposed far"]);
    let breaks = found.overview.breaks(&found.uses);
    assert_eq!((breaks.definitions, breaks.own), (1, 2));
    assert_eq!(
        broken(
            "a.py",
            "def _own():\n    pass\n",
            "def _own(a):\n    pass\n"
        ),
        ["Unseen _own"]
    );
}

/// Of what's used, but not before that comes what isn't seen to be.
#[test]
fn what_a_build_finds_breaks_less() {
    let rust = |of: &str| format!("pub fn shared_one(a: {of}) {{}}\n");
    let user = "fn user() {\n    shared_one(1);\n}\n";
    let script = |args: &str| {
        format!("def scripted_one({args}):\n    pass\n\n\ndef quiet_one({args}):\n    pass\n")
    };
    let old = [
        ("a.rs", &*rust("u8")),
        ("b.rs", "\n"),
        ("c.rs", "\n"),
        ("a.py", &script("a")),
        ("b.py", "\n"),
    ];
    let new = [
        ("a.rs", &*rust("u16")),
        ("b.rs", user),
        ("c.rs", user),
        ("a.py", &script("a, b")),
        ("b.py", "scripted_one(1)\n"),
    ];
    let change = Change::of(&old, &new);
    assert_eq!(
        change.breaks(),
        [
            "UsedIn(Reverse(1)) scripted_one",
            "UsedIn(Reverse(2)) shared_one",
            "Exposed quiet_one",
        ]
    );
    let breaks = change.overview.breaks(&change.uses);
    let caught: Vec<Caught> = breaks.list.iter().map(|of| of.caught).collect();
    assert_eq!(caught, [Caught::Never, Caught::Inside, Caught::Never]);
}

/// What's gone and has its name used is another, in code that compiles.
/// What moved is where it was.
#[test]
fn what_is_gone_breaks_nothing_that_compiles() {
    let long = "pub fn moved_one() {\n    one();\n    two();\n    three();\n}\n";
    let old = format!("pub fn gone_for_good() {{}}\n\n{long}");
    let new = format!("fn user() {{\n    gone_for_good();\n}}\n\n{long}");
    let found = Change::of(
        &[("a.rs", &old), ("b.rs", "fn x() {}\n")],
        &[("a.rs", "\n"), ("b.rs", &new)],
    );
    assert_eq!(found.breaks(), ["Exposed gone_for_good"]);
    let found = Change::of(
        &[(
            "a.rs",
            "pub enum Side {\n    Old,\n}\n\npub(crate) fn gone() {}\n",
        )],
        &[("a.rs", "pub use view::Side;\n")],
    );
    assert_eq!(found.breaks(), [""; 0]);
}

/// Their type's, they're one thing to look at.
#[test]
fn the_fields_of_a_type_are_one() {
    let old = "pub struct S {\n    pub a_field: u8,\n    pub b_field: u8,\n}\n";
    let new = "pub struct S {\n    pub a_field: u16,\n    pub b_field: u16,\n}\n";
    let change = Change::of(&[("a.rs", old)], &[("a.rs", new)]);
    assert_eq!(change.breaks(), ["Exposed a_field b_field"]);
    assert_eq!(change.overview.breaks(&change.uses).definitions, 2);
}

#[test]
fn reading_starts_at_the_new_part_others_import() {
    let mut files = vec![
        file("new/a.rs", 900),
        file("one/a.rs", 500),
        file("two/a.rs", 400),
        file("three/a.rs", 300),
        file("four/a.rs", 20),
    ];
    files[0].state = State::New;
    let mut overview = Overview::new(files);
    for path in ["one/a.rs", "two/a.rs"] {
        let imports = Imports([Box::default(), Box::new(["new/a.rs".into()])]);
        overview.import(path.into(), imports);
    }
    let found: Vec<(String, Reason)> = (overview.read_first().into_iter())
        .map(|first| {
            let place = match first.place {
                Where::Part(part) => overview.parts()[part].name.clone().unwrap_or_default(),
                Where::File(file) => overview.files()[file].path.to_string(),
            };
            (place, first.reason)
        })
        .collect();
    assert_eq!(
        found,
        [
            ("new/a".to_owned(), Reason::ImportedBy(2)),
            ("one/a.rs".to_owned(), Reason::Edited),
            ("two/a.rs".to_owned(), Reason::Edited),
            ("three/a.rs".to_owned(), Reason::Edited),
        ]
    );
}
