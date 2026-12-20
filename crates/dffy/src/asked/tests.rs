use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, UNIX_EPOCH};

use dffy_core::git::WhichCheckpoint;

use super::*;
use crate::plugin::json;
use crate::review::prompt::{Kept, handoff, open_handoff};

/// `seconds` into these tests' days.
fn at(seconds: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_790_000_000 + seconds)
}

const DAY: u64 = 24 * 60 * 60;

/// A repository without commits, in which a user prompts an agent.
struct Fixture {
    dir: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let f = Self { dir };
        std::fs::create_dir(f.root()).expect("mkdir");
        f.git(0, &["init", "-q", "-b", "main"]);
        f
    }

    fn root(&self) -> PathBuf {
        self.dir.path().join("repo")
    }

    fn repo(&self) -> Repo {
        Repo::discover(&self.root()).expect("repo")
    }

    fn file(&self) -> PathBuf {
        self.root().join(".git/dffy/asked.json")
    }

    fn git(&self, seconds: u64, args: &[&str]) {
        let time = at(seconds).duration_since(UNIX_EPOCH).expect("after 1970");
        let date = format!("@{} +0000", time.as_secs());
        let out = Command::new("git")
            .current_dir(self.root())
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .envs(["GIT_AUTHOR_NAME", "GIT_COMMITTER_NAME"].map(|name| (name, "t")))
            .envs(["GIT_AUTHOR_EMAIL", "GIT_COMMITTER_EMAIL"].map(|name| (name, "t@t")))
            .envs(["GIT_AUTHOR_DATE", "GIT_COMMITTER_DATE"].map(|name| (name, &date)))
            .output()
            .expect("git runs");
        assert!(out.status.success(), "git {args:?}: {out:?}");
    }

    /// Commits a file of its own.
    fn commit(&self, seconds: u64) {
        std::fs::write(self.root().join(seconds.to_string()), "x\n").expect("write");
        self.git(seconds, &["add", "-A"]);
        self.git(seconds, &["commit", "-q", "-m", "a commit"]);
    }

    fn say(&self, seconds: u64, text: &str) {
        say_in(&self.root(), at(seconds), text);
    }

    fn asked_at(&self, seconds: u64, revisions: &Revisions) -> Asked {
        let diff = Diff {
            revisions,
            review: None,
        };
        Asked::read_at(&self.repo(), diff, true, at(seconds)).expect("reads")
    }

    /// What was asked for `dffy <revs>`.
    fn asked(&self, revs: &[&str]) -> Asked {
        self.asked_at(1000, &revisions(revs))
    }

    fn said(&self, revs: &[&str]) -> Vec<String> {
        texts(&self.asked(revs))
    }

    fn write(&self, seconds: u64, revs: &[&str], review: Option<&str>, text: &str) {
        let revisions = revisions(revs);
        let diff = Diff {
            revisions: &revisions,
            review,
        };
        Asked::write_at(&self.repo(), diff, text, at(seconds)).expect("writes");
    }
}

/// Has a prompt kept for the repository at `dir`, as the agent plugin does.
pub(crate) fn say_in(dir: &Path, now: SystemTime, text: &str) {
    let mut input = String::from("{\"prompt\":");
    json::string(&mut input, text);
    input.push('}');
    hear::keep_prompt(Some(dir), "claude", input.as_bytes(), now);
}

fn revisions(revs: &[&str]) -> Revisions {
    Revisions {
        revs: revs.iter().map(|&rev| rev.to_owned()).collect(),
        ..Revisions::default()
    }
}

fn texts(asked: &Asked) -> Vec<String> {
    asked.requests.iter().map(|r| r.text.clone()).collect()
}

fn prompts(texts: &[&str]) -> Asked {
    let requests = texts.iter().enumerate().map(|(i, text)| Request {
        text: (*text).to_owned(),
        at: format!("2026-12-10T10:{i:02}:00Z"),
        by: By::Prompt("claude".to_owned()),
    });
    Asked {
        requests: requests.collect(),
        no_prompts: None,
    }
}

#[test]
fn uncommitted_changes_are_about_what_was_asked_since_the_commit() {
    let f = Fixture::new();
    f.say(0, "start it");
    assert_eq!(f.said(&[]), ["start it"], "before the first commit");
    f.commit(10);
    assert_eq!(f.asked(&[]).no_prompts, Some(Why::NoneKept));
    f.say(20, "add a flag");
    f.say(21, "and test it");
    assert_eq!(f.said(&[]), ["add a flag", "and test it"]);
    f.commit(30);
    // In the commit's own second.
    f.say(30, "now its docs");
    assert_eq!(f.said(&[]), ["now its docs"]);

    f.git(40, &["switch", "-q", "-c", "topic"]);
    assert_eq!(f.said(&[]), ["now its docs"], "a branch for it");
    let staged = Revisions {
        staged: true,
        ..Revisions::default()
    };
    assert_eq!(texts(&f.asked_at(1000, &staged)), ["now its docs"]);
}

#[test]
fn a_range_is_about_what_was_asked_between_its_commits() {
    let f = Fixture::new();
    f.commit(10);
    f.git(16, &["switch", "-q", "-c", "topic"]);
    f.say(20, "first");
    f.commit(30);
    f.say(40, "second");
    f.commit(50);
    f.say(60, "since");
    for revs in [&["main..HEAD"][..], &["main...topic"], &["main", "HEAD"]] {
        assert_eq!(f.said(revs), ["first", "second"], "{revs:?}");
    }
    assert_eq!(f.said(&["HEAD^!"]), ["second"]);
    assert_eq!(f.said(&["main"]), ["first", "second", "since"]);
    // What isn't checked out, and what's no commit.
    for revs in ["main..HEAD~1", "HEAD~1^!", "HEAD^{tree}", "nothing"] {
        let asked = f.asked(&[revs]);
        assert_eq!(texts(&asked), Vec::<String>::new(), "{revs}");
        assert_eq!(asked.no_prompts, Some(Why::Elsewhere), "{revs}");
    }
    f.git(70, &["switch", "-q", "--detach"]);
    assert_eq!(f.said(&["main..HEAD"]), ["first", "second"], "no branch");
    f.say(80, "detached");
    assert_eq!(f.said(&[]), ["since", "detached"]);
}

/// A branch made after the work began, or renamed, has what was asked before
/// that, by the commits it was asked at. What another branch went on to
/// commit is that one's.
#[test]
fn a_branch_by_another_name_keeps_what_was_asked() {
    let f = Fixture::new();
    f.commit(10);
    f.say(15, "on main");
    f.git(16, &["switch", "-q", "-c", "topic"]);
    f.commit(30);
    f.say(40, "second");
    f.commit(50);
    assert_eq!(f.said(&["main..HEAD"]), ["on main", "second"]);
    f.git(60, &["branch", "-m", "renamed"]);
    assert_eq!(f.said(&["main..HEAD"]), ["on main", "second"]);
    f.git(61, &["switch", "-q", "main"]);
    f.commit(70);
    f.git(71, &["switch", "-q", "renamed"]);
    assert_eq!(f.said(&["main...HEAD"]), ["second"]);
}

/// What's written by hand is kept whole, or not at all.
#[test]
fn what_is_written_by_hand_is_never_cut() {
    let f = Fixture::new();
    let revisions = revisions(&[]);
    let diff = Diff {
        revisions: &revisions,
        review: None,
    };
    let write = |text: &str| Asked::write_at(&f.repo(), diff, text, at(0));
    let long = format!("Add a flag.\n{}\nTest it.", "x".repeat(MAX_HAND - 21));
    assert_eq!(long.len(), MAX_HAND);
    assert_eq!(write(&format!("{long}\n")), Ok(()));
    assert_eq!(f.said(&[]), [long.as_str()]);
    let why = "it's 65 KB, and no more than 64 KB is kept";
    assert_eq!(write(&format!("{long}!")), Err(why.to_owned()));
    assert_eq!(f.said(&[]), [long.as_str()], "as it was");
}

/// What's too old goes from the disk without the prompts being asked for.
#[test]
fn what_is_too_old_is_deleted() {
    let f = Fixture::new();
    f.say(0, "start it");
    expire(&f.repo());
    let kept = std::fs::read_to_string(f.file()).expect("reads");
    assert!(!kept.contains("start it"), "{kept}");
    say_in(&f.root(), SystemTime::now(), "go on with it");
    expire(&f.repo());
    let kept = std::fs::read_to_string(f.file()).expect("reads");
    assert!(kept.contains("go on with it"), "{kept}");
}

/// The commits are others after it, so what was asked for the old ones isn't
/// shown for work that may not be its.
#[test]
fn a_rebase_leaves_out_what_was_asked_before_it() {
    let f = Fixture::new();
    f.commit(10);
    f.git(11, &["switch", "-q", "-c", "topic"]);
    f.say(20, "first");
    f.commit(30);
    f.say(40, "second");
    f.git(50, &["switch", "-q", "main"]);
    f.commit(60);
    f.git(70, &["switch", "-q", "topic"]);
    f.git(70, &["rebase", "-q", "main"]);
    assert_eq!(f.said(&[]), Vec::<String>::new());
    assert_eq!(f.said(&["main..HEAD"]), Vec::<String>::new());
    f.say(80, "third");
    assert_eq!(f.said(&[]), ["third"]);
}

#[test]
fn a_checkpoint_is_about_what_was_asked_after_it() {
    let f = Fixture::new();
    f.commit(10);
    let taken = f.repo().take_checkpoint().expect("checkpoint");
    let taken = UNIX_EPOCH + Duration::from_secs(taken.time.try_into().expect("after 1970"));
    say_in(&f.root(), taken - Duration::from_secs(1), "before");
    say_in(&f.root(), taken, "as it was taken");
    say_in(&f.root(), taken + Duration::from_secs(5), "after");
    let since = Revisions {
        since_checkpoint: Some(WhichCheckpoint::Latest),
        ..Revisions::default()
    };
    let diff = Diff {
        revisions: &since,
        review: None,
    };
    let asked = Asked::read_at(&f.repo(), diff, true, taken).expect("reads");
    assert_eq!(texts(&asked), ["as it was taken", "after"]);
}

/// A worktree's prompts are its own.
#[test]
fn each_worktree_keeps_its_own() {
    let f = Fixture::new();
    f.commit(10);
    let linked = f.dir.path().join("linked");
    let path = linked.to_str().expect("utf-8");
    f.git(20, &["worktree", "add", "-q", path]);
    f.say(30, "here");
    say_in(&linked, at(30), "there");
    assert_eq!(f.said(&[]), ["here"]);
    let revisions = Revisions::default();
    let diff = Diff {
        revisions: &revisions,
        review: None,
    };
    let repo = Repo::discover(&linked).expect("repo");
    let asked = Asked::read_at(&repo, diff, true, at(40)).expect("reads");
    assert_eq!(texts(&asked), ["there"]);
}

#[test]
fn what_is_written_by_hand_stands_for_the_prompts_before_it() {
    let f = Fixture::new();
    f.commit(10);
    f.say(20, "add a flga");
    f.write(30, &[], None, "Add a flag.\n");
    f.say(40, "and test it");
    let asked = f.asked(&[]);
    assert_eq!(texts(&asked), ["Add a flag.", "and test it"]);
    assert_eq!(asked.to_edit(), "Add a flag.\n\nand test it");
    f.write(50, &[], None, "Add a flag, tested.");
    assert_eq!(f.said(&[]), ["Add a flag, tested."]);
    let diff = Diff {
        revisions: &Revisions::default(),
        review: None,
    };
    let off = Asked::read_at(&f.repo(), diff, false, at(60)).expect("reads");
    assert_eq!(texts(&off), ["Add a flag, tested."], "it's no prompt");
    assert_eq!(off.no_prompts.map(Why::words), Some("keep-prompts is off"));
    f.write(60, &[], None, " ");
    assert_eq!(f.said(&[]), ["add a flga", "and test it"], "taken back");

    f.write(70, &[], None, "Add a flag.");
    f.commit(80);
    assert_eq!(f.said(&[]), Vec::<String>::new(), "it's committed");
    f.write(90, &["main"], Some("github 7"), "Review it.");
    let revisions = revisions(&["HEAD~1...HEAD"]);
    let diff = Diff {
        revisions: &revisions,
        review: Some("github 7"),
    };
    let asked = Asked::read_at(&f.repo(), diff, true, at(100)).expect("reads");
    assert_eq!(texts(&asked), ["Review it."], "of a review's other commits");
}

/// Through what a frontend calls.
#[test]
fn a_frontend_reads_and_writes_what_was_asked() {
    let f = Fixture::new();
    let diff = Diff {
        revisions: &Revisions::default(),
        review: None,
    };
    say_in(&f.root(), SystemTime::now(), "start it");
    let read = |prompts| Asked::read(&f.repo(), diff, prompts).expect("reads");
    assert_eq!(texts(&read(true)), ["start it"]);
    assert_eq!(texts(&read(false)), Vec::<String>::new());
    Asked::write(&f.repo(), diff, "Start it.").expect("writes");
    assert_eq!(texts(&read(false)), ["Start it."]);
}

/// What says nothing of what's wanted isn't kept, and neither is what the
/// user didn't type.
#[test]
fn a_prompt_is_what_the_user_asked_for() {
    fn kept(text: &str) -> Option<String> {
        hear::request(text)
    }
    for text in [
        "",
        " \n\t\n",
        "/model",
        "/my-plugin:deploy staging\nnow",
        "[Image #1]",
        "[Image #1] [Image #2]\n",
        "[Image: source: /tmp/x.png]",
        "<pasted_content id=\"1\">\n</pasted_content id=\"1\">",
        "<task-notification>\n<status>done</status>\n</task-notification>",
        &handoff("9f3c2a71b04e5d18", Kept::Local),
        &open_handoff(Kept::File(Path::new("/x.json"))),
    ] {
        assert_eq!(kept(text), None, "{text:?}");
    }
    for (text, asked) in [
        ("  fix it \r\n\r\n", "fix it"),
        ("/etc/hosts is wrong", "/etc/hosts is wrong"),
        ("make it look like [Image #1]", "make it look like"),
        ("the [Image size] table", "the [Image size] table"),
        ("[Image #", "[Image #"),
        ("<my-button> is too small", "<my-button> is too small"),
        ("<b>bold</b> is lost", "<b>bold</b> is lost"),
        (
            "why?\n<pasted_content id=\"a1\">\nerror: 7\n</pasted_content id=\"a1\">",
            "why?\nerror: 7",
        ),
        ("yes", "yes"),
    ] {
        assert_eq!(kept(text).as_deref(), Some(asked), "{text:?}");
    }
    let long = format!("Fix this:\n{}\nin the parser", "é".repeat(MAX_TEXT));
    let kept = kept(&long).expect("kept");
    assert!(kept.len() <= MAX_TEXT, "{}", kept.len());
    assert!(kept.starts_with("Fix this:\né"), "{kept}");
    assert!(kept.contains("\n[… cut …]\n"), "{kept}");
    assert!(kept.ends_with("\nin the parser"), "{kept}");
}

#[test]
fn what_hooks_hand_over_is_read_and_anything_else_left() {
    let f = Fixture::new();
    let cwd = f.root();
    let cwd = cwd.to_str().expect("utf-8");
    let hear = |dir: Option<&Path>, input: &str| {
        let now = at(0);
        hear::keep_prompt(dir, "claude", input.as_bytes(), now).is_some()
    };
    for input in [
        "",
        "{",
        "\"fix it\"",
        "{}",
        "{\"prompt\":7}",
        "{\"prompt\":\"fix it\",\"cwd\":\"/nowhere\"}",
    ] {
        assert!(!hear(None, input), "{input}");
    }
    let given = |more: &str| format!("{{\"prompt\":\"fix it\"{more},\"cwd\":\"{cwd}\"}}");
    assert!(!hear(None, &given(",\"agent_id\":\"a1\"")), "a subagent's");
    let outside = f.dir.path();
    assert!(!hear(Some(outside), &given("")), "outside a repository");
    assert!(!f.file().exists());
    assert!(hear(None, &given("")));
    assert_eq!(f.said(&[]), ["fix it"]);
    assert!(hear(None, &given("")), "again, as on a schedule");
    assert_eq!(f.said(&[]), ["fix it"]);
}

#[test]
fn sessions_at_once_lose_nothing() {
    let f = Fixture::new();
    std::thread::scope(|scope| {
        for session in 0..4 {
            let root = f.root();
            scope.spawn(move || {
                for i in 0..10 {
                    say_in(&root, at(0), &format!("session {session} wants {i}"));
                }
            });
        }
    });
    assert_eq!(f.said(&[]).len(), 40);
    let mode = std::fs::metadata(f.file()).expect("kept").permissions();
    assert_eq!(mode.mode() & 0o777, 0o600, "for the user alone");
}

#[test]
fn it_is_kept_for_30_days_and_not_past_the_last_few() {
    let f = Fixture::new();
    f.say(0, "old");
    f.say(DAY, "yes");
    f.say(DAY + 1, "newer");
    let said = |seconds| texts(&f.asked_at(seconds, &Revisions::default()));
    assert_eq!(said(30 * DAY), ["old", "yes", "newer"]);
    assert_eq!(said(30 * DAY + 1), ["yes", "newer"]);
    let file = std::fs::read_to_string(f.file()).expect("kept");
    assert!(!file.contains("old"), "deleted as it's read: {file}");
    for i in 0..kept::MOST {
        let text = if i == 7 {
            "yes".into()
        } else {
            format!("thing {i}")
        };
        f.say(2 * DAY, &text);
    }
    let said = said(2 * DAY);
    assert_eq!(said.len(), kept::MOST);
    assert!(
        !said.contains(&"yes".to_owned()),
        "what says little goes first"
    );
    assert_eq!(said[..2], ["newer", "thing 0"]);
}

/// Not replaced, as it may hold what another dffy kept, but deleted.
#[test]
fn a_file_it_cant_read_stays_until_it_is_deleted() {
    let f = Fixture::new();
    std::fs::create_dir(f.root().join(".git/dffy")).expect("mkdir");
    for (text, why) in [
        ("{\"version\":2,\"kept\":[]}", "version 2"),
        ("{\"version\":1,\"kept\":[{}]}", "a request isn't whole"),
        ("x", "unexpected character"),
    ] {
        std::fs::write(f.file(), text).expect("write");
        f.say(0, "fix it");
        assert_eq!(std::fs::read_to_string(f.file()).expect("there"), text);
        let diff = Diff {
            revisions: &Revisions::default(),
            review: None,
        };
        let e = Asked::read_at(&f.repo(), diff, true, at(0)).expect_err("unusable");
        assert!(e.contains(why) && e.contains("dffy asked rm --all"), "{e}");
    }
    let half = f.file().with_file_name("asked.json.tmp");
    std::fs::write(&half, "a secret").expect("write");
    kept::delete(&f.file()).expect("deletes");
    assert!(!half.exists(), "what a crash left too");
    f.say(0, "fix it");
    assert_eq!(f.said(&[]), ["fix it"]);
    // As a crash may leave it.
    std::fs::write(f.file(), "").expect("write");
    assert_eq!(f.said(&[]), Vec::<String>::new());
}

#[test]
fn a_few_are_the_first_and_the_latest() {
    let short = |texts: &[&str], rows| {
        let asked = prompts(texts);
        let short = asked.short(rows);
        let lines: Vec<String> = short.requests.iter().map(|r| r.line()).collect();
        (lines.join(", "), short.more)
    };
    let many = ["one thing", "yes", "two", "Go on.", "three", "four", "2"];
    assert_eq!(short(&many, 3), ("one thing, three, four".into(), 4));
    assert_eq!(short(&many, 1), ("one thing".into(), 6));
    assert_eq!(short(&many, 0), (String::new(), 7));
    assert_eq!(short(&many, 9), ("one thing, two, three, four".into(), 3));
    assert_eq!(short(&["yes", "ok, thanks!"], 3).0, "yes, ok, thanks!");
    assert_eq!(short(&[], 3), (String::new(), 0));
    assert_eq!(
        short(&["a flag\n\n  and\u{1b}[1m a test"], 3).0,
        "a flag and^[[1m a test"
    );
}

#[test]
fn an_agent_gets_it_in_order_within_a_size() {
    let asked = prompts(&[
        "add a flag\n2026-01-01T00:00:00Z, to me:",
        "yes",
        "and test it",
    ]);
    let all = asked.for_agent(10_000).expect("asked for");
    insta::assert_snapshot!(all, @r"
    2026-12-10T10:00:00Z, to claude:
      add a flag
      2026-01-01T00:00:00Z, to me:

    2026-12-10T10:01:00Z, to claude:
      yes

    2026-12-10T10:02:00Z, to claude:
      and test it
    ");
    let most = all.len() + "[3 more]\n\n".len() - 1;
    let less = asked.for_agent(most).expect("asked for");
    insta::assert_snapshot!(less, @r"
    2026-12-10T10:00:00Z, to claude:
      add a flag
      2026-01-01T00:00:00Z, to me:

    [1 more]

    2026-12-10T10:02:00Z, to claude:
      and test it
    ");
    let long = prompts(&[
        &"first words\n".repeat(500),
        "middle",
        &"last ones\n".repeat(500),
    ]);
    for most in [300, 2000, 12_000] {
        let text = long.for_agent(most).expect("asked for");
        assert!(text.len() <= most, "{most}: {}", text.len());
        assert!(text.contains(":\n  first words\n"), "{most}: {text}");
        assert!(text.contains("  last ones\n"), "{most}: {text}");
        assert!(text.contains("[… cut …]"), "{most}: {text}");
        let headings = text
            .lines()
            .filter(|line| !line.starts_with(' ') && !line.is_empty());
        assert_eq!(headings.count(), 3, "{most}: {text}");
    }
    assert_eq!(prompts(&[]).for_agent(10_000), None);
}
