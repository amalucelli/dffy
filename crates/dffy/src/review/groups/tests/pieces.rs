use std::collections::HashSet;

use dffy_core::git::Stat;
use dffy_core::outline::Uses;
use dffy_core::overview::{self, Arrow, Link, Overview};

use super::super::decisions::Reads;
use super::super::pieces::{Earlier, Piece, is_still_of, pieces};
use super::super::summary::split::{self, MOST_LINES};
use super::*;

/// A change that adds files with these paths, each of so many lines.
fn overview(files: &[(&str, usize)]) -> Overview {
    let files: Vec<(&str, usize, bool)> = files.iter().map(|&(path, n)| (path, n, true)).collect();
    changed(&files)
}

/// A change to files with these paths, each of so many lines, and new or
/// there before.
fn changed(files: &[(&str, usize, bool)]) -> Overview {
    let files = files.iter().map(|&(path, added, new)| {
        let stat = Stat {
            added,
            ..Stat::default()
        };
        let old = if new { "" } else { "old\n" };
        overview::File::new(&diff(path, old, "new\n").change, &stat, crate::grammars())
    });
    Overview::new(files.collect())
}

/// The part named `name`.
fn part(overview: &Overview, name: &str) -> usize {
    let mut parts = overview.parts().iter();
    let at = parts.position(|part| part.name.as_deref() == Some(name));
    at.unwrap_or_else(|| panic!("no part {name}: {:?}", overview.parts()))
}

/// `from` imports `to`.
fn imports(overview: &Overview, from: &str, to: &str) -> Arrow {
    Arrow {
        from: part(overview, from),
        to: part(overview, to),
        link: Link::Kept,
        files: 1,
    }
}

/// Every file is in one piece, and the lines to read in each are no more
/// than one run reads, but for a file that's more by itself.
fn whole(overview: &Overview, pieces: &[Piece]) {
    let mut all: Vec<&BString> = pieces.iter().flat_map(|piece| &piece.files).collect();
    all.sort();
    let mut listed: Vec<&BString> = overview.files().iter().map(|file| &file.path).collect();
    listed.sort();
    assert_eq!(all, listed, "each once");
    for piece in pieces {
        assert!(
            piece.reads.lines <= MOST_LINES || piece.files.len() == 1,
            "{piece:?}"
        );
    }
}

/// What one run reads has no pieces, whatever its docs.
#[test]
fn a_change_one_run_reads_has_no_pieces() {
    let files = [
        ("core/a.rs", 20_000),
        ("web/b.rs", 10_000),
        ("web/tests/b_test.rs", 1_000),
        ("docs/guide.md", 50_000),
    ];
    assert_eq!(pieces(&overview(&files), &[], None, &[]), []);
}

/// Past that, each piece is parts of the map, each after the parts it
/// imports, parts next to each other in that order joining while they fit.
/// Tests go with the code they test, and docs with code near them.
#[test]
fn a_larger_change_is_read_in_pieces_in_the_order_of_its_imports() {
    let files = [
        ("api/d.rs", 9_000),
        ("core/a.rs", 14_000),
        ("core/b.rs", 6_000),
        ("web/c.rs", 12_000),
        ("web/tests/c_test.rs", 3_000),
        ("core/README.md", 500),
    ];
    let overview = overview(&files);
    let arrows = [
        imports(&overview, "web/c", "core/a"),
        imports(&overview, "api/d", "web/c"),
    ];
    let pieces = pieces(&overview, &arrows, None, &[]);
    whole(&overview, &pieces);
    let names: Vec<&str> = pieces.iter().map(|piece| piece.name.as_str()).collect();
    assert_eq!(names, ["core/a, web/c", "api/d, core/b"], "{pieces:?}");
    let has = |piece: &Piece, path: &str| piece.files.iter().any(|of| of == path);
    assert!(has(&pieces[0], "web/tests/c_test.rs"), "{pieces:?}");
    assert!(has(&pieces[0], "core/README.md"), "{pieces:?}");
    assert_eq!((pieces[0].code, pieces[1].code), (26_000, 15_000));
    assert_eq!(pieces[0].reads.lines, 29_000, "its test too");

    // The other way round, the other order.
    let arrows = [
        imports(&overview, "core/a", "web/c"),
        imports(&overview, "web/c", "api/d"),
    ];
    let names: Vec<String> = (super::super::pieces::pieces(&overview, &arrows, None, &[])
        .into_iter())
    .map(|piece| piece.name)
    .collect();
    assert_eq!(names, ["api/d, web/c", "core/a, core/b"]);

    // Parts that import each other still each have a place.
    let arrows = [
        imports(&overview, "core/a", "web/c"),
        imports(&overview, "web/c", "core/a"),
    ];
    whole(
        &overview,
        &super::super::pieces::pieces(&overview, &arrows, None, &[]),
    );
}

/// A test goes with the code whose definitions it uses, wherever it is,
/// and only else with the code in the folders nearest it.
#[test]
fn a_test_goes_with_the_code_it_uses() {
    let diffs = [
        diff("a/lib.rs", "", "pub fn alpha() {}\n"),
        diff("b/lib.rs", "", "pub fn beta() {}\n"),
        diff(
            "b/tests/t.rs",
            "",
            "use a::alpha;\n\nfn t() {\n    alpha();\n}\n",
        ),
    ];
    let mut uses = Uses::default();
    let stat = Stat {
        added: 1,
        ..Stat::default()
    };
    let files: Vec<overview::File> = (diffs.iter())
        .map(|diff| {
            super::super::summary::request::Read::new(diff.clone()).put(&mut uses);
            overview::File::new(&diff.change, &stat, crate::grammars())
        })
        .collect();
    for (uses, reader) in [(None, 1), (Some(&uses), 0)] {
        let mut readers = vec![vec![0], vec![1]];
        split::put(&mut readers, &[2], &files, uses);
        assert!(readers[reader].contains(&2), "{readers:?}");
    }
}

/// A part that's more than a piece holds is cut along its folders, each
/// piece named by those it has.
#[test]
fn a_part_too_large_for_a_piece_is_cut() {
    // A module the change adds whole is one part, among edits of more.
    let paths: Vec<String> = (0..20)
        .map(|i| format!("big/m{}/f{i:02}.rs", i / 5))
        .collect();
    let files: Vec<(&str, usize, bool)> = (paths.iter().map(|path| (path.as_str(), 2_000, true)))
        .chain([
            ("p1/a.rs", 25_000, false),
            ("p2/a.rs", 25_000, false),
            ("p3/a.rs", 25_000, false),
            ("p4/a.rs", 25_000, false),
        ])
        .collect();
    let overview = changed(&files);
    let pieces = pieces(&overview, &[], None, &[]);
    whole(&overview, &pieces);
    let cut: Vec<&Piece> = (pieces.iter())
        .filter(|piece| piece.name.starts_with("big · "))
        .collect();
    assert_eq!(cut.len(), 2, "{pieces:?}");
    assert_eq!(cut[0].name, "big · m0, m1", "{pieces:?}");

    // The file beside the folder is named too.
    let files: Vec<(&str, usize, bool)> = (files.into_iter())
        .chain([("big.rs", 2_000, true)])
        .collect();
    let overview = changed(&files);
    let pieces = crate::review::groups::pieces::pieces(&overview, &[], None, &[]);
    let names: Vec<&str> = pieces.iter().map(|piece| &*piece.name).collect();
    assert!(names.contains(&"big · m0, m1, big"), "{names:?}");
}

/// The pieces of this repository's change between `DFFY_SPLIT_REVS`, or
/// else of what's uncommitted: each with its lines of code, its files and
/// the lines a run of it reads. It asks nobody.
#[test]
#[ignore = "a measure, of this repository"]
fn how_a_change_is_pieced() {
    let repo = Repo::discover(Path::new(env!("CARGO_MANIFEST_DIR"))).expect("a repository");
    let revs = std::env::var("DFFY_SPLIT_REVS").unwrap_or_default();
    let revisions = revisions(&revs.split_whitespace().collect::<Vec<_>>());
    let spec = repo.resolve_revisions(&revisions).expect("resolves");
    let mut changes = Vec::new();
    dffy_core::git::ChangeSet::new(repo.clone(), spec, revisions.clone(), &[], false)
        .enumerate(|change| {
            changes.push(change);
            std::ops::ControlFlow::Continue(())
        })
        .expect("lists");
    let mut diff = Diff {
        changes,
        options: Options::default(),
        revisions,
        reverse: false,
    };
    let stop = AtomicBool::new(false);
    let snapshots = spec.snapshots(false);
    let read = super::super::summary::request::Change::read(&repo, &mut diff, snapshots, &stop);
    let (change, _) = read.unwrap_or_else(|why| panic!("{why}"));
    let overview = &change.overview;
    let size = overview.size();
    let lines = |of: overview::Lines| of.added + of.removed;
    println!(
        "{} files: code {}, tests {}, docs {}, other {}",
        overview.files().len(),
        lines(size.code),
        lines(size.tests),
        lines(size.docs),
        lines(size.other)
    );
    for part in overview.parts() {
        println!("part {:?}: {} lines", part.name, part.added + part.removed);
    }
    for arrow in overview.arrows() {
        println!("arrow {} -> {} {:?}", arrow.from, arrow.to, arrow.link);
    }
    // With the uses that the viewer has, which put a test with its code.
    let pieced = pieces(overview, &overview.arrows(), Some(&change.uses), &[]);
    for (i, piece) in pieced.iter().enumerate() {
        // Its run, which says whether its readers have room for all of it.
        let files: HashSet<&BString> = piece.files.iter().collect();
        let changes = diff
            .changes
            .iter()
            .filter(|change| files.contains(&change.path));
        let of = Diff {
            changes: changes.cloned().collect(),
            options: Options::default(),
            revisions: diff.revisions.clone(),
            reverse: false,
        };
        let reading = Reading::new(Arc::new(AtomicBool::new(false)), None, None);
        let prepared = reading
            .prepare(&repo, of)
            .unwrap_or_else(|why| panic!("{why}"));
        println!(
            "{}  {}  {} lines of code, {} files, {} lines to read, {} readers, {} files no reader has room for",
            i + 1,
            piece.name,
            piece.code,
            piece.files.len(),
            piece.reads.lines,
            prepared.prompts.len(),
            prepared.described.left,
        );
    }
}

/// A piece read before keeps its files while they still fit, though a part
/// read before it grows enough to move the parts after it on a first read.
#[test]
fn a_piece_read_before_keeps_its_files() {
    let sized = |first: usize| {
        let files = [
            ("p1/a.rs", first),
            ("p2/a.rs", 12_000),
            ("p3/a.rs", 15_000),
            ("p4/a.rs", 10_000),
        ];
        let overview = overview(&files);
        let arrows: Vec<Arrow> = (1..4)
            .map(|at| imports(&overview, &format!("p{}/a", at + 1), &format!("p{at}/a")))
            .collect();
        (overview, arrows)
    };
    let names = |pieces: &[Piece]| -> Vec<String> {
        pieces.iter().map(|piece| piece.name.clone()).collect()
    };
    let (before, arrows) = sized(14_000);
    let read = pieces(&before, &arrows, None, &[]);
    assert_eq!(names(&read), ["p1/a, p2/a", "p3/a, p4/a"]);
    let earlier: Vec<Earlier> = (read.iter())
        .map(|piece| Earlier {
            key: piece.name.clone(),
            files: piece.files.clone(),
            whole: true,
        })
        .collect();
    let (after, arrows) = sized(20_000);
    let first = pieces(&after, &arrows, None, &[]);
    assert_eq!(
        names(&first),
        ["p1/a", "p2/a, p3/a", "p4/a"],
        "on a first read"
    );
    let kept = pieces(&after, &arrows, None, &earlier);
    whole(&after, &kept);
    assert_eq!(names(&kept), ["p1/a", "p2/a", "p3/a, p4/a"]);
    assert_eq!(kept[2].files, read[1].files);
}

/// Of a change whose piece in the middle was read first, what's around it
/// is read in pieces of its own, each still after what it imports.
#[test]
fn what_a_piece_read_first_leaves_keeps_its_order() {
    let sizes = [5_000, 5_000, 15_000, 10_000, 5_000];
    let paths: Vec<String> = (1..=5).map(|at| format!("p{at}/a.rs")).collect();
    let files: Vec<(&str, usize)> = paths.iter().map(String::as_str).zip(sizes).collect();
    let overview = overview(&files);
    let arrows: Vec<Arrow> = (1..5)
        .map(|at| imports(&overview, &format!("p{}/a", at + 1), &format!("p{at}/a")))
        .collect();
    let earlier = [Earlier {
        key: "p3".to_owned(),
        files: vec!["p3/a.rs".into(), "p4/a.rs".into()],
        whole: true,
    }];
    let pieced = pieces(&overview, &arrows, None, &earlier);
    whole(&overview, &pieced);
    let names: Vec<&str> = pieced.iter().map(|piece| piece.name.as_str()).collect();
    assert_eq!(names, ["p1/a, p2/a", "p3/a, p4/a", "p5/a"]);

    // One of its files no longer changed, it keeps the others.
    let earlier = [Earlier {
        files: vec!["p3/a.rs".into(), "p4/a.rs".into(), "p9/gone.rs".into()],
        ..earlier[0].clone()
    }];
    assert_eq!(pieces(&overview, &arrows, None, &earlier), pieced);
}

/// What was read of a piece is still of one that has three quarters of its
/// files, which hold three quarters of the lines to read, and of no other.
#[test]
fn a_reading_is_of_the_piece_that_still_has_most_of_it() {
    let piece = |files: &[(&str, usize)]| Piece {
        name: String::new(),
        files: files.iter().map(|&(path, _)| path.into()).collect(),
        lines: files.iter().map(|&(_, lines)| lines).collect(),
        code: 0,
        reads: Reads::of(&[]),
    };
    let read: Vec<BString> = ["a.rs", "b.rs", "c.rs", "d.rs"].map(BString::from).to_vec();
    let still = |files: &[(&str, usize)]| is_still_of(&read, &piece(files));
    assert!(still(&[
        ("a.rs", 9),
        ("b.rs", 9),
        ("c.rs", 9),
        ("d.rs", 9),
        ("e.rs", 1)
    ]));
    assert!(
        still(&[("a.rs", 9), ("b.rs", 9), ("c.rs", 9), ("e.rs", 1)]),
        "one gone"
    );
    assert!(
        !still(&[("a.rs", 9), ("b.rs", 9), ("e.rs", 1)]),
        "half gone"
    );
    assert!(
        !still(&[("a.rs", 1), ("b.rs", 1), ("c.rs", 1), ("e.rs", 9)]),
        "most lines new"
    );
}

/// A piece is a diff of its own, kept by its files.
#[test]
fn a_piece_is_kept_by_its_files() {
    let f = Fixture::new();
    let subject = f.subject();
    let files: [BString; 2] = ["a.rs".into(), "b.rs".into()];
    let piece = subject.piece(&files);
    assert_ne!(piece, subject);
    assert_eq!(piece, f.subject().piece(&files));
    assert_ne!(piece, subject.piece(&files[..1]));
}

/// A piece read before is known as it was only when what's kept of it
/// lists all its files: what's kept lists those it read changes of, which
/// an image's piece has more of, and of one that took another's reading,
/// the piece's own.
#[test]
fn a_piece_read_before_is_known_by_its_files() {
    let f = Fixture::new();
    let subject = f.subject();
    let files: [BString; 2] = ["a.rs".into(), "logo.png".into()];
    let [short, whole] = [subject.piece(&files), subject.piece(&files[..1])];
    let result = |piece: &Subject, of: &str| {
        let change = piece.change.as_deref().expect("a change");
        format!(
            r#"{{"key":"{}","change":"{change}","files":[{{"path":"a.rs","hash":"00"}}]{of}}}"#,
            piece.key
        )
    };
    let taken = r#","piece":["a.rs","logo.png"]"#;
    let text = format!(
        r#"{{"version":{},"results":[{},{},{}]}}"#,
        crate::listed::VERSION,
        result(&short, ""),
        result(&whole, ""),
        result(&short, taken).replace(&short.key, &format!("{}x", short.key)),
    );
    let dir = f.0.path().join(".git/dffy");
    fs::create_dir_all(&dir).expect("mkdir");
    fs::write(dir.join("summaries.json"), &text).expect("write");
    let earlier = subject.earlier();
    let known: Vec<bool> = earlier.iter().map(|of| of.whole).collect();
    assert_eq!(known, [false, true, false], "of another piece's key");
    let text = text.replace(&format!("{}x", short.key), &short.key);
    let text = text.replacen(&format!(r#""key":"{}""#, short.key), r#""key":"gone""#, 1);
    fs::write(dir.join("summaries.json"), text).expect("write");
    let earlier = subject.earlier();
    let known: Vec<bool> = earlier.iter().map(|of| of.whole).collect();
    assert_eq!(known, [false, true, true]);
    assert_eq!(earlier[2].files, files);
}

/// What a read of a piece would take is told by the runs kept here that say
/// what they read and that read to the end: in time by the lines each
/// reader had, and in cost by all the lines, of runs on an API key alone.
#[test]
fn what_a_read_takes_is_told_by_the_runs_kept() {
    let f = Fixture::new();
    let subject = f.subject();
    assert_eq!(subject.pace(), None, "no runs kept");
    let run = |key: &str, read: &str, partial: bool| {
        format!(
            r#"{{"key":"{key}","partial":{partial},"took":{{"ms":60000,"agents":9,"cost":2000000,"whole_cost":true,"api_key":true{read}}}}}"#
        )
    };
    let text = format!(
        r#"{{"version":{},"results":[{},{},{}]}}"#,
        crate::listed::VERSION,
        run("one", r#","lines":10000,"readers":4"#, false),
        run("before lines were kept", "", false),
        run("stopped", r#","lines":10,"readers":1"#, true),
    );
    let dir = f.0.path().join(".git/dffy");
    fs::create_dir_all(&dir).expect("mkdir");
    fs::write(dir.join("summaries.json"), text).expect("write");
    let pace = subject.pace().expect("one run says");
    assert_eq!(pace.runs, 1);
    let takes = pace.of((17_000, 1));
    assert_eq!(takes.time.as_secs(), 408);
    assert_eq!(takes.cost.map(|cost| cost.millionths), Some(3_400_000));
    let like = |lines| pace.like((lines, 1)).map(|time| time.as_secs());
    assert_eq!(like(5_000), Some(120));
    assert_eq!([like(700), like(8_000)], [None, None], "far from as much");
}

/// A range's pieces are kept by the revisions as given: the same after new
/// commits move it, and others of another range over the same files.
#[test]
fn a_ranges_pieces_are_kept_by_its_revisions() {
    let f = Fixture::new();
    git(f.0.path(), &["commit", "-qam", "fix: sums"]);
    let files: [BString; 1] = ["src/sum.rs".into()];
    let of = |revs: &[&str]| {
        let subject = f.subject_of(&revisions(revs), &Reviewing::default());
        subject.piece(&files)
    };
    let before = of(&["HEAD~1..HEAD"]);
    f.write(SUM[0]);
    git(f.0.path(), &["commit", "-qam", "revert: sums"]);
    let after = of(&["HEAD~1..HEAD"]);
    assert_eq!(after, before, "kept under the change it's of now");
    let other = of(&["HEAD~2..HEAD~1"]);
    assert_eq!(
        f.key(&["HEAD~2..HEAD~1"]).split_once(' ').map(|(of, _)| of),
        Some("range")
    );
    assert_ne!(other.key, after.key);
    assert_ne!(other.change, after.change);
}
