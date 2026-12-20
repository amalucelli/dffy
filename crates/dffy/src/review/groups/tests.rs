use std::fs;
use std::process::Command;

use dffy_core::diff::{Line, LineKind, Options, Text, Unchanged, hunks};
use dffy_core::git::{FileChange, Status, WhichCheckpoint};
use dffy_core::outline::Place;
use proptest::prelude::*;

use super::owners::{Owners, lines_of};
use super::request::{Claims, Diff};
use super::*;
use crate::plugin::agent::Answer;

mod agreement;
mod decisions;
mod pages;
mod pieces;
mod read;
mod readers;
mod ready;
mod summary;

/// `path`'s diff from `old` to `new`, no text for a side it isn't on.
pub(crate) fn diff(path: &str, old: &str, new: &str) -> FileDiff {
    let (old, new) = [old, new]
        .map(|text| Text::new(text.as_bytes().to_vec()))
        .into();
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

const SUM: [&str; 2] = [
    "pub fn sum(x: u32, y: u32) -> u32 {
    x + y
}

pub fn twice(x: u32) -> u32 {
    sum(x, x)
}
",
    "use std::fmt;

/// `None` past the largest.
pub fn checked_sum(x: u32, y: u32) -> Option<u32> {
    x.checked_add(y)
}

pub fn twice(x: u32) -> Option<u32> {
    checked_sum(x, x)
}
",
];

/// What a run says that read all of the change and wrote no pages.
const READ_IT: &str = "claude read the change · it wrote no parts to read it by";

/// [`Owners::of`], looking through every place.
fn owner(diff: &FileDiff, outline: &Outline, line: &Line) -> Option<usize> {
    let (side, at) = match line.kind {
        LineKind::Context => return None,
        LineKind::Removed => (Side::Old, line.old),
        LineKind::Added => (Side::New, line.new),
    };
    let rest = outline.items.len();
    let mut outside = outline.outside.iter();
    if outside.any(|place| place.side == side && place.lines.contains(&at)) {
        return Some(rest);
    }
    let on = |side| {
        let items = outline.items.iter().map(|item| &item.place).enumerate();
        items.filter(move |(_, place)| place.side == side)
    };
    let around = |side, at| {
        on(side)
            .filter(|(_, place)| place.lines.contains(&at))
            .min_by_key(|(_, place)| place.lines.len())
            .map(|(i, _)| i)
    };
    let below = |side, at| {
        on(side)
            .filter(|(_, place)| place.lines.start > at)
            .map(|(i, place)| (place.lines.start, i))
            .min()
    };
    let is_comment = |line| diff.old.line(line).starts_with(b"//");
    let was = || {
        around(Side::Old, at).or_else(|| {
            let (start, i) = below(Side::Old, at)?;
            (at..start).all(is_comment).then_some(i)
        })
    };
    let now = || around(Side::New, line.new).or_else(|| Some(below(Side::New, line.new)?.1));
    let owner = if side == Side::Old {
        was().or_else(now)
    } else {
        now()
    };
    Some(owner.unwrap_or(rest))
}

proptest! {
    /// A changed line is the change's whose definition it's in, the
    /// innermost, or right above.
    #[test]
    fn a_line_is_the_innermost_definitions(
        items in proptest::collection::vec((any::<bool>(), 0..20_usize, 1..12_usize), 0..12),
        outside in proptest::collection::vec((any::<bool>(), 0..20_usize, 1..4_usize), 0..4),
        comments in proptest::collection::vec(any::<bool>(), 20),
        lines in proptest::collection::vec((any::<bool>(), 0..20_usize, 0..20_usize), 1..30),
    ) {
        let place = |(old, start, len): (bool, usize, usize)| Place {
            side: if old { Side::Old } else { Side::New },
            lines: start..(start + len).min(20),
        };
        let text = |comments: &[bool]| -> String {
            (comments.iter()).map(|c| if *c { "// c\n" } else { "code\n" }).collect()
        };
        let an_item = diff("a.rs", "", "fn f() {}\n");
        let diff = diff("a.rs", &text(&comments), &text(&[false; 20]));
        let mut outline = Outline::of(&an_item, crate::grammars()).expect("outlines");
        let an_item = outline.items[0].clone();
        outline.items = (items.into_iter())
            .map(|at| {
                let mut item = an_item.clone();
                item.place = place(at);
                item
            })
            .collect();
        outline.outside = outside.into_iter().map(place).collect();
        let count = outline.items.len();
        let entries: Vec<Entry> = (0..count)
            .map(|i| Entry { what: What::Item(i), ..entry("a.rs") })
            .chain([Entry { what: What::Outside, ..entry("a.rs") }])
            .collect();
        let whats: Vec<_> = entries.iter().map(|entry| entry.what).collect();
        let owners = Owners::new(&diff, Some(&outline), &whats);
        for (removed, old, new) in lines {
            let kind = if removed { LineKind::Removed } else { LineKind::Added };
            let line = Line {
                kind,
                old,
                new,
                emphasis: Vec::new(),
                unchanged: Unchanged::No,
                block_start: false,
                paired: false,
            };
            prop_assert_eq!(owners.of(&line), owner(&diff, &outline, &line));
        }
    }
}

/// Each change's lines are those it's held by, the old version of an edited
/// one with the new: a definition renamed as it's edited is a removed one
/// and a new one, and has the edited lines in both.
#[test]
fn a_changes_lines_have_both_versions_of_its_edits() {
    let diff = diff("src/sum.rs", SUM[0], SUM[1]);
    let outline = Outline::of(&diff, crate::grammars()).expect("outlines");
    let entries = entries(&diff, &outline);
    let lines = lines_of(&diff, &outline, &entries);
    let on = |name: &str| {
        let at = (entries.iter()).position(|entry| match entry.what {
            What::Item(item) => *outline.items[item].id.name == *name,
            What::Outside | What::File => name.is_empty(),
        });
        lines[at.expect(name)].as_ref().expect("not the whole file")
    };
    let [gone, new] = ["sum", "checked_sum"].map(on);
    for (side, line) in [(Side::Old, 0), (Side::New, 3)] {
        assert!(gone.contains(side, line) && new.contains(side, line));
    }
    assert!(!gone.contains(Side::New, 2), "its comment is the new one's");
    assert!(on("").contains(Side::New, 0));

    let readme = self::diff("README.md", "Sums wrap.\n", "Sums don't wrap.\n");
    let outline = Outline::of(&readme, crate::grammars()).expect("outlines");
    let entries = super::entries(&readme, &outline);
    assert_eq!(*lines_of(&readme, &outline, &entries), [None]);
}

fn entry(path: &str) -> Entry {
    unread(path.into())
}

/// A walkthrough of `path`, to keep.
fn of_file(path: &str) -> Walkthrough {
    Walkthrough {
        agent: "claude".to_owned(),
        at: "2026-11-17T10:00:00Z".to_owned(),
        ..Walkthrough::dealt([entry(path)].iter(), 1)
    }
}

/// What's kept of a diff comes back as it was, beside what other dffys
/// keep, the last 20 of them.
#[test]
fn results_are_kept_by_diff() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("dffy/walkthrough.json");
    assert_eq!(read_kept(&file, "branch main"), Ok(None));
    let (main, other) = (of_file("a.rs"), of_file("b.rs"));
    kept::put(&file, "branch main", &main).expect("kept");
    assert_eq!(read_kept(&file, "branch main"), Ok(Some(main.clone())));
    assert_eq!(read_kept(&file, "review github 7"), Ok(None));
    kept::put(&file, "review github 7", &other).expect("kept");
    kept::put(&file, "branch main", &main).expect("kept again");
    for i in 0..19 {
        kept::put(&file, &format!("range {i}"), &other).expect("kept");
    }
    assert_eq!(read_kept(&file, "branch main"), Ok(Some(main)));
    let oldest = read_kept(&file, "review github 7");
    assert_eq!(oldest, Ok(None), "the oldest");
}

/// All the pieces of a change count as one of the changes kept, and go
/// together, the oldest change first. What keeping another would let go is
/// known before.
#[test]
fn a_changes_pieces_are_kept_as_one() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("dffy/walkthrough.json");
    let keep = |key: &str, change: Option<&str>| {
        kept::put_in(&file, (key, change), &of_file("a.rs")).expect("kept");
    };
    keep("range old", None);
    for i in 0..4 {
        keep(&format!("range piece {i}"), Some("range a..b"));
    }
    for i in 0..18 {
        keep(&format!("range {i}"), None);
    }
    // Twenty changes: the four pieces are one.
    let there = |key: &str| read_kept(&file, key).expect("reads").is_some();
    assert!(there("range old") && (0..4).all(|i| there(&format!("range piece {i}"))));
    let dropping = kept::dropping(&file, "range new").expect("reads");
    let keys: Vec<&str> = dropping
        .iter()
        .filter_map(|r| r.get("key")?.as_str())
        .collect();
    assert_eq!(keys, ["range old"]);
    assert!(
        kept::dropping(&file, "range a..b")
            .expect("reads")
            .is_empty(),
        "kept already"
    );
    keep("range new", None);
    assert!(!there("range old"), "the oldest change");
    assert!((0..4).all(|i| there(&format!("range piece {i}"))));
    let dropping = kept::dropping(&file, "range newer").expect("reads");
    assert_eq!(dropping.len(), 4, "all of a change's pieces");
    keep("range newer", None);
    assert!((0..4).all(|i| !there(&format!("range piece {i}"))));
}

/// The pieces read of a change are its own: another change's pieces over
/// the same files aren't.
#[test]
fn a_changes_pieces_read_are_its_own() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("summaries.json");
    let result = |key: &str, change: Option<&str>| {
        let change = change.map_or_else(String::new, |of| format!(r#""change":"{of}","#));
        format!(r#"{{"key":"{key}",{change}"files":[{{"path":"src/sum.rs","hash":"00"}}]}}"#)
    };
    let results = [
        result("branch b piece 1", Some("branch b")),
        result("branch a piece 2", Some("branch a")),
        result("branch a", None),
    ];
    let text = format!(
        r#"{{"version":{},"results":[{}]}}"#,
        crate::listed::VERSION,
        results.join(",")
    );
    fs::write(&file, text).expect("write");
    let read = kept::pieces_of(&file, "branch a").expect("reads");
    let paths = vec!["src/sum.rs".to_owned()];
    assert_eq!(read, [("branch a piece 2".to_owned(), paths)]);
}

/// A file that isn't one of these, or can't be read, may hold answers that
/// were paid for: it's said, and nothing is written over it.
#[test]
fn a_file_that_cant_be_read_is_left_as_it_is() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("walkthrough.json");
    for (text, why) in [
        ("{\"version\":1,\"results\":[", "unexpected end at byte 24"),
        ("", "unexpected end at byte 0"),
        (
            "{\"version\":2,\"results\":[]}",
            "version 2; this dffy reads version 1",
        ),
        ("{\"results\":[]}", "no version"),
        ("[1]", "no version"),
        ("{\"version\":1,\"results\":{}}", "no list"),
    ] {
        fs::write(&file, text).expect("write");
        let path = file.display();
        let why = format!("walkthrough.json can't be read ({why}): fix or move {path}");
        let read = read_kept(&file, "branch main");
        assert_eq!(read, Err(why.clone()));
        let put = kept::put(&file, "branch main", &of_file("a.rs"));
        assert_eq!(put, Err(why));
        assert_eq!(fs::read_to_string(&file).expect("reads"), text);
    }
    let half = "{\"version\":1,\"results\":[{\"key\":\"branch main\"}]}";
    fs::write(&file, half).expect("write");
    let read = || read_kept(&file, "branch main");
    assert!(read().is_err(), "not whole");
    fs::remove_file(&file).expect("removed");
    fs::create_dir(&file).expect("mkdir");
    assert!(read().is_err(), "not a file");
    assert!(kept::put(&file, "branch main", &of_file("a.rs")).is_err());
}

/// What's written can be read back: the oldest go until it can, and one
/// that can't be alone isn't.
#[test]
fn whats_kept_can_be_read_back() {
    let results: Vec<Value> = (0..30)
        .map(|i| kept::object(vec![("key", kept::string(&format!("r{i}")))]))
        .collect();
    let most = |most: usize| {
        move |out: &str| match out.matches("\"r").count() {
            // Of `results`.
            n if n - 1 > most => Err("too many values".to_owned()),
            _ => Ok(()),
        }
    };
    let kept = |out: &str| -> Vec<bool> {
        (0..30)
            .map(|i| out.contains(&format!("\"r{i}\"")))
            .collect()
    };
    let out = kept::document(&results, most(100)).expect("fits");
    assert_eq!(kept(&out), (0..30).map(|i| i >= 10).collect::<Vec<_>>());
    let out = kept::document(&results, most(3)).expect("fits");
    assert_eq!(kept(&out), (0..30).map(|i| i >= 27).collect::<Vec<_>>());
    assert!(kept::document(&results, most(0)).is_err());
}

/// Dffys writing at once each keep their own.
#[test]
fn two_writers_lose_nothing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("walkthrough.json");
    std::thread::scope(|scope| {
        for i in 0..8 {
            let file = &file;
            scope.spawn(move || kept::put(file, &format!("range {i}"), &of_file("a.rs")));
        }
    });
    for i in 0..8 {
        let kept = read_kept(&file, &format!("range {i}")).expect("reads");
        assert!(kept.is_some(), "{i}");
    }
}

fn read_kept(file: &Path, key: &str) -> Result<Option<Walkthrough>, String> {
    Ok(kept::read_as(file, key)?.map(|(kept, _)| kept))
}

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args([
            "-c",
            "init.defaultBranch=main",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(dir)
        .output()
        .expect("git runs");
    assert!(out.status.success(), "{args:?}: {out:?}");
}

fn revisions(revs: &[&str]) -> Revisions {
    Revisions {
        revs: revs.iter().map(|r| (*r).to_owned()).collect(),
        ..Revisions::default()
    }
}

/// A repository whose one commit has `src/sum.rs` as it was, and whose
/// working tree as it is.
struct Fixture(tempfile::TempDir);

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        git(dir.path(), &["init", "-q"]);
        fs::create_dir(dir.path().join("src")).expect("mkdir");
        let fixture = Self(dir);
        fixture.write(SUM[0]);
        git(fixture.0.path(), &["add", "."]);
        git(fixture.0.path(), &["commit", "-qm", "feat: sums"]);
        fixture.write(SUM[1]);
        fixture
    }

    fn write(&self, text: &str) {
        fs::write(self.0.path().join("src/sum.rs"), text).expect("write");
    }

    fn repo(&self) -> Repo {
        Repo::discover(self.0.path()).expect("a repository")
    }

    fn subject(&self) -> Subject {
        self.subject_of(&Revisions::default(), &Reviewing::default())
    }

    fn subject_of(&self, revisions: &Revisions, reviewing: &Reviewing) -> Subject {
        let repo = self.repo();
        let spec = repo.resolve_revisions(revisions).expect("resolves");
        let listing = Listing {
            revisions,
            snapshots: spec.snapshots(false),
            paths: &[],
        };
        let state = self.0.path().join(".git/state");
        Subject::new(&repo, &listing, reviewing, Some(&state))
    }

    /// The key of the diff of `revs`.
    fn key(&self, revs: &[&str]) -> String {
        self.subject_of(&revisions(revs), &Reviewing::default()).key
    }

    /// What's uncommitted.
    fn diff(&self) -> Diff {
        let revisions = Revisions::default();
        let mut changes = Vec::new();
        let repo = self.repo();
        let spec = repo.resolve_revisions(&revisions).expect("resolves");
        dffy_core::git::ChangeSet::new(repo, spec, revisions.clone(), &[], false)
            .enumerate(|change| {
                changes.push(change);
                std::ops::ControlFlow::Continue(())
            })
            .expect("lists");
        Diff {
            changes,
            options: Options::default(),
            revisions,
            reverse: false,
        }
    }

    /// The comments of the working tree's changes.
    fn comments(&self) -> Comments {
        let path = super::super::local_file(&self.repo()).expect("a file");
        let mut comments = Comments::new(
            path.expect("in a repository"),
            None,
            false,
            Some("main".to_owned()),
        );
        comments.reload().expect("reads");
        comments
    }

    /// What the working tree's diff changes, as a viewer has it.
    fn entries(&self) -> Vec<Entry> {
        self.entries_within(Duration::MAX)
    }

    /// [`Fixture::entries`], each file's definitions read with `budget`
    /// for each side and for comparing them.
    fn entries_within(&self, budget: Duration) -> Vec<Entry> {
        let diff = self.diff();
        (diff.changes.into_iter())
            .flat_map(|change| {
                let read = self.repo().file_diff(change, &diff.options).expect("reads");
                let outline =
                    Outline::within(&read, crate::grammars(), budget, budget).expect("outlines");
                entries(&read, &outline)
            })
            .collect()
    }
}

fn claude() -> Said {
    Said::Asking(Agent {
        name: "claude".to_owned(),
        default: true,
        mark: Some("read-only".to_owned()),
        still: None,
        with: None,
    })
}

/// What comes of run `id`, of one share, being answered `text` by both of
/// its reads.
fn taken(grouping: &mut Grouping, id: u64, text: &str) -> Vec<Effect> {
    let (mut taking, effects) = grouping.said(id, answered(text));
    assert_eq!(effects, [Effect::Redraw]);
    if taking.is_none() {
        let (said, effects) = grouping.said(twin(id), answered(text));
        assert_eq!(effects, [Effect::Redraw]);
        taking = said;
    }
    let taken = taking.expect("an answer").take();
    grouping.taken(id, taken)
}

/// The ask of the second read of what ask `id` reads.
fn twin(id: u64) -> u64 {
    id + (1 << 32)
}

/// Ask `id` and its [`twin`] are both said `said`: what the last of them
/// gives.
fn both_said(
    grouping: &mut Grouping,
    id: u64,
    said: impl Fn() -> Said,
) -> (Option<Taking>, Vec<Effect>) {
    let (taking, effects) = grouping.said(id, said());
    if taking.is_some() {
        return (taking, effects);
    }
    grouping.said(twin(id), said())
}

fn answered(text: &str) -> Said {
    Said::Answered(Ok(Answer {
        text: text.to_owned(),
        suggestion: None,
    }))
}

/// One run at a time; a stopped one tells the plugin, or its reading, and
/// says nothing after, its answer included.
#[test]
fn a_stopped_run_leaves_nothing() {
    let f = Fixture::new();
    let mut grouping = Grouping::default();
    let start = |grouping: &mut Grouping, id| grouping.summarize(id, f.subject(), None);
    let reading = start(&mut grouping, 1).unwrap_or_else(|e| panic!("{e:?}"));
    let doing = State::Asking("reading the changes…".to_owned());
    assert_eq!(grouping.summary_state(), doing);
    let already = Effect::Say("the agent is reading a change already".to_owned());
    assert_eq!(start(&mut grouping, 2).err(), Some(vec![already]));
    assert_eq!(
        grouping.stop().1,
        [
            Effect::Say("stopped reading the changes".to_owned()),
            Effect::Redraw
        ]
    );
    let prepared = reading.prepare(&f.repo(), f.diff());
    assert_eq!(prepared.as_ref().err().map(String::as_str), Some("stopped"));
    let (ask, effects) = grouping.ask(1, prepared);
    assert!(ask.is_none() && effects.is_empty());

    f.summarize(&mut grouping, 3);
    grouping.said(3, claude());
    assert_eq!(grouping.work().as_deref(), Some("Asking claude"));
    assert_eq!(
        grouping.stop().1,
        [
            Effect::StopAgents(vec![3, twin(3)]),
            Effect::Say("stopped asking claude".to_owned()),
            Effect::Redraw
        ]
    );
    let (taking, effects) = grouping.said(3, answered(summary::SUMMARY));
    assert!(taking.is_none() && effects.is_empty());
    assert_eq!(grouping.summary_state(), State::Idle);
    assert!(!grouping.busy());
    assert_eq!(grouping.stop().1, [], "none runs");
}

/// A run that fails says why, and leaves the summary from before it.
#[test]
fn a_failed_run_says_why_and_keeps_what_there_was() {
    let f = Fixture::new();
    let mut grouping = Grouping::default();
    f.summarize(&mut grouping, 1);
    taken(&mut grouping, 1, summary::SUMMARY);
    f.write(&SUM[1].replace("checked_sum(x, x)", "checked_sum(x, x + 0)"));
    let failed = || Said::Answered(Err("claude failed: overloaded".to_owned()));
    for (said, why) in [
        (&failed as &dyn Fn() -> Said, "claude failed: overloaded"),
        (
            &|| Said::NotInstalled,
            "dffy-agent isn't installed (see docs/plugins.md)",
        ),
    ] {
        f.summarize(&mut grouping, 2);
        grouping.said(2, claude());
        let (taking, effects) = grouping.said(2, said());
        assert!(taking.is_none());
        let effects = match &effects[..] {
            [Effect::Redraw] => grouping.said(twin(2), said()).1,
            _ => effects,
        };
        assert_eq!(effects, [Effect::Fail(why.to_owned()), Effect::Redraw]);
        assert_eq!(grouping.summary_state(), State::Failed(why));
        assert!(grouping.summary().is_some(), "the first run's");
        assert!(!grouping.busy());
    }
}

/// A run that's stopped ends, with every thread of it: before it reads,
/// while it does and after.
#[test]
fn a_run_ends_whenever_its_stopped() {
    let f = Fixture::new();
    for i in 0..20 {
        let path = format!("src/f{i}.rs");
        fs::write(f.0.path().join(&path), format!("fn f{i}() {{}}\n")).expect("write");
    }
    git(f.0.path(), &["add", "-N", "src"]);
    for step in 0..40 {
        let mut grouping = Grouping::default();
        let reading =
            (grouping.summarize(1, f.subject(), None)).unwrap_or_else(|e| panic!("{e:?}"));
        if step == 0 {
            grouping.stop();
        }
        let (ended, end) = std::sync::mpsc::channel();
        let (repo, mut diff) = (f.repo(), f.diff());
        if step % 2 == 0 {
            // Fewer than the threads that read them.
            diff.changes.truncate(1);
        }
        std::thread::spawn(move || {
            let prepared = reading.prepare(&repo, diff).map(drop);
            ended.send(prepared).ok();
        });
        std::thread::sleep(Duration::from_micros(500 * step));
        grouping.stop();
        let end = end.recv_timeout(Duration::from_secs(20));
        let end = end.unwrap_or_else(|e| panic!("at step {step}: {e}"));
        let stopped = Err("stopped".to_owned());
        assert!(end == stopped || step > 0 && end.is_ok(), "{end:?}");
    }
}

/// A range's prompt has its commits' messages, the working tree's none.
#[test]
fn a_ranges_prompt_has_its_commit_messages() {
    let f = Fixture::new();
    git(
        f.0.path(),
        &["commit", "-qam", "fix: check sums\n\nThey wrapped."],
    );
    let prepared = |revs: &[&str]| {
        let mut diff = f.diff();
        diff.changes = vec![FileChange {
            path: "src/sum.rs".into(),
            status: Status::Deleted,
            old: None,
            new: None,
            staging: None,
        }];
        diff.revisions.revs = revs.iter().map(|r| (*r).to_owned()).collect();
        let reading = Grouping::default()
            .summarize(1, f.subject(), None)
            .unwrap_or_else(|e| panic!("{e:?}"));
        let prepared = reading.prepare(&f.repo(), diff);
        prepared.unwrap_or_else(|e| panic!("{e}")).prompts.concat()[0].clone()
    };
    for revs in [
        &["HEAD~1..HEAD"][..],
        &["HEAD~1...HEAD"],
        &["HEAD~1", "HEAD"],
        &["HEAD^!"],
        &["HEAD~1"],
    ] {
        let prompt = prepared(revs);
        assert!(
            prompt.contains("  fix: check sums\n\n  They wrapped.\n"),
            "{revs:?}: {prompt}"
        );
        assert!(!prompt.contains("feat: sums"), "{revs:?}: {prompt}");
    }
    let none = prepared(&[]);
    assert!(!none.contains("commits' messages"), "{none}");
}

/// A review is one diff whatever its commits, and so is what a branch has
/// uncommitted. What's typed is named by the commits it comes to, which
/// move, so that a later one isn't taken for it.
#[test]
fn a_diff_is_named_by_what_it_is() {
    let f = Fixture::new();
    assert_eq!(f.key(&[]), "branch main");
    let commit = || {
        let message = f.key(&["HEAD"]);
        f.write(&format!("{}// {message}\n", SUM[1]));
        git(f.0.path(), &["commit", "-qam", "more"]);
    };
    commit();
    let typed = [
        &["HEAD^!"][..],
        &["HEAD~1..HEAD"],
        &["HEAD~1", "HEAD"],
        &["HEAD"],
        &["HEAD~1"],
    ];
    let before = typed.map(|revs| f.key(revs));
    assert_eq!(before[0], before[1], "the same two commits");
    assert_eq!(before[1], before[2]);
    let [old, new] = ["HEAD~1", "HEAD"].map(|rev| {
        let tree = f.repo().resolve(&[rev], false, false).expect("resolves");
        match tree.snapshots(false) {
            Some([Snapshot::Tree(tree), _]) => tree,
            other => panic!("{other:?}"),
        }
    });
    assert_eq!(before[0], format!("range {old}..{new}"));
    assert_eq!(before[4], format!("branch main {old}"));
    commit();
    for (revs, before) in typed.iter().zip(before) {
        assert_ne!(f.key(revs), before, "{revs:?}");
    }
    assert_eq!(f.key(&[]), "branch main", "its commits are its own");

    let checkpoint = |which| {
        let since = Revisions {
            since_checkpoint: Some(which),
            ..Revisions::default()
        };
        f.subject_of(&since, &Reviewing::default()).key
    };
    f.write(SUM[0]);
    f.repo().take_checkpoint().expect("taken");
    let first = checkpoint(WhichCheckpoint::Latest);
    f.write(SUM[1]);
    f.repo().take_checkpoint().expect("taken");
    assert_eq!(checkpoint(WhichCheckpoint::Number(1)), first);
    assert_ne!(checkpoint(WhichCheckpoint::Latest), first);

    // By what's on each side, and the paths.
    let listing = |snapshots, paths: &[BString], staged| {
        let revisions = Revisions {
            staged,
            ..Revisions::default()
        };
        let listing = Listing {
            revisions: &revisions,
            snapshots: Some(snapshots),
            paths,
        };
        key(&listing, None, || "branch x".to_owned())
    };
    let (tree, worktree) = (Snapshot::Tree(old), Snapshot::Worktree);
    assert_eq!(listing([tree, worktree], &[], false), "branch x");
    assert_eq!(listing([worktree, tree], &[], false), "branch x -R");
    let staged = listing([tree, Snapshot::Index], &[], true);
    assert_eq!(staged, "branch x --staged");
    let paths = ["src".into(), "a b".into()];
    assert_eq!(
        listing([tree, worktree], &paths, false),
        "branch x -- \"src\" \"a b\""
    );
}

/// Two worktrees whose HEAD is detached, at the same commit, have changes
/// of their own.
#[test]
fn a_detached_head_is_its_worktrees() {
    let f = Fixture::new();
    git(f.0.path(), &["checkout", "-q", "--detach"]);
    let main = f.key(&[]);
    assert_eq!(f.key(&[]), main);
    let other = tempfile::tempdir().expect("tempdir");
    let at = other.path().join("w").to_string_lossy().into_owned();
    git(f.0.path(), &["worktree", "add", "-q", "--detach", &at]);
    let repo = Repo::discover(Path::new(&at)).expect("a repository");
    let listing = Listing {
        revisions: &Revisions::default(),
        snapshots: None,
        paths: &[],
    };
    let there = Subject::new(&repo, &listing, &Reviewing::default(), None).key;
    assert!(there.starts_with("detached "), "{there}");
    assert_ne!(there, main);
}

/// On a review, what changed since your last one is a diff of its own, so
/// reading it leaves what was said of the whole review.
#[test]
fn since_the_last_review_is_a_diff_of_its_own() {
    let f = Fixture::new();
    let mut reviewing = Reviewing::default();
    let session = crate::plugin::review::Session {
        id: "7".to_owned(),
        label: None,
        title: None,
        url: None,
        base: "a".repeat(40),
        head: "b".repeat(40),
        last_reviewed_head: Some("c".repeat(40)),
        state: None,
        labels: Vec::new(),
        comments: f.0.path().join("7.json"),
        checkout: None,
        yours: false,
    };
    let key = |reviewing: &Reviewing| f.subject_of(&Revisions::default(), reviewing).key;
    let now = Instant::now();
    reviewing.start(("github".to_owned(), session), None, now);
    assert_eq!(key(&reviewing), "review github 7");
    reviewing.toggle_since();
    assert_eq!(key(&reviewing), "review github 7 --since-last-review");
}

/// The whole file is the change when none of its definitions is, and a
/// type isn't one for its members' changes alone.
#[test]
fn a_files_changes_are_its_entries() {
    let ids = |path: &str, old: &str, new: &str| -> Vec<String> {
        let diff = diff(path, old, new);
        let outline = Outline::of(&diff, crate::grammars()).expect("outlines");
        (entries(&diff, &outline).into_iter())
            .map(|entry| entry.id)
            .collect()
    };
    assert_eq!(ids("a.txt", "a\n", "b\n"), ["file"]);
    assert_eq!(ids("a.rs", "use a;\n", "use b;\n"), ["file"]);
    assert_eq!(
        ids(
            "a.rs",
            "impl A {\n    fn a() {\n        1;\n    }\n}\n",
            "impl A {\n    fn a() {\n        2;\n    }\n}\n"
        ),
        ["method:A:a"]
    );
    let hash = |new: &str| {
        let diff = diff("a.txt", "a\n", new);
        let outline = Outline::of(&diff, crate::grammars()).expect("outlines");
        entries(&diff, &outline)[0].hash
    };
    assert_eq!(hash("b\n"), hash("b\n"));
    assert_ne!(hash("b\n"), hash("c\n"));
}

/// Whitespace is part of a change: in Python it's what the code does.
#[test]
fn an_indented_line_is_another_change() {
    let entry = |new: &str| {
        let diff = diff("a.py", "def f(a):\n    pass\n", new);
        let outline = Outline::of(&diff, crate::grammars()).expect("outlines");
        let [entry] = entries(&diff, &outline).try_into().expect("one");
        entry
    };
    let loose = entry("def f(a):\n    if a:\n        g()\n    h()\n");
    let under = entry("def f(a):\n    if a:\n        g()\n        h()\n");
    assert!(loose.is(&under));
    assert_ne!(loose.hash, under.hash);
}
