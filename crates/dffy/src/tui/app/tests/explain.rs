//! Asking the session that made a change to explain it.

use std::sync::Weak;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;

use super::overview::{FILES, Fixture, git};
use super::support::*;
use crate::control::viewer::{Facts, Inbound, Listens, Reply, Takes};
use crate::plugin::agent::{Agent, Answer, Said as AgentSaid};
use crate::review::groups::walkthrough::tests::keep;
use crate::review::model::text::now;

/// A walkthrough as claude writes it.
const PAGES: &str = r#"{"what":"It starts by itself.","pages":[
  {"title":"Starting up","line":"L.","text":"T.","changes":[{"path":"src/fresh/"}]}]}"#;

/// A session that listens, as dffyd hands its request over.
struct Session {
    answer: Receiver<String>,
    /// dffyd calls its request off through this.
    cancelled: Weak<AtomicBool>,
}

impl Session {
    /// The line that it's told, and its key.
    fn told(&self) -> Option<(String, String)> {
        let answer = self.answer.try_recv().ok()?;
        let answer = plugin::json::parse(answer.trim().as_bytes()).expect("JSON");
        let of = |key: &str| {
            let value = answer.get("result")?.get(key)?;
            Some(value.as_str()?.to_owned())
        };
        Some((of("prompt")?, of("asked")?))
    }
}

impl Fixture {
    /// The session numbered `number`, called `name`, asks for threads, and
    /// edited here so many seconds ago, if it did.
    fn listens(
        &mut self,
        (number, name): (u64, &str),
        edited: Option<u64>,
        takes: Takes,
    ) -> Session {
        let (reply, answer) = Reply::channel();
        let cancelled = reply.watch();
        let listens = Listens {
            request: number + 100,
            listener: number,
            client: Some(name.to_owned()),
            facts: Facts {
                started: now() - 7200,
                edited: edited.map(|ago| now() - ago),
                prompted: None,
            },
            takes,
        };
        self.app
            .event(Event::Control(Inbound::Listens(listens, reply)));
        Session { answer, cancelled }
    }

    /// `session` leaves, and the second goes by that it's given to come back.
    fn leaves(&mut self, session: &Session) {
        if let Some(flag) = session.cancelled.upgrade() {
            flag.store(true, Ordering::Relaxed);
        }
        self.app.event(Event::Control(Inbound::Cancelled));
        std::thread::sleep(Duration::from_millis(1050));
        self.app.event(Event::Tick);
        self.settle();
    }

    /// The walkthroughs' file changed.
    pub(super) fn walkthrough_written(&mut self) {
        self.app.event(Event::WalkthroughFile);
        self.settle();
    }

    pub(super) fn shows(&mut self, texts: &[&str]) {
        let shown = self.screen();
        for text in texts {
            assert!(shown.contains(text), "{text}:\n{shown}");
        }
    }
}

const NOBODY: &str = "no session that edited here listens";

/// With no session that edited here the key says so, and who can explain the
/// change in its place, if anybody can: one that listens and didn't edit
/// isn't asked.
#[test]
fn with_no_session_that_edited_the_key_says_who_can() {
    let mut f = Fixture::new();
    let idle = f.listens((1, "codex"), None, Takes::Walkthrough);
    f.keys(":`");
    let says = format!("R has an agent explain it · {NOBODY}");
    assert!(f.status().contains(&says), "{}", f.status());
    assert!(f.app.confirm.is_none() && idle.told().is_none());
    // As before the page was opened, which looks for one.
    (f.app.find_agent, f.app.agent_found) = (|| true, false);
    f.keys("q`");
    // Beside the panel the end of it is cut.
    let says = ": then R has an agent explain it · no session";
    assert!(f.status().contains(says), "{}", f.status());
    (f.app.find_agent, f.app.agent_found) = (|| false, false);
    f.keys(":`");
    let says = format!("dffy-agent isn't installed (see docs/agents.md) · {NOBODY}");
    assert!(f.status().contains(&says), "{}", f.status());
}

/// The key asks first, naming the session. It's told a line with the command
/// to write with, whose key comes beside it too; the page and the status bar
/// say that it's waited for, until its walkthrough is there.
#[test]
fn the_session_that_edited_is_asked_and_waited_for() {
    let mut f = Fixture::new();
    let claude = f.listens((1, "claude"), Some(60), Takes::Walkthrough);
    f.keys(":");
    let row = "  `  has claude, who edited here, explain it";
    f.shows(&[row]);
    // Selected by itself, `enter` there does what the key does.
    f.press(Key::Enter);
    let question = "ask claude to explain this change? enter asks · esc: no";
    assert!(f.status().contains(question), "{}", f.status());
    f.press(Key::Esc);
    assert!(f.status().contains("nothing sent"), "{}", f.status());
    assert!(claude.told().is_none());

    f.keys("`");
    f.press(Key::Enter);
    let (line, key) = claude.told().expect("told");
    assert!(line.starts_with("Explain the change dffy shows"), "{line}");
    let command = format!("dffy walkthrough apply --asked {key} --as claude");
    assert!(line.ends_with(&command), "{line}");
    assert!(
        f.status().contains("asked claude to explain this change"),
        "{}",
        f.status()
    );
    f.shows(&["waiting for claude's walkthrough · 0s", " x  stops it"]);
    let shown = f.screen();
    assert!(!shown.contains(row), "{shown}");
    f.keys("`");
    assert!(
        f.status()
            .contains("still waiting for claude's walkthrough · x stops it"),
        "{}",
        f.status()
    );
    f.keys("q");
    (f.app.message, f.app.dirty) = (None, true);
    let status = f.status();
    let says = "waiting for claude's walkthrough · ctrl+x stops it";
    assert!(status.contains(says), "{status}");

    keep(&f.repo, &[], PAGES);
    f.walkthrough_written();
    let status = f.status();
    assert!(
        status.contains("claude explained this change · : shows it"),
        "{status}"
    );
    f.keys(":");
    f.shows(&["It starts by itself.", "IN 1 PART"]);
    assert!(!f.screen().contains("waiting for"), "{}", f.screen());
}

/// The line names the revisions shown as the user gave them.
#[test]
fn the_line_names_the_revisions() {
    let mut f = Fixture::of(&["HEAD~6..HEAD"], (120, 40));
    let claude = f.listens((1, "cl aude"), Some(60), Takes::Walkthrough);
    f.keys(":`");
    f.press(Key::Enter);
    let (line, _) = claude.told().expect("told");
    assert!(line.ends_with(" --as 'cl aude' 'HEAD~6..HEAD'"), "{line}");
}

/// A session that leaves before it wrote one ends the wait, which says so
/// and who can be asked now, and so does `ctrl+x`. What it still writes shows
/// all the same.
#[test]
fn a_wait_ends_with_its_session_or_a_key() {
    let mut f = Fixture::new();
    let claude = f.listens((1, "claude"), Some(60), Takes::Walkthrough);
    f.keys(":`");
    f.press(Key::Enter);
    f.leaves(&claude);
    let left = "claude stopped listening before it wrote one";
    assert!(f.status().contains(left), "{}", f.status());
    f.shows(&[left, " R  has an agent explain it"]);

    let mut f = Fixture::new();
    let _claude = f.listens((1, "claude"), Some(60), Takes::Walkthrough);
    f.keys(":`");
    f.press(Key::Enter);
    f.keys("x");
    let stopped = "stopped waiting for claude, which may still write one";
    f.shows(&[stopped, " `  has claude, who edited here, explain it"]);
    keep(&f.repo, &[], PAGES);
    f.walkthrough_written();
    f.shows(&["It starts by itself."]);
}

/// One whose request is being answered is asked once it asks again, and said
/// to be about to until then.
#[test]
fn a_busy_session_is_asked_once_it_asks_again() {
    let mut f = Fixture::new();
    let claude = f.listens((1, "claude"), Some(60), Takes::Walkthrough);
    if let Some(flag) = claude.cancelled.upgrade() {
        flag.store(true, Ordering::Relaxed);
    }
    f.app.event(Event::Control(Inbound::Cancelled));
    f.keys(":`");
    f.press(Key::Enter);
    assert!(claude.told().is_none());
    f.shows(&["claude is about to be asked to explain it"]);
    let claude = f.listens((1, "claude"), Some(60), Takes::Walkthrough);
    f.settle();
    assert!(claude.told().is_some());
    f.shows(&["waiting for claude's walkthrough"]);
}

/// Of several that edited, which to ask is picked from a list, and asked of
/// no more.
#[test]
fn which_of_several_explains_it_is_picked() {
    let mut f = Fixture::new();
    let claude = f.listens((1, "claude"), Some(180), Takes::Walkthrough);
    let codex = f.listens((2, "codex"), Some(60), Takes::Walkthrough);
    let idle = f.listens((3, "pi"), None, Takes::Walkthrough);
    f.keys(":");
    f.shows(&["  `  has a session that edited here explain it"]);
    f.keys("`");
    f.shows(&[
        "who explains the change",
        "codex · started 2h ago · edited 1m ago",
        "claude · started 2h ago · edited 3m ago",
    ]);
    assert!(!f.screen().contains("pi · started"), "{}", f.screen());
    f.keys("j");
    f.press(Key::Enter);
    assert!(claude.told().is_some());
    assert!(codex.told().is_none() && idle.told().is_none());
}

/// One that doesn't take it is never sent it: the key says why, and how that
/// changes, whether it's the session's plugin that's older or dffyd.
#[test]
fn a_session_that_takes_no_walkthrough_is_never_asked() {
    for (takes, says) in [
        (
            Takes::Threads,
            "update claude's dffy plugin and start claude again",
        ),
        (Takes::Unknown, "run dffy daemon stop: the running dffyd is"),
    ] {
        let mut f = Fixture::new();
        let claude = f.listens((1, "claude"), Some(60), takes);
        f.keys(":");
        // `R` is what there is.
        f.shows(&[" R  has an agent explain it"]);
        f.keys("`");
        assert!(f.status().contains(says), "{}", f.status());
        f.press(Key::Enter);
        assert!(claude.told().is_none(), "{takes:?}");
    }
}

/// A change that isn't what's checked out was made by nobody here: no session
/// is asked about one shown the other way round either.
#[test]
fn nobody_is_asked_about_what_they_didnt_make() {
    let mut f = Fixture::new();
    let claude = f.listens((1, "claude"), Some(60), Takes::Walkthrough);
    f.app.reverse = true;
    f.keys(":`");
    assert!(
        f.status().contains("shown the other way round"),
        "{}",
        f.status()
    );
    assert!(f.app.confirm.is_none() && claude.told().is_none());
}

/// The wait is for the change it was asked of: with another shown, the page
/// says that it's of another, and what comes is said but doesn't show.
#[test]
fn a_walkthrough_of_another_change_is_said() {
    let mut f = Fixture::of(&["HEAD~6..HEAD"], (120, 40));
    let _claude = f.listens((1, "claude"), Some(60), Takes::Walkthrough);
    f.keys(":`");
    f.press(Key::Enter);
    git(f.dir.path(), &["tag", "v1", "HEAD~3"]);
    let other = Revisions {
        revs: vec!["HEAD~6".to_owned(), "v1".to_owned()],
        ..Revisions::default()
    };
    f.app
        .set_selected(other.clone(), Config::default().default_diff);
    f.set.set_revisions(other);
    let update = f.set_rescanned();
    f.app.set_snapshots(update.snapshots);
    f.app.event(Event::Refreshed(update));
    f.settle();
    f.shows(&["waiting for claude's walkthrough of another change"]);
    keep(&f.repo, &["HEAD~6..HEAD"], PAGES);
    f.walkthrough_written();
    assert!(
        f.status()
            .contains("claude explained the change you asked about"),
        "{}",
        f.status()
    );
    assert!(!f.screen().contains("It starts by itself."));
}

/// One that somebody's agent wrote of the branch stays, whatever of it the
/// diff shown has: where that's nothing the page says so, and a run writes
/// no pages over it.
#[test]
fn a_run_never_replaces_a_walkthrough_somebody_wrote() {
    let files = [
        ("a.rs", "fn a() {}\n", "fn a() { 1; }\n"),
        ("b.rs", "fn b() {}\n", "fn b() { 1; }\n"),
    ];
    let f = Fixture::with(&files, &[], (120, 40));
    let pages = r#"{"what":"It counts.","pages":[
      {"title":"Counting","line":"L.","text":"T.","changes":[{"path":"a.rs"}]}]}"#;
    keep(&f.repo, &[], pages);
    let file = f.dir.path().join(".git/dffy/walkthrough.json");
    let kept = || std::fs::read_to_string(&file).expect("kept");
    let before = kept();
    std::fs::write(f.dir.path().join("a.rs"), files[0].1).expect("write");
    let mut f = Fixture::open(f.dir, &[], (120, 40));
    f.app.event(Event::Agents(Ok(vec![agent()].into())));
    f.keys(":");
    f.shows(&[
        "IN PARTS  claude's walkthrough of this branch isn't about this diff",
        "R keeps it and writes none",
    ]);
    let id = f.ask();
    let text = r#"{"summary":"It is b.","decisions":[],"pages":[
      {"title":"B","line":"L.","text":"T.","changes":[{"path":"b.rs"}]}]}"#;
    f.answered(id, text);
    f.shows(&["It is b.", "R keeps it and writes none"]);
    assert_eq!(kept(), before);
}

/// One kept of the branch that's about none of the diff shown isn't the one
/// waited for, however often it's read.
#[test]
fn an_older_walkthrough_doesnt_end_the_wait() {
    let files = [
        ("a.rs", "fn a() {}\n", "fn a() { 1; }\n"),
        ("b.rs", "fn b() {}\n", "fn b() { 1; }\n"),
    ];
    let f = Fixture::with(&files, &[], (120, 40));
    let of = |path: &str| {
        format!(
            r#"{{"what":"It's {path}.","pages":[
            {{"title":"T","line":"L.","text":"T.","changes":[{{"path":"{path}"}}]}}]}}"#
        )
    };
    keep(&f.repo, &[], &of("a.rs"));
    let file = f.dir.path().join(".git/dffy/walkthrough.json");
    let older = std::fs::read_to_string(&file).expect("kept");
    std::fs::write(&file, older.replace("2026-11-17", "2026-11-16")).expect("write");
    std::fs::write(f.dir.path().join("a.rs"), files[0].1).expect("write");
    let mut f = Fixture::open(f.dir, &[], (120, 40));
    let _claude = f.listens((1, "claude"), Some(60), Takes::Walkthrough);
    f.keys(":`");
    f.press(Key::Enter);
    f.walkthrough_written();
    f.shows(&["waiting for claude's walkthrough"]);
    keep(&f.repo, &[], &of("b.rs"));
    f.walkthrough_written();
    f.shows(&["It's b.rs."]);
    assert!(!f.screen().contains("waiting for"), "{}", f.screen());
}

/// What came of a run is said of the piece it read, not of another that's
/// open as it ends or opened after.
#[test]
fn what_came_of_a_run_is_said_of_its_piece_alone() {
    let nothing = ["no parts to read it by", "stopped before it was explained"];
    let says = |f: &mut Fixture, what: usize, is: bool| {
        let shown = f.screen();
        // In its place on the page, not in the status bar.
        let (page, _) = shown.trim_end().rsplit_once('\n').expect("lines");
        assert_eq!(page.contains(nothing[what]), is, "{shown}");
    };
    for stopped in [false, true] {
        let mut f = super::summary::large([17_000, 16_000]);
        f.keys(":R");
        f.press(Key::Enter);
        let [(id, _), _] = f.asks().try_into().expect("two reads");
        f.said(id, AgentSaid::Asking(agent()));
        // The other piece.
        f.press(Key::Esc);
        f.keys("j");
        f.press(Key::Enter);
        f.shows(&["piece 2 of 2"]);
        if stopped {
            f.keys("x");
        } else {
            f.answered(id, r#"{"summary":"Adds f.","decisions":[]}"#);
        }
        says(&mut f, usize::from(stopped), false);

        // Of the one shown it's said, until it's left.
        f.keys("R");
        f.press(Key::Enter);
        f.keys("x");
        says(&mut f, 1, true);
        f.press(Key::Esc);
        f.press(Key::Enter);
        f.shows(&["piece 2 of 2"]);
        says(&mut f, 1, false);
    }
}

fn agent() -> Agent {
    Agent {
        name: "claude".to_owned(),
        default: true,
        mark: None,
        still: None,
        with: None,
    }
}

/// While an agent reads the change to explain it, the page says who, what
/// and for how long under what the change's authors say of it, with the key
/// that stops it; stopped or failed, the same place says so with the key that
/// tries again.
#[test]
fn a_run_that_explains_is_said_where_its_words_will_be() {
    let mut f = Fixture::of(&["HEAD^!"], (120, 40));
    f.app.event(Event::Agents(Ok(vec![agent()].into())));
    f.keys(":");
    f.shows(&["feat: tests/api.rs", " R  has claude explain it"]);
    let id = f.ask();
    f.shows(&["feat: tests/api.rs", "0s", " x  stops it"]);
    f.said(id, AgentSaid::Asking(agent()));
    f.shows(&["feat: tests/api.rs", "IN PARTS  claude is reading it"]);
    let clock = f.app.read_for.as_mut().expect("it runs");
    clock.started -= Duration::from_secs(80);
    f.app.dirty = true;
    f.shows(&["then the parts · 1m 20s"]);
    let clock = f.app.read_for.as_mut().expect("it runs");
    clock.heard -= Duration::from_secs(125);
    f.app.dirty = true;
    f.shows(&["nothing heard for 2m"]);

    f.keys("x");
    f.shows(&[
        "stopped before it was explained",
        " R  has claude explain it",
    ]);
    let id = f.ask();
    f.said(
        id,
        AgentSaid::Answered(Err("claude failed: overloaded".to_owned())),
    );
    f.shows(&["claude failed: overloaded", " R  has claude explain it"]);

    // Read with no page of use, it's still not explained.
    let id = f.ask();
    let text = r#"{"summary":"Adds a test.","decisions":[]}"#.to_owned();
    let answer = Answer {
        text,
        suggestion: None,
    };
    f.said(id, AgentSaid::Answered(Ok(answer)));
    f.shows(&["Adds a test.", "no parts to read it by"]);
}

/// Nothing is drawn again while nothing is waited for, and once a second
/// while something is.
#[test]
fn the_page_is_drawn_again_only_while_it_waits() {
    let mut f = Fixture::new();
    f.keys(":");
    f.app.message = None;
    assert_eq!(f.app.deadline(), None, "{}", f.screen());
    let _claude = f.listens((1, "claude"), Some(60), Takes::Walkthrough);
    f.keys("`");
    f.press(Key::Enter);
    f.app.message = None;
    let at = f.app.deadline().expect("the seconds it says");
    assert!(at <= Instant::now() + Duration::from_secs(1));
    f.keys("x");
    f.app.message = None;
    assert_eq!(f.app.deadline(), None);
}

/// Until there's an explanation the right side is the map, not a detail, and
/// the row that has one written is selected. Elsewhere on the page it isn't
/// said again.
#[test]
fn the_page_opens_on_who_explains_the_change() {
    for size in [(120, 50), (80, 24)] {
        let mut f = Fixture::of(&[], size);
        f.keys(":");
        let shown = f.screen();
        let rows: Vec<&str> = shown.lines().collect();
        let at = |text: &str| rows.iter().position(|row| row.contains(text));
        let ask = at(" R  has an agent explain it");
        assert!(
            ask.is_some() && at("WHAT'S THIS") < ask && ask < at("SURE"),
            "{shown}"
        );
        let again = rows.iter().filter(|row| row.contains(" R  ")).count();
        assert_eq!(again, 1, "{shown}");
        assert_eq!(FILES.len(), 6);
        if size.0 == 120 {
            assert!(shown.contains("fresh"), "the map: {shown}");
        }
    }
}
