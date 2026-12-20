//! Staging, unstaging and discarding a hunk or picked lines of an
//! uncommitted diff, checked against what git then has in the index and the
//! working tree.
#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "fixture helpers fail the test at the step that broke"
)]

use std::ops::ControlFlow;
use std::path::Path;
use std::process::Command;

use dffy_core::diff::Options;
use dffy_core::git::{Applied, Edit, Error, FileDiff, Picked, Repo, Revisions};
use proptest::prelude::*;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).expect("utf-8 output")
}

fn write(dir: &Path, path: &str, content: &str) {
    std::fs::write(dir.join(path), content).expect("write");
}

/// A repository with `path` committed as `committed` and changed to
/// `worktree`.
fn repo(path: &str, committed: &str, worktree: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    let d = dir.path();
    git(d, &["init", "-q", "-b", "main"]);
    write(d, path, committed);
    git(d, &["add", "-A"]);
    git(d, &["commit", "-q", "-m", "init"]);
    write(d, path, worktree);
    dir
}

/// Which diff the viewer shows.
#[derive(Clone, Copy)]
enum View {
    /// Plain `dffy`: `HEAD` against the working tree.
    Plain,
    Staged,
    Unstaged,
}

/// `path`'s diff as `view` shows it.
fn shown(dir: &Path, view: View, path: &str) -> (Repo, FileDiff) {
    let repo = Repo::discover(dir).expect("repo");
    let diff = shown_by(&repo, view, path);
    (repo, diff)
}

/// What [`Repo::apply_lines`] says of `edit` by `repo`, which knows what it
/// staged, with the diff shown again before, as the viewer does.
fn press(
    repo: &Repo,
    path: &str,
    edit: Edit,
    picked: impl Fn(&FileDiff) -> Picked,
) -> Result<Applied, Error> {
    let diff = shown_by(repo, View::Plain, path);
    repo.apply_lines(&diff, &picked(&diff), edit)
}

fn shown_by(repo: &Repo, view: View, path: &str) -> FileDiff {
    let revisions = Revisions {
        staged: matches!(view, View::Staged),
        unstaged: matches!(view, View::Unstaged),
        ..Revisions::default()
    };
    let spec = repo.resolve_revisions(&revisions).expect("resolves");
    let mut found = None;
    repo.for_each_change(&spec, &[path.into()], |c| {
        found = Some(c);
        ControlFlow::Break(())
    })
    .expect("lists");
    repo.file_diff(found.expect("listed"), &Options::default())
        .expect("diffs")
}

/// Applies `edit` to `picked` lines of `path` as `view` shows it, and
/// returns how many lines it took.
fn apply(
    dir: &Path,
    view: View,
    path: &str,
    edit: Edit,
    picked: impl Fn(&FileDiff) -> Picked,
) -> usize {
    let (repo, diff) = shown(dir, view, path);
    repo.apply_lines(&diff, &picked(&diff), edit)
        .unwrap_or_else(|e| panic!("{e}"))
        .lines
}

fn refused(
    dir: &Path,
    view: View,
    path: &str,
    edit: Edit,
    picked: impl Fn(&FileDiff) -> Picked,
) -> String {
    let (repo, diff) = shown(dir, view, path);
    match repo.apply_lines(&diff, &picked(&diff), edit) {
        Err(e @ Error::Refused(_)) => e.to_string(),
        other => panic!("not refused: {other:?}"),
    }
}

/// Why nothing was written.
fn not_written(of: Result<Applied, Error>) -> String {
    match of {
        Err(e @ Error::Refused(_)) => e.to_string(),
        other => panic!("not refused: {other:?}"),
    }
}

fn hunk(i: usize) -> impl Fn(&FileDiff) -> Picked {
    move |diff| Picked::hunk(&diff.hunks[i])
}

fn all(diff: &FileDiff) -> Picked {
    let mut picked = Picked::default();
    for h in &diff.hunks {
        let p = Picked::hunk(h);
        picked.old.extend(p.old);
        picked.new.extend(p.new);
    }
    picked
}

/// Lines by 0-based index: of the old side, then of the new.
fn lines(old: &'static [usize], new: &'static [usize]) -> impl Fn(&FileDiff) -> Picked {
    move |_| Picked {
        old: old.to_vec(),
        new: new.to_vec(),
    }
}

fn index(dir: &Path, path: &str) -> String {
    git(dir, &["show", &format!(":{path}")])
}

fn worktree(dir: &Path, path: &str) -> String {
    std::fs::read_to_string(dir.join(path)).expect("read")
}

const TEN: &str = "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n11\n12\n13\n14\n15\n16\n17\n18\n19\n20\n";

fn ten_with(edits: &[(&str, &str)]) -> String {
    edits.iter().fold(TEN.to_owned(), |text, (from, to)| {
        text.replacen(from, to, 1)
    })
}

#[test]
fn staging_a_hunk_takes_only_that_hunk() {
    let edited = ten_with(&[("2\n", "two\n"), ("18\n", "eighteen\n")]);
    let dir = repo("f.txt", TEN, &edited);
    let d = dir.path();
    assert_eq!(apply(d, View::Unstaged, "f.txt", Edit::Stage, hunk(1)), 2);
    assert_eq!(index(d, "f.txt"), ten_with(&[("18\n", "eighteen\n")]));
    assert_eq!(worktree(d, "f.txt"), edited);
}

/// As `git add -p` edits a hunk: a removed line left out stays, an added
/// line left out isn't added.
#[test]
fn staging_picked_lines_keeps_removals_left_out_and_drops_additions() {
    let edited = ten_with(&[("5\n", "five\nfive more\n")]);
    // Old line 4 is "5"; new lines 4 and 5 are "five" and "five more".
    let cases: [(&[usize], &[usize], usize, &str); 4] = [
        (&[], &[4], 1, "4\n5\nfive\n6\n"),
        (&[4], &[], 1, "4\n6\n"),
        (&[4], &[5], 2, "4\nfive more\n6\n"),
        (&[4], &[4, 5], 3, "4\nfive\nfive more\n6\n"),
    ];
    for (old, new, taken, around) in cases {
        let dir = repo("f.txt", TEN, &edited);
        let d = dir.path();
        assert_eq!(
            apply(d, View::Unstaged, "f.txt", Edit::Stage, move |_| Picked {
                old: old.to_vec(),
                new: new.to_vec(),
            }),
            taken
        );
        let staged = index(d, "f.txt");
        assert!(
            staged.contains(&format!("3\n{around}7\n")),
            "{old:?} {new:?}: {staged:?}"
        );
    }
}

#[test]
fn hunks_at_the_start_and_end_of_a_file() {
    let edited = format!("zero\n{}21\n", TEN.replacen("1\n", "one\n", 1));
    let dir = repo("f.txt", TEN, &edited);
    let d = dir.path();
    // Only the first line's new version: the old one stays above it.
    apply(d, View::Unstaged, "f.txt", Edit::Stage, lines(&[], &[1]));
    assert_eq!(index(d, "f.txt"), format!("1\none\n{}", &TEN[2..]));
    apply(d, View::Unstaged, "f.txt", Edit::Stage, |diff| {
        Picked::hunk(diff.hunks.last().expect("a hunk"))
    });
    assert!(index(d, "f.txt").ends_with("20\n21\n"));
    apply(d, View::Unstaged, "f.txt", Edit::Stage, all);
    assert_eq!(index(d, "f.txt"), edited);
}

#[test]
fn a_missing_newline_at_the_end_goes_with_its_line() {
    let dir = repo("f.txt", "a\nb", "a\nb\nc");
    let d = dir.path();
    let why = refused(d, View::Unstaged, "f.txt", Edit::Stage, lines(&[], &[2]));
    assert!(why.contains("newline"), "{why}");
    assert_eq!(index(d, "f.txt"), "a\nb");
    apply(d, View::Unstaged, "f.txt", Edit::Stage, all);
    assert_eq!(index(d, "f.txt"), "a\nb\nc");
    // Taking the line back out restores the missing newline.
    apply(d, View::Staged, "f.txt", Edit::Unstage, all);
    assert_eq!(index(d, "f.txt"), "a\nb");
}

/// Discarding restores the working tree from the index, so it takes only
/// what a diff of the working tree shows: lines shown staged are refused,
/// and the working tree keeps its edit.
#[test]
fn staged_lines_are_not_discarded() {
    let edited = ten_with(&[("2\n", "two\n")]);
    let dir = repo("f.txt", TEN, &ten_with(&[("2\n", "deux\n")]));
    let d = dir.path();
    write(d, "f.txt", &edited);
    git(d, &["add", "f.txt"]);
    write(
        d,
        "f.txt",
        &ten_with(&[("2\n", "two\n"), ("9\n", "nine\n")]),
    );
    let why = refused(d, View::Staged, "f.txt", Edit::Discard, all);
    assert!(why.contains("unstage"), "{why}");
    let (_, diff) = shown(d, View::Staged, "f.txt");
    assert!(Edit::Discard.check(&diff).is_err(), "before any I/O");
    assert!(worktree(d, "f.txt").contains("nine"));
}

#[test]
fn crlf_lines_are_staged_as_they_are() {
    let dir = repo("f.txt", "a\r\nb\r\nc\r\n", "a\r\nB\r\nc\r\nd\r\n");
    let d = dir.path();
    apply(d, View::Unstaged, "f.txt", Edit::Stage, lines(&[1], &[1]));
    assert_eq!(index(d, "f.txt"), "a\r\nB\r\nc\r\n");
}

#[test]
fn unstaging_reverses_staging_line_by_line() {
    let edited = ten_with(&[("5\n", "five\nfive more\n"), ("18\n", "eighteen\n")]);
    let dir = repo("f.txt", TEN, &edited);
    let d = dir.path();
    git(d, &["add", "f.txt"]);
    // In reverse, an added line left out stays, a removed one isn't put back.
    assert_eq!(
        apply(d, View::Staged, "f.txt", Edit::Unstage, lines(&[4], &[4])),
        2
    );
    let staged = index(d, "f.txt");
    assert!(staged.contains("4\n5\nfive more\n6\n"), "{staged:?}");
    assert!(staged.contains("eighteen"), "{staged:?}");
    apply(d, View::Staged, "f.txt", Edit::Unstage, all);
    assert_eq!(index(d, "f.txt"), TEN);
    assert_eq!(worktree(d, "f.txt"), edited);
}

#[test]
fn discarding_restores_the_working_tree_from_the_index() {
    let edited = ten_with(&[("5\n", "five\nfive more\n"), ("18\n", "eighteen\n")]);
    let dir = repo("f.txt", TEN, &edited);
    let d = dir.path();
    apply(d, View::Unstaged, "f.txt", Edit::Discard, lines(&[], &[5]));
    let now = worktree(d, "f.txt");
    assert!(now.contains("4\nfive\n6\n"), "{now:?}");
    apply(d, View::Unstaged, "f.txt", Edit::Discard, hunk(0));
    assert_eq!(worktree(d, "f.txt"), ten_with(&[("18\n", "eighteen\n")]));
    assert_eq!(index(d, "f.txt"), TEN);
}

/// Lines edited after the diff was shown aren't discarded: the discard is
/// refused, and the edit stays. An edit elsewhere in the file doesn't stand
/// in the way, and stays too.
#[test]
fn discarding_lines_edited_since_they_were_shown_is_refused() {
    let edited = ten_with(&[("5\n", "five\n")]);
    let dir = repo("f.txt", TEN, &edited);
    let d = dir.path();
    let (repo, diff) = shown(d, View::Unstaged, "f.txt");
    let again = ten_with(&[("5\n", "FIVE\n")]);
    write(d, "f.txt", &again);
    let why = match repo.apply_lines(&diff, &Picked::hunk(&diff.hunks[0]), Edit::Discard) {
        Err(e @ Error::Refused(_)) => e.to_string(),
        other => panic!("not refused: {other:?}"),
    };
    assert!(why.contains("changed since it was shown"), "{why}");
    assert_eq!(worktree(d, "f.txt"), again);

    let (repo, diff) = shown(d, View::Unstaged, "f.txt");
    write(
        d,
        "f.txt",
        &ten_with(&[("5\n", "FIVE\n"), ("18\n", "eighteen\n")]),
    );
    repo.apply_lines(&diff, &Picked::hunk(&diff.hunks[0]), Edit::Discard)
        .expect("discards");
    assert_eq!(worktree(d, "f.txt"), ten_with(&[("18\n", "eighteen\n")]));
}

/// The discard's plan counts the lines it would take back, those of the
/// working tree only, and where they are in it; nothing is written.
#[test]
fn a_discard_plan_counts_only_unstaged_lines() {
    let edited = ten_with(&[("2\n", "two\n"), ("5\n", "five\nfive more\n")]);
    let dir = repo("f.txt", TEN, &edited);
    let d = dir.path();
    git(d, &["add", "f.txt"]);
    write(
        d,
        "f.txt",
        &ten_with(&[("2\n", "two\n"), ("5\n", "FIVE\n")]),
    );
    let (repo, diff) = shown(d, View::Plain, "f.txt");
    // The plain diff shows 4 changed lines; only those of line 5 differ
    // from the index, where it's 2 lines: 3 in all, at line 5.
    assert_eq!(all(&diff).changed(&diff), 4);
    let planned = repo
        .plan_lines(&diff, &all(&diff), Edit::Discard)
        .expect("plans")
        .applied;
    assert_eq!((planned.lines, planned.at), (3, Some((5, 5))));
    assert_eq!(
        worktree(d, "f.txt"),
        ten_with(&[("2\n", "two\n"), ("5\n", "FIVE\n")])
    );
}

/// Unstaging picked lines of two hunks, the first of which adds a line:
/// the second hunk's lines are found where the first one moved them.
#[test]
fn unstaging_lines_of_two_hunks_after_one_that_adds_a_line() {
    let edited = ten_with(&[("5\n", "five\nfive more\n"), ("18\n", "eighteen\n")]);
    let dir = repo("f.txt", TEN, &edited);
    let d = dir.path();
    git(d, &["add", "f.txt"]);
    // New lines 5 ("five more") and 18 ("eighteen"), old line 17 ("18").
    assert_eq!(
        apply(
            d,
            View::Staged,
            "f.txt",
            Edit::Unstage,
            lines(&[17], &[5, 18])
        ),
        3
    );
    assert_eq!(index(d, "f.txt"), ten_with(&[("5\n", "five\n")]));
    assert_eq!(worktree(d, "f.txt"), edited);
}

/// With `eol=crlf` the index holds LF lines and the working tree CRLF ones:
/// staging and discarding read the working tree as git stores it, and the
/// file keeps its CRLF lines.
#[test]
fn staging_and_discarding_with_crlf_checkout() {
    let dir = tempfile::tempdir().expect("tempdir");
    let d = dir.path();
    git(d, &["init", "-q", "-b", "main"]);
    write(d, ".gitattributes", "f.txt text eol=crlf\n");
    write(d, "f.txt", "a\r\nb\r\nc\r\n");
    git(d, &["add", "-A"]);
    git(d, &["commit", "-q", "-m", "init"]);
    assert_eq!(index(d, "f.txt"), "a\nb\nc\n");
    write(d, "f.txt", "a\r\nB\r\nc\r\nd\r\n");
    apply(d, View::Unstaged, "f.txt", Edit::Stage, lines(&[1], &[1]));
    assert_eq!(index(d, "f.txt"), "a\nB\nc\n");
    apply(d, View::Unstaged, "f.txt", Edit::Discard, all);
    assert_eq!(worktree(d, "f.txt"), "a\r\nB\r\nc\r\n");
}

/// Plain `dffy` shows `HEAD` against the working tree, so after one hunk is
/// staged the file is partly staged and every hunk is still on screen.
#[test]
fn partly_staged_files_take_each_hunk_in_turn_from_the_plain_diff() {
    let edited = ten_with(&[("2\n", "two\n"), ("10\n", "ten\n"), ("18\n", "eighteen\n")]);
    let dir = repo("f.txt", TEN, &edited);
    let d = dir.path();
    apply(d, View::Plain, "f.txt", Edit::Stage, hunk(0));
    apply(d, View::Plain, "f.txt", Edit::Stage, hunk(1));
    assert_eq!(
        index(d, "f.txt"),
        ten_with(&[("2\n", "two\n"), ("10\n", "ten\n")])
    );
    // Already staged: nothing left to stage there.
    let why = refused(d, View::Plain, "f.txt", Edit::Stage, hunk(0));
    assert!(why.contains("nothing to stage"), "{why}");
    apply(d, View::Plain, "f.txt", Edit::Unstage, hunk(0));
    assert_eq!(index(d, "f.txt"), ten_with(&[("10\n", "ten\n")]));
    apply(d, View::Plain, "f.txt", Edit::Discard, hunk(2));
    assert_eq!(
        worktree(d, "f.txt"),
        ten_with(&[("2\n", "two\n"), ("10\n", "ten\n")])
    );
}

/// Functions that say nearly the same, two of them picked: once they're
/// staged nothing of them is left to stage or to discard, and they're taken
/// back whole.
#[test]
fn picked_functions_are_told_from_others_like_them() {
    let function = |n: usize| {
        format!(
            "fn total_{n}(all: &[u32]) -> u32 {{\n    let mut sum = 0;\n    for one in all {{\n        sum += one;\n    }}\n    sum\n}}\n\n"
        )
    };
    let head = "use std::fmt;\n\nfn first() {\n    one();\n}\n\nfn last() {}\n";
    let at = head.find("fn last").expect("there");
    let with = |of: &[usize]| {
        let functions: String = of.iter().map(|&n| function(n)).collect();
        format!("{}{functions}{}", &head[..at], &head[at..])
    };
    let file = with(&[1, 2, 3, 4, 5, 6, 7, 8]);
    let dir = repo("f.rs", head, &file);
    let d = dir.path();
    let pick = |of: &'static [usize]| {
        move |_: &FileDiff| Picked {
            old: Vec::new(),
            new: of.iter().flat_map(|n| 8 * n - 2..8 * n + 6).collect(),
        }
    };
    let repo = Repo::discover(d).expect("repo");
    let took = |edit, of: &'static [usize]| {
        let applied = press(&repo, "f.rs", edit, pick(of));
        applied
            .unwrap_or_else(|e| panic!("{edit:?} {of:?}: {e}"))
            .lines
    };
    assert_eq!(took(Edit::Stage, &[1, 5]), 16);
    assert_eq!(index(d, "f.rs"), with(&[1, 5]));
    for edit in [Edit::Stage, Edit::Discard] {
        let why = not_written(press(&repo, "f.rs", edit, pick(&[1, 5])));
        assert!(why.contains("nothing to"), "{why}");
    }
    assert_eq!(worktree(d, "f.rs"), file);
    // One beside those staged.
    took(Edit::Stage, &[2]);
    assert_eq!(index(d, "f.rs"), with(&[1, 2, 5]));
    took(Edit::Unstage, &[2]);
    assert_eq!(took(Edit::Unstage, &[1, 5]), 16);
    assert_eq!(index(d, "f.rs"), head);
    took(Edit::Stage, &[5]);
    took(Edit::Discard, &[4, 5]);
    assert_eq!(worktree(d, "f.rs"), with(&[1, 2, 3, 5, 6, 7, 8]));
    assert_eq!(index(d, "f.rs"), with(&[5]));
    // What's staged is still known after that, and after an edit elsewhere.
    let edited = format!("{}// new\n", with(&[1, 2, 3, 5, 6, 7, 8]));
    write(d, "f.rs", &edited);
    let sixth = |_: &FileDiff| Picked {
        old: Vec::new(),
        new: (38..46).collect(),
    };
    press(&repo, "f.rs", Edit::Stage, sixth).expect("stages");
    assert_eq!(index(d, "f.rs"), with(&[5, 6]));
}

/// Of what git staged dffy has only the text: whole functions are staged and
/// unstaged as is likeliest, which is right and said, and taken back as it was
/// byte for byte. None of them are discarded.
#[test]
fn what_git_staged_is_read_as_is_likeliest() {
    let function = |n: usize| format!("fn f{n}() {{\n    let a = start();\n    run(a);\n}}\n\n");
    let head = "fn main() {}\n";
    let with = |of: &[usize]| {
        let functions: String = of.iter().map(|&n| function(n)).collect();
        format!("{functions}{head}")
    };
    let file = with(&[0, 1, 2, 3, 4]);
    let pick = |of: usize| {
        move |_: &FileDiff| Picked {
            old: Vec::new(),
            new: (of * 5..of * 5 + 5).collect(),
        }
    };
    let dir = repo("f.rs", head, &with(&[0, 3]));
    let d = dir.path();
    git(d, &["add", "f.rs"]);
    write(d, "f.rs", &file);
    for (edit, of, then) in [
        (Edit::Stage, 2, with(&[0, 2, 3])),
        (Edit::Unstage, 3, with(&[0])),
    ] {
        let repo = Repo::discover(d).expect("repo");
        let took = press(&repo, "f.rs", edit, pick(of)).expect("is likely");
        assert_eq!((took.lines, took.likely), (5, true), "{edit:?}");
        assert_eq!(index(d, "f.rs"), then, "{edit:?}");
        // Pressed again it's done.
        not_written(press(&repo, "f.rs", edit, pick(of)));
        // With git busy it isn't taken back, and can be once git is done.
        let lock = d.join(".git/index.lock");
        std::fs::write(&lock, "").expect("lock");
        assert!(repo.take_back(b"f.rs".into()).is_err());
        std::fs::remove_file(&lock).expect("unlock");
        assert_eq!(index(d, "f.rs"), then, "{edit:?}");
        let back = repo.take_back(b"f.rs".into()).expect("takes back");
        assert_eq!((back.lines, back.likely), (5, false));
        assert_eq!(index(d, "f.rs"), with(&[0, 3]), "{edit:?}");
        not_written(repo.take_back(b"f.rs".into()));

        // Not with the index another by then.
        press(&repo, "f.rs", edit, pick(of)).expect("is likely");
        git(d, &["reset", "-q"]);
        not_written(repo.take_back(b"f.rs".into()));
        assert_eq!(index(d, "f.rs"), head);
        write(d, "f.rs", &with(&[0, 3]));
        git(d, &["add", "f.rs"]);
        write(d, "f.rs", &file);
    }
    for of in [2, 3] {
        refused(d, View::Plain, "f.rs", Edit::Discard, pick(of));
    }
    // What's likely staged is still not known for a discard.
    let repo = Repo::discover(d).expect("repo");
    press(&repo, "f.rs", Edit::Stage, pick(2)).expect("is likely");
    not_written(press(&repo, "f.rs", Edit::Discard, pick(1)));
    assert_eq!(worktree(d, "f.rs"), file);
}

/// With the blank line before a function picked, the index may as well have the
/// one after it: the key again does nothing then too, with it known which it
/// is or not.
#[test]
fn picked_functions_at_the_end_are_staged_once() {
    let with = |of: &[usize]| {
        let function = |n: &usize| format!("\n/// The sum {n}.\nfn sum_{n}() {{\n    sum();\n}}\n");
        let functions: String = of.iter().map(function).collect();
        format!("fn first() {{\n    one();\n}}\n{functions}")
    };
    let file = with(&[1, 2, 3, 4, 5, 6, 7, 8]);
    let dir = repo("f.rs", &with(&[]), &file);
    let d = dir.path();
    let pick = lines(&[], &[3, 4, 5, 6, 7, 23, 24, 25, 26, 27]);
    let repo = Repo::discover(d).expect("repo");
    let staged = press(&repo, "f.rs", Edit::Stage, &pick).expect("stages");
    assert_eq!(staged.lines, 10);
    assert_eq!(index(d, "f.rs"), with(&[1, 5]));
    for edit in [Edit::Stage, Edit::Discard] {
        not_written(press(&repo, "f.rs", edit, &pick));
        let why = refused(d, View::Plain, "f.rs", edit, &pick);
        assert!(why.contains("these lines are staged"), "{why}");
    }
    let back = press(&repo, "f.rs", Edit::Unstage, &pick).expect("unstages");
    assert_eq!(back.lines, 10);
    assert_eq!(index(d, "f.rs"), with(&[]));
    assert_eq!(worktree(d, "f.rs"), file);
}

/// A few cases, as each starts git a dozen times, or as many as
/// `PROPTEST_CASES` has.
fn few() -> ProptestConfig {
    let asked = std::env::var_os("PROPTEST_CASES").is_some();
    let config = ProptestConfig::default();
    ProptestConfig {
        cases: if asked { config.cases } else { 40 },
        failure_persistence: None,
        max_global_rejects: u32::MAX,
        ..config
    }
}

proptest! {
    #![proptest_config(few())]

    /// Files of which many lines say the same, any of them staged and any
    /// picked: git takes what's written for it, the key again does nothing,
    /// and only what it's for changes.
    #[test]
    fn any_lines_of_any_files(
        texts in prop::collection::vec(prop::collection::vec(0..4_usize, 1..12), 3),
        picks in any::<u32>(),
    ) {
        let lines = ["a\n", "  b\n", "}\n", "\n"];
        let [head, staged, file] = [0, 1, 2].map(|n| -> String {
            texts[n].iter().map(|&line| lines[line]).collect()
        });
        if head == file {
            return Ok(());
        }
        let dir = repo("f", &head, &staged);
        let d = dir.path();
        git(d, &["add", "f"]);
        write(d, "f", &file);
        let (repo, diff) = shown(d, View::Plain, "f");
        let whole = all(&diff);
        let some = |lines: Vec<usize>, by: usize| {
            let lines = lines.into_iter().enumerate();
            lines.filter(|(n, _)| picks >> (n + by) & 1 == 1).map(|(_, line)| line).collect()
        };
        let picked = Picked { old: some(whole.old, 0), new: some(whole.new, 16) };
        for edit in [Edit::Stage, Edit::Unstage, Edit::Discard] {
            let was = [index(d, "f"), worktree(d, "f")];
            let took = repo.apply_lines(&diff, &picked, edit);
            prop_assert!(!matches!(took, Err(Error::Apply(_))), "{took:?}");
            let now = [index(d, "f"), worktree(d, "f")];
            let kept = usize::from(edit != Edit::Discard);
            prop_assert_eq!(&was[kept], &now[kept]);
            prop_assert_eq!(took.is_ok(), was != now);
            let again = repo.apply_lines(&diff, &picked, edit);
            prop_assert!(again.is_err(), "{edit:?} {again:?}");
        }
    }

    /// With the index or the file another between the plan and the write, what
    /// was worked out on what it was isn't written over it.
    #[test]
    fn nothing_is_written_over_what_changed_since(
        texts in prop::collection::vec(prop::collection::vec(0..4_usize, 0..9), 4),
        edit in prop::sample::select(vec![Edit::Stage, Edit::Unstage, Edit::Discard]),
        file_changes in any::<bool>(),
    ) {
        let lines = ["a\n", "  b\n", "}\n", "\n"];
        let [head, staged, file, then] = [0, 1, 2, 3].map(|n| -> String {
            texts[n].iter().map(|&line| lines[line]).collect()
        });
        prop_assume!(head != file);
        let dir = repo("f", &head, &staged);
        let d = dir.path();
        git(d, &["add", "f"]);
        write(d, "f", &file);
        let (repo, diff) = shown(d, View::Plain, "f");
        let Ok(plan) = repo.plan_lines(&diff, &all(&diff), edit) else {
            return Ok(());
        };
        write(d, "f", &then);
        if !file_changes {
            git(d, &["add", "f"]);
            write(d, "f", &file);
        }
        let was = [index(d, "f"), worktree(d, "f")];
        let wrote = repo.write_plan(&plan);
        let now = [index(d, "f"), worktree(d, "f")];
        let concerned = if file_changes { edit == Edit::Discard && then != file } else { then != staged };
        if concerned {
            prop_assert!(matches!(wrote, Err(Error::Refused(_))), "{wrote:?}");
            prop_assert_eq!(was, now);
        } else {
            prop_assert!(wrote.is_ok(), "{wrote:?}");
            let kept = usize::from(edit != Edit::Discard);
            prop_assert_eq!(&was[kept], &now[kept]);
        }
    }

    /// With a change whose lines are told apart by where they are, whatever
    /// is staged of it by git or by dffy: the lines picked change, by what
    /// git then says is in the index and by what's on disk, and no others
    /// do. Of what dffy staged none is refused.
    #[test]
    fn git_has_just_the_lines_picked(
        lines in prop::collection::vec((0..7_usize, any::<bool>()), 1..14),
        picks in prop::collection::vec((0..14_usize, 1..9_usize), 1..3),
        edit in prop::sample::select(vec![Edit::Stage, Edit::Unstage, Edit::Discard]),
        (crlf, ended, by_dffy) in (any::<bool>(), any::<bool>(), any::<bool>()),
    ) {
        // As a diff has them, those that go before those that come.
        let mut lines = lines;
        for run in lines.chunk_by_mut(|a, b| a.0 >= 2 && b.0 >= 2) {
            run.sort_by_key(|(kind, _)| *kind != 2);
        }
        // Kept lines say their number, as do the old side's; the new one's
        // what many do.
        let says = |n: usize| {
            let line = match lines[n].0 {
                0 | 1 => format!("kept {n}"),
                2 => format!("old {n}"),
                of => ["  a", "}", "", "  b"][of - 3].to_owned(),
            };
            let last = n + 1 == lines.len() && !ended && !line.is_empty();
            line + if last { "" } else if crlf { "\r\n" } else { "\n" }
        };
        let kind = |n: usize| lines[n].0;
        let text = |has: &dyn Fn(usize) -> bool| -> String {
            (0..lines.len()).filter(|&n| has(n)).map(says).collect()
        };
        let (head, file) = (text(&|n| kind(n) < 3), text(&|n| kind(n) != 2));
        let picked = |n: usize| picks.iter().any(|(from, len)| (*from..from + len).contains(&n));
        // Those of one side that a text has where the change is made or not.
        let with = |made: &dyn Fn(usize) -> bool| text(&|n| match kind(n) {
            0 | 1 => true,
            2 => !made(n),
            _ => made(n),
        });
        let staged = |n: usize| kind(n) >= 2 && lines[n].1;
        // A line after one with no newline is another line.
        let last_kept = kind(lines.len() - 1) < 2 || ended;
        prop_assume!(last_kept && head != file);

        let dir = repo("f", &head, &file);
        let d = dir.path();
        let (repo, diff) = shown(d, View::Plain, "f");
        let of = |has: &dyn Fn(usize) -> bool| {
            let side = |there: &dyn Fn(usize) -> bool| {
                let on = (0..lines.len()).filter(|&n| there(n)).enumerate();
                on.filter(|(_, n)| has(*n)).map(|(i, _)| i).collect::<Vec<_>>()
            };
            Picked { old: side(&|n| kind(n) < 3), new: side(&|n| kind(n) != 2) }
        };
        prop_assume!(of(&|n| kind(n) >= 2).changed(&diff) == (0..lines.len()).filter(|&n| kind(n) >= 2).count());
        let index_is = with(&staged);
        if by_dffy {
            let staged = repo.apply_lines(&diff, &of(&staged), Edit::Stage);
            prop_assert!(staged.is_ok() || index_is == head);
        } else {
            write(d, "f", &index_is);
            git(d, &["add", "f"]);
            write(d, "f", &file);
        }
        prop_assert_eq!(&index(d, "f"), &index_is);
        let took = repo.apply_lines(&diff, &of(&picked), edit);
        let done = match edit {
            Edit::Stage => with(&|n| staged(n) || picked(n)),
            Edit::Unstage => with(&|n| staged(n) && !picked(n)),
            Edit::Discard => with(&|n| staged(n) || !picked(n)),
        };
        let (index_now, file_now) = (index(d, "f"), worktree(d, "f"));
        let (has, other) = if edit == Edit::Discard { (&file_now, &index_now) } else { (&index_now, &file_now) };
        let (was, kept) = if edit == Edit::Discard { (&file, &index_is) } else { (&index_is, &file) };
        prop_assert_eq!(other, kept);
        match took {
            // What's only likely is the index's alone, is said, and is taken
            // back byte for byte.
            Ok(took) if took.likely => {
                prop_assert!(!by_dffy && edit != Edit::Discard);
                prop_assert!(repo.take_back(b"f".into()).is_ok());
                prop_assert_eq!(&index(d, "f"), &index_is);
                prop_assert_eq!(&worktree(d, "f"), &file);
            }
            Ok(_) => prop_assert_eq!(has, &done),
            Err(why) => {
                prop_assert_eq!(has, was);
                prop_assert!(matches!(why, Error::Refused(_)), "{why:?}");
                prop_assert!(!by_dffy || done == *was, "{edit:?}: {why}");
            }
        }
    }
}

/// A discard takes what its plan said or nothing: with what's staged other by
/// then, or the file, it says so and the file stays.
#[test]
fn a_discard_is_the_one_planned_or_none() {
    let dir = repo("f.txt", "a\nb\n", "a\nAAA\nBBB\nb\n");
    let d = dir.path();
    git(d, &["add", "f.txt"]);
    let edited = "a\nAAA\nBBB\nCCC\nb\n";
    write(d, "f.txt", edited);
    let (repo, diff) = shown(d, View::Plain, "f.txt");
    let picked = all(&diff);
    let plan = || {
        repo.plan_lines(&diff, &picked, Edit::Discard)
            .expect("plans")
    };
    let planned = plan();
    let says = (planned.applied.lines, planned.applied.at);
    assert_eq!(says, (1, Some((4, 4))));
    git(d, &["reset", "-q"]);
    let why = not_written(repo.write_plan(&planned));
    assert!(why.contains("staged of it changed since"), "{why}");
    assert_eq!(worktree(d, "f.txt"), edited);

    // The same lines elsewhere in the file, or any edit of it.
    git(d, &["add", "f.txt"]);
    write(d, "f.txt", "a\nAAA\nBBB\nCCC\nDDD\nb\n");
    let (repo, diff) = shown(d, View::Plain, "f.txt");
    let planned = repo.plan_lines(&diff, &lines(&[], &[4])(&diff), Edit::Discard);
    let planned = planned.expect("plans");
    let moved = "a\nDDD\nAAA\nBBB\nCCC\nDDD\nb\n";
    write(d, "f.txt", moved);
    let why = not_written(repo.write_plan(&planned));
    assert!(why.contains("changed since"), "{why}");
    assert_eq!(worktree(d, "f.txt"), moved);
    std::fs::remove_file(d.join("f.txt")).expect("rm");
    not_written(repo.write_plan(&planned));
    assert!(!d.join("f.txt").exists());

    write(d, "new.txt", "x\n");
    let (repo, diff) = shown(d, View::Plain, "new.txt");
    let planned = repo.plan_lines(&diff, &all(&diff), Edit::Discard);
    let planned = planned.expect("plans");
    git(d, &["add", "new.txt"]);
    not_written(repo.write_plan(&planned));
    git(d, &["rm", "-q", "--cached", "new.txt"]);
    write(d, "new.txt", "y\n");
    not_written(repo.write_plan(&planned));
    assert!(d.join("new.txt").exists());
}

/// Lines go into the index that they were worked out for, or into none: git
/// finds no other place for them in one that's another by then.
#[test]
fn staging_is_into_the_index_it_was_planned_on() {
    let block = "x\ny\nz\n";
    let committed = format!("{block}{block}");
    let dir = repo("f.txt", &committed, &format!("{block}new\n{block}"));
    let d = dir.path();
    let (repo, diff) = shown(d, View::Plain, "f.txt");
    let planned = repo.plan_lines(&diff, &all(&diff), Edit::Stage);
    let planned = planned.expect("plans");
    let file = worktree(d, "f.txt");
    let other = format!("{block}{committed}");
    write(d, "f.txt", &other);
    git(d, &["add", "f.txt"]);
    write(d, "f.txt", &file);
    let why = not_written(repo.write_plan(&planned));
    assert!(why.contains("changed since"), "{why}");
    assert_eq!(index(d, "f.txt"), other);
}

/// Lines that may be staged already, as others just like them are, are
/// discarded only where that makes no difference.
#[test]
fn a_discard_is_never_a_guess() {
    let function = |n: usize| format!("fn f{n}() {{\n    run();\n}}\n\n");
    let head = "fn main() {}\n";
    let file = format!("{}{}{head}", function(0), function(1));
    let setup = |staged: &str| {
        let dir = repo("f.rs", head, staged);
        git(dir.path(), &["add", "f.rs"]);
        write(dir.path(), "f.rs", &file);
        dir
    };
    // The body of one of the two, either.
    let staged = format!("    run();\n}}\n\n{head}");
    let dir = setup(&staged);
    let d = dir.path();
    refused(
        d,
        View::Plain,
        "f.rs",
        Edit::Discard,
        lines(&[], &[0, 1, 2, 3]),
    );
    assert_eq!(worktree(d, "f.rs"), file);
    assert_eq!(index(d, "f.rs"), staged);

    let dir = repo("f", "", "b\n");
    let d = dir.path();
    git(d, &["add", "f"]);
    write(d, "f", "b\n\nb\n");
    let (repo, diff) = shown(d, View::Plain, "f");
    for picked in [&[0_usize][..], &[2]] {
        let picked = Picked {
            old: Vec::new(),
            new: picked.to_vec(),
        };
        not_written(repo.apply_lines(&diff, &picked, Edit::Discard));
    }
    assert_eq!(worktree(d, "f"), "b\n\nb\n");
    // Staged all the same, it's said and can be had back.
    let picked = lines(&[], &[1, 2])(&diff);
    let took = repo.apply_lines(&diff, &picked, Edit::Stage);
    if took.is_ok_and(|took| took.likely) {
        repo.take_back(b"f".into()).expect("takes back");
    }
    assert_eq!(index(d, "f"), "b\n");
}

/// A discard writes the file only where git's conversion loses nothing of it:
/// what a filter drops is nowhere else, and neither are its other lines' ends.
#[test]
fn a_discard_keeps_what_git_doesnt_store() {
    let dir = repo("f.txt", "a\nb\n", "a\nb\n");
    let d = dir.path();
    git(d, &["config", "filter.strip.clean", "sed '/^OUT/d'"]);
    write(d, ".gitattributes", "f.txt filter=strip\n");
    let edited = "a\nOUT 1\nnew\nb\n";
    write(d, "f.txt", edited);
    let why = refused(d, View::Unstaged, "f.txt", Edit::Discard, all);
    assert!(why.contains("edit it directly"), "{why}");
    assert_eq!(worktree(d, "f.txt"), edited);

    let dir = repo("f.txt", "a\nb\nc\n", "a\nb\nc\n");
    let d = dir.path();
    git(d, &["config", "core.autocrlf", "true"]);
    let edited = "a\r\nb\nnew\r\nc\r\n";
    write(d, "f.txt", edited);
    refused(d, View::Unstaged, "f.txt", Edit::Discard, all);
    assert_eq!(worktree(d, "f.txt"), edited);

    // On disk just as git stores it, there's nothing to lose: it stays so.
    write(d, "f.txt", "a\nB\nc\nnew\n");
    apply(d, View::Unstaged, "f.txt", Edit::Discard, hunk(0));
    assert_eq!(worktree(d, "f.txt"), "a\nb\nc\n");
}

/// An untracked file is deleted only as it was shown: not once it's staged,
/// which is its only way back, and not with what a filter hides of it.
#[test]
fn only_what_was_shown_is_deleted() {
    let dir = repo("f.txt", "a\n", "a\n");
    let d = dir.path();
    write(d, "new.txt", "x\n");
    let (repo, diff) = shown(d, View::Plain, "new.txt");
    git(d, &["add", "new.txt"]);
    let why = not_written(repo.apply_lines(&diff, &all(&diff), Edit::Discard));
    assert!(why.contains("staged"), "{why}");
    assert!(d.join("new.txt").exists());

    let dir = self::repo("f.txt", "a\n", "a\n");
    let d = dir.path();
    git(d, &["config", "filter.strip.clean", "sed '/^OUT/d'"]);
    write(d, ".gitattributes", "*.nb filter=strip\n");
    write(d, "new.nb", "x\n");
    let (repo, diff) = shown(d, View::Plain, "new.nb");
    write(d, "new.nb", "x\nOUT my only copy\n");
    not_written(repo.apply_lines(&diff, &all(&diff), Edit::Discard));
    assert!(d.join("new.nb").exists());
}

/// A new file of any size that's read takes any lines with half of it staged,
/// and the whole change too.
#[test]
fn a_long_file_half_staged_takes_more() {
    let of = |has: fn(usize) -> bool| {
        let lines = (0..3000).filter(|&n| has(n));
        let lines: Vec<String> = lines.map(|n| format!("line {n}\n")).collect();
        lines.concat()
    };
    let setup = || {
        let dir = repo("f.txt", "", &of(|n| n % 2 == 0));
        git(dir.path(), &["add", "f.txt"]);
        write(dir.path(), "f.txt", &of(|_| true));
        dir
    };
    let dir = setup();
    let d = dir.path();
    let more = |_: &FileDiff| Picked {
        old: Vec::new(),
        new: (0..1000).collect(),
    };
    assert_eq!(apply(d, View::Plain, "f.txt", Edit::Stage, more), 500);
    assert_eq!(index(d, "f.txt"), of(|n| n % 2 == 0 || n < 1000));
    let dir = setup();
    let d = dir.path();
    assert_eq!(apply(d, View::Plain, "f.txt", Edit::Stage, all), 1500);
    assert_eq!(index(d, "f.txt"), of(|_| true));
}

/// A discard leaves who may read the file as it was.
#[test]
fn a_discard_keeps_the_files_mode() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = repo("key.txt", "a\n", "a\nb\n");
    let d = dir.path();
    let full = d.join("key.txt");
    let mode = |mode| std::fs::set_permissions(&full, std::fs::Permissions::from_mode(mode));
    mode(0o600).expect("chmod");
    apply(d, View::Unstaged, "key.txt", Edit::Discard, all);
    assert_eq!(worktree(d, "key.txt"), "a\n");
    let meta = std::fs::metadata(&full).expect("there");
    assert_eq!(meta.permissions().mode() & 0o777, 0o600);
}

/// A line staged, then edited again: in the plain diff its `HEAD` version
/// and its working-tree version stand for the index's version between.
#[test]
fn a_line_staged_then_edited_again_moves_as_one_change() {
    let setup = || {
        let dir = repo("f.txt", "1\n2\n3\n", "1\ntwo\n3\n");
        git(dir.path(), &["add", "f.txt"]);
        write(dir.path(), "f.txt", "1\nTWO\n3\n");
        dir
    };
    let dir = setup();
    apply(dir.path(), View::Plain, "f.txt", Edit::Stage, all);
    assert_eq!(index(dir.path(), "f.txt"), "1\nTWO\n3\n");
    let dir = setup();
    apply(dir.path(), View::Plain, "f.txt", Edit::Unstage, all);
    assert_eq!(index(dir.path(), "f.txt"), "1\n2\n3\n");
    let dir = setup();
    apply(dir.path(), View::Plain, "f.txt", Edit::Discard, all);
    assert_eq!(worktree(dir.path(), "f.txt"), "1\ntwo\n3\n");
}

#[test]
fn untracked_files_stage_picked_lines_and_discard_whole() {
    let dir = repo("f.txt", "a\n", "a\n");
    let d = dir.path();
    write(d, "new.txt", "x\ny\nz\n");
    assert_eq!(
        apply(d, View::Plain, "new.txt", Edit::Stage, lines(&[], &[0, 2])),
        2
    );
    assert_eq!(index(d, "new.txt"), "x\nz\n");
    // Some lines of a new file out of the index leave it there, shorter.
    apply(d, View::Staged, "new.txt", Edit::Unstage, lines(&[], &[0]));
    assert_eq!(index(d, "new.txt"), "z\n");
    git(d, &["rm", "-qf", "--cached", "new.txt"]);
    let (repo, diff) = shown(d, View::Plain, "new.txt");
    let applied = repo
        .apply_lines(&diff, &Picked::hunk(&diff.hunks[0]), Edit::Discard)
        .expect("discards");
    assert!(applied.deleted);
    assert!(!d.join("new.txt").exists());
}

#[test]
fn a_deleted_file_stages_and_discards_whole() {
    let dir = repo("f.txt", "a\nb\n", "a\nb\n");
    let d = dir.path();
    std::fs::remove_file(d.join("f.txt")).expect("rm");
    apply(d, View::Unstaged, "f.txt", Edit::Discard, all);
    assert_eq!(worktree(d, "f.txt"), "a\nb\n");
    std::fs::remove_file(d.join("f.txt")).expect("rm");
    apply(d, View::Unstaged, "f.txt", Edit::Stage, all);
    assert_eq!(git(d, &["ls-files", "f.txt"]), "");
    apply(d, View::Staged, "f.txt", Edit::Unstage, all);
    assert_eq!(index(d, "f.txt"), "a\nb\n");
}

#[test]
fn a_deleted_executable_comes_back_with_its_folders() {
    use std::os::unix::fs::PermissionsExt as _;
    let path = "tools/bin/run.sh";
    let dir = repo("f.txt", "a\n", "a\n");
    let d = dir.path();
    let full = d.join(path);
    std::fs::create_dir_all(d.join("tools/bin")).expect("mkdir");
    write(d, path, "echo\n");
    std::fs::set_permissions(&full, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    git(d, &["add", path]);
    std::fs::remove_dir_all(d.join("tools")).expect("rm");
    apply(d, View::Unstaged, path, Edit::Discard, all);
    assert_eq!(worktree(d, path), "echo\n");
    let mode = std::fs::metadata(&full)
        .expect("there")
        .permissions()
        .mode();
    assert_eq!(mode & 0o100, 0o100);
    assert_eq!(git(d, &["diff", "--name-only"]), "");
}

#[test]
fn paths_with_spaces_and_quotes() {
    let name = "a \"b\" c.txt";
    let dir = repo(name, "1\n", "2\n");
    let d = dir.path();
    apply(d, View::Unstaged, name, Edit::Stage, all);
    assert_eq!(index(d, name), "2\n");
}

#[test]
fn binary_files_mode_changes_renames_and_conflicts_are_refused() {
    let dir = repo("bin", "a\0b", "a\0c");
    let why = refused(
        dir.path(),
        View::Unstaged,
        "bin",
        Edit::Stage,
        lines(&[], &[]),
    );
    assert!(why.contains("binary"), "{why}");

    let dir = repo("run.sh", "a\n", "b\n");
    let d = dir.path();
    git(d, &["update-index", "--chmod=+x", "run.sh"]);
    git(d, &["commit", "-q", "-m", "x"]);
    git(d, &["update-index", "--chmod=-x", "run.sh"]);
    let why = refused(d, View::Staged, "run.sh", Edit::Unstage, all);
    assert!(why.contains("mode"), "{why}");

    let dir = repo("old.txt", "1\n2\n3\n", "1\n2\n3\n");
    let d = dir.path();
    git(d, &["mv", "old.txt", "new.txt"]);
    let r = Repo::discover(d).expect("repo");
    let spec = r
        .resolve_revisions(&Revisions {
            staged: true,
            ..Revisions::default()
        })
        .expect("resolves");
    let mut changes = Vec::new();
    r.for_each_change(&spec, &[], |c| {
        changes.push(c);
        ControlFlow::Continue(())
    })
    .expect("lists");
    let renamed = r.detect_renames(changes, None).expect("renames");
    let diff = r
        .file_diff(renamed[0].clone(), &Options::default())
        .expect("diffs");
    let why = r
        .apply_lines(&diff, &Picked::default(), Edit::Unstage)
        .expect_err("refused")
        .to_string();
    assert!(why.contains("renamed"), "{why}");

    let dir = repo("f.txt", "a\n", "a\n");
    let d = dir.path();
    git(d, &["checkout", "-q", "-b", "other"]);
    write(d, "f.txt", "theirs\n");
    git(d, &["commit", "-q", "-am", "theirs"]);
    git(d, &["checkout", "-q", "main"]);
    write(d, "f.txt", "ours\n");
    git(d, &["commit", "-q", "-am", "ours"]);
    let merge = Command::new("git")
        .arg("-C")
        .arg(d)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "merge",
            "-q",
            "other",
        ])
        .output()
        .expect("git runs");
    assert!(!merge.status.success(), "the merge conflicts");
    let why = refused(d, View::Plain, "f.txt", Edit::Stage, all);
    assert!(why.contains("conflict"), "{why}");
}
