//! Where a review stands: what became of its comments, on the overview.

use std::collections::HashSet;
use std::sync::Arc;

use dffy_core::overview::Edited;

use super::*;
use crate::review::groups::{read, rounds};
use crate::review::model::reload::Check;
use crate::tui::worker;

const FLAGS: &str = "src/flags.rs";

/// A comment on line `line` of `src/flags.rs`, whose code was `code`, on the
/// host unless `more` says otherwise.
fn comment(id: &str, line: usize, code: &str, author: &str, more: &str) -> String {
    let at = format!(r#"{{"old":null,"new":{line}}}"#);
    format!(
        r#"{{"id":"{id}","path":"{FLAGS}","side":"new","start":{at},"end":{at},"text":"About {id}","author":"{author}","created":"2026-11-17T10:00:00Z","anchor":{{"before":[],"lines":["{code}"],"after":[]}}{more}}}"#
    )
}

fn posted(id: &str) -> String {
    format!(r#","ref":"test:{id}""#)
}

fn reply(id: &str, to: &str, author: &str) -> String {
    format!(
        r#"{{"id":"{id}","path":"{FLAGS}","text":"Reply {id}","author":"{author}","created":"2026-11-17T11:00:00Z","in_reply_to":"{to}","ref":"test:{id}"}}"#
    )
}

/// One of the user's comments for each thing that may have become of it,
/// others' that are open and resolved, and what isn't on the host.
fn every_kind() -> Vec<String> {
    let resolved = format!(r#"{},"resolved":true"#, posted("done"));
    let theirs = format!(r#"{},"resolved":true"#, posted("theirs-done"));
    let changed = comment("changed", 2, "fn alpha(x: u16) {}", "", &posted("changed"))
        .replace(r#""before":[]"#, r#""before":["pub fn flags(x: u8) {}"]"#)
        .replace(
            r#""after":[]"#,
            r#""after":["fn beta(x: u8) {}","fn gamma(x: u8) {}"]"#,
        );
    vec![
        comment("done", 1, "pub fn flags(x: u8) {}", "", &resolved),
        changed,
        reply("changed-reply", "changed", "ana"),
        comment(
            "replied",
            3,
            "fn beta(x: u8) {}",
            "",
            &posted("replied"),
        ),
        reply("replied-reply", "replied", "ana"),
        comment("waits", 4, "fn gamma(x: u8) {}", "", &posted("waits")),
        reply("waits-first", "waits", "ana"),
        reply("waits-again", "waits", ""),
        comment("draft", 5, "fn delta(x: u8) {}", "", ""),
        comment(
            "pending",
            5,
            "fn delta(x: u8) {}",
            "",
            &format!(r#"{},"pending":true"#, posted("pending")),
        ),
        comment("theirs", 5, "fn delta(x: u8) {}", "ana", &posted("theirs")),
        comment(
            "theirs-done",
            5,
            "fn delta(x: u8) {}",
            "ana",
            &theirs,
        ),
        r#"{"id":"away","path":"README.md","text":"About away","author":"","created":"2026-11-17T10:00:00Z","ref":"test:away"}"#.to_owned(),
        r#"{"id":"general","path":"","text":"About general","author":"ana","created":"2026-11-17T10:00:00Z","ref":"test:general"}"#.to_owned(),
    ]
}

impl Fixture {
    /// The page of a review with `comments`.
    fn discussed(comments: &[String], size: (usize, usize)) -> Self {
        Self::reviewed_at(comments, None, size)
    }

    /// The page of a review with `comments`, which the user last reviewed at
    /// commit `last`.
    fn reviewed_at(comments: &[String], last: Option<&str>, size: (usize, usize)) -> Self {
        let mut f = Self::of(&["HEAD~5..HEAD"], size);
        f.reviews(comments, last);
        f
    }

    fn reviews(&mut self, comments: &[String], last: Option<&str>) {
        let dir = std::rc::Rc::clone(&self.dir);
        let commit = |rev: &str| {
            let commit = self.repo.resolve_show(rev).expect("a commit");
            commit.0.to_string()
        };
        let last = last.map(commit);
        let session = Session {
            base: commit("HEAD~5"),
            ..session(&dir, &commit("HEAD"), last.as_deref())
        };
        described(&mut self.app, DESCRIBED);
        let prepare = (self.app).start_review("test".to_owned(), session);
        said(&mut self.app, prepare, Said::Done(Ok(())));
        self.app.set_comments(dir.path().join("comments.json"));
        self.discuss(comments);
        self.keys(":");
        self.settle();
    }

    /// The review's comments are these now.
    fn discuss(&mut self, comments: &[String]) {
        let file = self.dir.path().join("comments.json");
        let all = format!(r#"{{"version":1,"comments":[{}]}}"#, comments.join(","));
        std::fs::write(file, all).expect("write");
        self.app.reload_comments(Check::Bytes);
        self.settle();
    }

    /// Steps down the list to the row that says `text`.
    fn down_to(&mut self, text: &str) {
        self.keys("g");
        for _ in 0..40 {
            let shown = self.screen();
            if shown.contains(&format!("▸ {text}")) {
                return;
            }
            self.keys("j");
        }
        panic!("{text}:\n{}", self.screen());
    }
}

/// Each of the user's comments is counted once, by what became of it, with
/// no agent asked.
#[test]
fn comments_say_what_became_of_them() {
    let mut f = Fixture::discussed(&every_kind(), (160, 50));
    f.has("NOT READ YET");
    f.has("YOUR 5 COMMENTS");
    f.has("1 resolved");
    f.has("1 code changed, check it");
    f.has("1 replied, code unchanged");
    f.has("1 no answer");
    f.has("1 on code not shown here");
    f.has("OTHERS' COMMENTS");
    f.has("1 open");
}

/// What became of a comment is told of a file that's far from the screen too,
/// without going there.
#[test]
fn a_comment_far_from_the_screen_is_looked_up() {
    let files: Vec<(String, String)> = (0..60)
        .map(|i| (format!("src/f{i:02}.rs"), format!("fn f{i}() {{}}\n")))
        .collect();
    let new = "fn changed(x: u16) {}\nfn after() {}\n";
    let mut all: Vec<(&str, &str, &str)> = (files.iter())
        .map(|(path, code)| (&**path, "", &**code))
        .collect();
    all.push(("src/last.rs", "fn first() {}\n", new));
    let mut f = Fixture::with(&all, &["HEAD~61..HEAD"], (160, 50));
    let about = comment("far", 1, "fn changed(x: u8) {}", "", &posted("far"))
        .replace(FLAGS, "src/last.rs")
        .replace(r#""after":[]"#, r#""after":["fn after() {}"]"#);
    let session = session(&f.dir, HEAD, None);
    described(&mut f.app, DESCRIBED);
    let prepare = f.app.start_review("test".to_owned(), session);
    said(&mut f.app, prepare, Said::Done(Ok(())));
    f.app.set_comments(f.dir.path().join("comments.json"));
    f.discuss(&[about]);
    f.keys(":");
    f.settle();
    let last = f.app.doc.document.files().len() - 1;
    assert!(!f.app.visible.contains(&last), "off the screen");
    f.has("1 code changed, check it");
    f.lacks("not looked up yet");
}

/// What dffy can't tell has a row of its own: lines that it doesn't find
/// aren't said to be changed, nor a comment without any to be unchanged. The
/// user's own reply in a review they didn't submit answers nothing.
#[test]
fn what_cant_be_told_isnt_guessed() {
    let lost = comment("lost", 3, "fn nowhere() {}", "", &posted("lost"));
    let lost = lost.replace(r#""before":[]"#, r#""before":["what was", "above it"]"#);
    let whole = format!(
        r#"{{"id":"whole","path":"{FLAGS}","text":"About whole","author":"","created":"2026-11-17T10:00:00Z","ref":"test:whole"}}"#
    );
    let mine = reply("replied-mine", "replied", "").replace('}', r#","pending":true}"#);
    let mut f = Fixture::discussed(
        &[
            lost,
            whole,
            reply("whole-reply", "whole", "ana"),
            comment("replied", 3, "fn beta(x: u8) {}", "", &posted("replied")),
            reply("replied-reply", "replied", "ana"),
            mine,
        ],
        (160, 50),
    );
    f.has("1 not found in the code, check it");
    f.has("1 replied, no lines to compare");
    f.has("1 replied, code unchanged");
    f.lacks("code changed");
    f.lacks("no answer");
}

/// A comment of the user's leaves the change to them until it's resolved, and
/// holds nothing: they can still approve. A reply, or a change to its code,
/// doesn't say that what it asked for was done.
#[test]
fn an_open_comment_is_the_users_call() {
    let theirs = comment("theirs", 5, "fn delta(x: u8) {}", "ana", &posted("theirs"));
    let resolved = format!(r#"{},"resolved":true"#, posted("done"));
    let done = comment("done", 1, "pub fn flags(x: u8) {}", "", &resolved);
    let changed = every_kind().swap_remove(1);
    let mine = comment("mine", 3, "fn beta(x: u8) {}", "", &posted("mine"));
    let answer = reply("answer", "mine", "ana");
    let mut f = Fixture::ready();
    f.app.set_comments(f.dir.path().join("comments.json"));
    f.app.resize(160, 50);
    f.discuss(&[theirs, done]);
    f.has(" READY ");
    f.has("OTHERS' COMMENTS");
    f.discuss(std::slice::from_ref(&changed));
    f.has("1 code changed, check it");
    f.has(" YOUR CALL ");
    f.has("1 comment of yours isn't resolved");
    f.discuss(&[mine.clone(), answer.clone()]);
    f.has("1 replied, code unchanged");
    f.has(" YOUR CALL ");
    f.discuss(&[mine, answer, changed]);
    f.has("2 comments of yours aren't resolved");
    let (plan, _) = plugin_run(press(&mut f.app, Key::Enter));
    said(&mut f.app, plan, Said::Done(Ok(())));
    f.has("a  approve");
}

/// A comment on a problem that holds nothing is one as any: the change isn't
/// ready until it's resolved, and it has a row.
#[test]
fn a_comment_on_a_minor_problem_counts() {
    let mut f = Fixture::ready();
    f.app.set_comments(f.dir.path().join("comments.json"));
    f.app.resize(160, 50);
    let finding = |check: &str, harm: &str| {
        let finding = format!(
            r#""finding":{{"check":"{check}","harm":"{harm}","because":"It may break.","known":"traced"}}"#
        );
        let more = format!("{},{finding}", posted("minor"));
        comment("minor", 3, "fn beta(x: u8) {}", "", &more)
    };
    f.discuss(&[finding("untested", "minor")]);
    f.has(" YOUR CALL ");
    f.has("1 comment of yours isn't resolved");
    f.has("YOUR 1 COMMENT");
    let done = finding("untested", "minor").replace(r#""ref""#, r#""resolved":true,"ref""#);
    f.discuss(&[done]);
    f.has(" READY ");
    f.has("1 resolved");
    // One that holds is counted as the problem that it is.
    f.discuss(&[finding("wrong", "wrong")]);
    f.has("1 problem before this can go in");
    f.lacks("YOUR 1 COMMENT");
}

/// On what came since the last review alone, the old side is the commit
/// reviewed then: a comment on the base's code isn't judged by it.
#[test]
fn an_old_sides_comment_isnt_judged_by_another_version() {
    let old = comment("old", 1, "pub fn flags() {}", "", &posted("old"))
        .replace(r#""side":"new""#, r#""side":"old""#)
        .replace(r#"{"old":null,"new":1}"#, r#"{"old":1,"new":null}"#);
    let shown = |from_base: bool| {
        let f = Fixture::discussed(std::slice::from_ref(&old), (160, 50));
        let comments = f.app.comments.as_ref().expect("there");
        let shown = rounds::Shown {
            within: None,
            from_base,
            is_placed: &|_| true,
        };
        let rounds = rounds::Rounds::of(comments, &HashSet::new(), &shown);
        rounds.yours.iter().map(|of| of.0).collect::<Vec<_>>()
    };
    assert_ne!(shown(true), [rounds::Came::Away]);
    assert_eq!(shown(false), [rounds::Came::Away]);
}

/// With a comment that isn't resolved, a change read in pieces isn't ready,
/// nor is the piece it's in, and no other is there to approve. One in no
/// piece is said of the change.
#[test]
fn a_piece_isnt_approved_while_a_comment_is_open_elsewhere() {
    use super::super::summary::{large, twin};
    use crate::plugin::agent::Heard;
    let mut f = large([17_000, 16_000]);
    f.app.resize(160, 40);
    f.review_with_checks();
    f.ci(CheckState::Passed);
    f.app.set_comments(f.dir.path().join("comments.json"));
    f.keys(":");
    for file in ["core/mod.rs", "web/mod.rs"] {
        f.keys("R");
        f.press(Key::Enter);
        let [(id, _), _] = f.asks().try_into().expect("two reads");
        for id in [id, twin(id)] {
            let heard = Heard::Read(Some(vec![file.to_owned()]));
            f.app.event(Event::AgentHeard { id, heard });
        }
        f.answered(id, READY);
        f.press(Key::Esc);
    }
    f.has("all 2 pieces are ready");
    let on = |path: &str| {
        format!(
            r#"{{"id":"on","path":"{path}","text":"Why?","author":"","created":"2026-11-17T10:00:00Z","ref":"test:on"}}"#
        )
    };
    f.discuss(&[on("web/mod.rs")]);
    f.has("all 2 pieces are read, and some are your call");
    assert_eq!(f.screen().matches("READY").count(), 1, "{}", f.screen());
    f.keys("g");
    f.press(Key::Enter);
    f.has("piece 1 of 2");
    f.lacks(" READY ");
    f.lacks("approve");
    f.has("back to the pieces, 1 other not ready");
    f.discuss(&[on("elsewhere.rs")]);
    f.lacks(" READY ");
    f.lacks("approve");
    f.has("1 comment of yours outside this piece isn't resolved");
    f.press(Key::Esc);
    f.has(" YOUR CALL ");
    f.has("all 2 pieces are ready, but 1 comment of yours outside them isn't resolved");
}

/// A row opens the thread it counts, and shows its code before that.
#[test]
fn a_row_opens_what_it_counts() {
    let mut f = Fixture::discussed(&every_kind(), (160, 50));
    f.down_to("1 replied");
    f.has("About replied");
    f.has("fn beta(x: u8)");
    f.press(Key::Enter);
    assert!(!f.app.overview_shown());
    f.has("Reply replied-reply");
}

/// Resolved comments say nothing of code that nobody read, which is still
/// said to be unread. With no comments nothing is said of them.
#[test]
fn resolved_comments_dont_say_that_the_code_was_read() {
    let mut f = Fixture::discussed(&every_kind(), (160, 50));
    let resolved = format!(r#"{},"resolved":true"#, posted("done"));
    f.discuss(&[comment("done", 1, "pub fn flags(x: u8) {}", "", &resolved)]);
    f.has("NOT READ YET");
    f.has("every posted comment is resolved");
    f.has("YOUR 1 COMMENT ");
    f.lacks("OTHERS' COMMENTS");
    f.lacks("no answer");
    f.discuss(&[]);
    f.has("NOT READ YET");
    f.lacks("COMMENT");
}

/// A question to the author on a decision is that decision's, before it's
/// posted and after: it's no open comment besides.
#[test]
fn a_decisions_thread_counts_once() {
    let mut f = Fixture::reviewed();
    f.keys("jjc");
    f.press(Key::Enter);
    f.has("2 decisions before this can go in");
    let file = f.app.comments.as_ref().expect("there").file().to_owned();
    let all = std::fs::read_to_string(&file).expect("reads");
    assert_eq!(all.matches(r#""author":"""#).count(), 1, "{all}");
    let all = all.replacen(r#""author":"""#, r#""author":"","ref":"test:q""#, 1);
    std::fs::write(&file, all).expect("write");
    f.app.reload_comments(Check::Bytes);
    f.settle();
    f.has("2 decisions before this can go in");
    f.lacks("YOUR 1 COMMENT");
    f.keys("gjaa");
    f.has("no CI ran on this, 1 question");
    f.lacks("comment of yours");
}

/// What came since the user's last review is counted from git, and `enter`
/// on it shows that alone. Nothing is said of it on a review of theirs that
/// is of the head.
#[test]
fn what_came_since_the_last_review_is_counted() {
    let mut f = Fixture::reviewed_at(&every_kind(), Some("HEAD~2"), (160, 50));
    f.has("SINCE YOUR LAST REVIEW");
    // Six of src/main.rs and two of tests/api.rs.
    f.has("2 commits · 8 lines to read");
    f.lacks("the base's changes");
    f.down_to("2 commits");
    let shows = press(&mut f.app, Key::Enter);
    let since_then = matches!(
        shows,
        Some(Action::Retarget {
            revisions: Some(_),
            ..
        })
    );
    assert!(since_then, "{shows:?}");
    assert!(f.app.reviewed_from().is_some(), "the diff since then");
    assert!(!f.app.overview_shown());
    let mut f = Fixture::reviewed_at(&every_kind(), Some("HEAD"), (160, 50));
    f.has("YOUR 5 COMMENTS");
    f.lacks("SINCE YOUR LAST REVIEW");
}

/// Files with code that was read and is other code now are listed, and those
/// read as they are aren't.
#[test]
fn code_that_was_read_and_changed_is_listed() {
    let mut f = Fixture::reviewed_at(&every_kind(), Some("HEAD~2"), (160, 50));
    let files = f.app.doc.document.files();
    let file = |path: &str| files.iter().position(|of| of.change().path == path);
    let main = file("src/main.rs").expect("listed");
    let read = (f.app.tree).changes_of(main, &files[main]);
    f.app.mark(read::all_of(&read.expect("known")), true);
    f.settle();
    f.lacks("CODE YOU MARKED READ");
    let was = review::groups::tests::diff(
        FLAGS,
        "pub fn flags() {}\nfn alpha() {}\n",
        "pub fn flags(x: u16) {}\nfn alpha() {}\n",
    );
    let was = worker::Read::of(&was, crate::grammars()).expect("reads");
    f.app.mark(read::all_of(&was.entries), true);
    f.settle();
    f.has("CODE YOU MARKED READ");
    f.has("changed since in 1 file");
    f.down_to("changed since");
    f.press(Key::Enter);
    let shown = f.screen();
    assert!(shown.contains("only what you had read"), "{shown}");
}

/// Commits written again aren't counted as new ones, what the base brought is
/// said to be in the count, and a commit that isn't there says so.
#[test]
fn a_rebase_since_the_last_review_is_said() {
    let of = |last: &str, f: &Fixture| {
        let commit = |rev: &str| f.repo.resolve_show(rev).expect("a commit").0.to_string();
        [last.to_owned(), commit("HEAD"), commit("main")]
    };
    let f = Fixture::of(&["HEAD~5..HEAD"], (120, 40));
    let dir = f.dir.path().to_owned();
    let git = |args: &[&str]| git(&dir, args);
    let last = f.repo.resolve_show("HEAD").expect("a commit").0.to_string();
    git(&["checkout", "-q", "-b", "topic", "HEAD~1"]);
    git(&["commit", "-q", "--allow-empty", "-m", "again"]);
    let wanted = Arc::new(());
    let says = |of: &[String; 3]| {
        let since = since(&f.repo, of, &Arc::downgrade(&wanted))?;
        Ok::<_, String>(since.expect("wanted").says())
    };
    let rewritten = says(&of(&last, &f)).expect("counts");
    assert!(
        rewritten.starts_with("commits rewritten · ")
            && rewritten.ends_with(" to read · the base's changes included"),
        "{rewritten}"
    );
    let gone = "0123456789012345678901234567890123456789";
    let why = says(&of(gone, &f)).expect_err("not there");
    assert_eq!(
        why,
        "last reviewed commit 0123456 isn't in this clone (force-pushed away?)"
    );
}

/// The row on what's new names what it counts, one or many, and leaves out
/// what there's none of.
#[test]
fn what_came_since_is_said_in_words() {
    let edited = |lines, [generated, moved, reformatted, uncounted]: [usize; 4]| Edited {
        lines,
        generated,
        moved,
        reformatted,
        uncounted,
    };
    let plain = Since {
        commits: Some(3),
        rewritten: false,
        base_moved: false,
        files: 2,
        edited: Some(edited(84, [0; 4])),
    };
    let says = |since: Since| since.says();
    assert_eq!(says(plain.clone()), "3 commits · 84 lines to read");
    let one = Since {
        commits: Some(1),
        edited: Some(edited(1, [0, 0, 0, 1])),
        ..plain
    };
    assert_eq!(
        says(one),
        "1 commit · 1 line to read · 1 file without lines to count"
    );
    let all = Since {
        commits: None,
        rewritten: true,
        base_moved: true,
        edited: Some(edited(12, [1200, 7, 5, 2])),
        ..plain
    };
    assert_eq!(
        says(all),
        "commits rewritten · 12 lines to read, 7 of them moved · \
         2 files without lines to count · 1,200 generated, 5 reformatted not counted · \
         the base's changes included"
    );
    let many = Since {
        files: 1001,
        edited: None,
        ..plain
    };
    assert_eq!(says(many), "3 commits · 1,001 files to read");
}

/// The lines of up to 1,000 files are counted, and of more only the files.
#[test]
fn past_a_thousand_files_only_they_are_counted() {
    let f = Fixture::of(&["HEAD~5..HEAD"], (120, 40));
    let dir = f.dir.path().to_owned();
    let commit = |rev: &str| f.repo.resolve_show(rev).expect("a commit").0.to_string();
    let last = commit("HEAD");
    std::fs::create_dir(dir.join("many")).expect("a folder");
    let wanted = Arc::new(());
    let says = |files: Range<usize>| {
        for i in files {
            std::fs::write(dir.join(format!("many/{i}.txt")), "one\n").expect("write");
        }
        git(&dir, &["add", "many"]);
        git(&dir, &["commit", "-q", "-m", "many"]);
        let of = [last.clone(), commit("HEAD"), commit("main")];
        let since = since(&f.repo, &of, &Arc::downgrade(&wanted)).expect("counts");
        since.expect("wanted").says()
    };
    let full = says(0..1000);
    assert!(full.contains("1,000 lines to read"), "{full}");
    let over = says(1000..1001);
    assert!(over.contains("1,001 files to read"), "{over}");
}

/// A count ends once the review has other heads, and one that goes on for
/// them isn't started twice.
#[test]
fn a_count_that_isnt_wanted_any_more_ends() {
    let mut f = Fixture::reviewed_at(&[], Some("HEAD~2"), (160, 50));
    let counts = |f: &mut Fixture, last: Option<&str>| {
        let last = last.map(|rev| f.repo.resolve_show(rev).expect("a commit").0.to_string());
        let mode = f.app.reviewing.mode.as_mut().expect("a review");
        mode.session.last_reviewed_head = last;
        f.app.count_since();
        f.app
            .take_errands()
            .into_iter()
            .find_map(|errand| match errand {
                Errand::Since { of, wanted } => Some((of, wanted)),
                _ => None,
            })
    };
    let (_, first) = counts(&mut f, Some("HEAD~3")).expect("counts");
    assert!(first.upgrade().is_some(), "it goes on");
    assert!(counts(&mut f, Some("HEAD~3")).is_none(), "once");
    let (of, second) = counts(&mut f, Some("HEAD~4")).expect("counts");
    assert!(first.upgrade().is_none() && second.upgrade().is_some());
    assert_eq!(since(&f.repo, &of, &first), Ok(None));
    assert!(matches!(since(&f.repo, &of, &second), Ok(Some(_))));
    assert!(counts(&mut f, None).is_none());
    assert!(second.upgrade().is_none(), "with nothing to count");
}

/// How many were open after each review posted from here is said beside the
/// comments, once that's other than now.
#[test]
fn the_rounds_before_are_said() {
    let mut f = Fixture::discussed(&every_kind(), (160, 50));
    f.lacks("open comments:");
    let file = f.dir.path().join("comments.json");
    let submitted = |f: &mut Fixture| {
        let open = rounds(&f.repo, &file, true);
        f.app.event(Event::RoundsRead {
            comments: file.clone(),
            open,
        });
    };
    submitted(&mut f);
    f.lacks("open comments:");
    let resolved = format!(r#"{},"resolved":true"#, posted("done"));
    let waits = comment("waits", 4, "fn gamma(x: u8) {}", "", &posted("waits"));
    let changed = comment("changed", 2, "fn alpha(x: u16) {}", "", &posted("changed"));
    let done = comment("done", 1, "pub fn flags(x: u8) {}", "", &resolved);
    f.discuss(&[done.clone(), waits.clone(), changed]);
    f.has("open comments: 4 → 2");
    submitted(&mut f);
    f.discuss(&[done, waits]);
    f.has("open comments: 4 → 2 → 1");
    assert_eq!(rounds(&f.repo, &file, false), Ok(vec![4, 2]));
}

/// The rows stay in sight where the facts are folded for want of room.
#[test]
fn the_rows_dont_fold() {
    let mut f = Fixture::discussed(&every_kind(), (120, 40));
    let id = f.ask();
    f.answered(id, DECISIONS);
    f.has("3 decisions before this can go in");
    f.app.resize(120, 34);
    f.app.dirty = true;
    f.has("what dffy is sure of");
    f.has("1 no answer");
}

/// While a review's comments are on their way, or some never came, those that
/// are here don't make it ready, nor say that all are resolved.
#[test]
fn nothing_is_said_of_all_comments_before_all_are_here() {
    let update = |f: &mut Fixture| plugin_run(press(&mut f.app, Key::Char('p'))).0;
    let mut f = Fixture::ready();
    f.has(" READY ");
    let pull = update(&mut f);
    f.settle();
    f.lacks(" READY ");
    f.has("review 7's comments are still");
    said(&mut f.app, pull, Said::Done(Err("no network".to_owned())));
    f.lacks(" READY ");
    f.has("not all of review 7's comments");
    let pull = update(&mut f);
    said(&mut f.app, pull, Said::Done(Ok(())));
    f.has(" READY ");
    // Nor once the host has others.
    let changed = || Event::ReviewPush(Push::CommentsChanged { id: "7".to_owned() });
    f.app.event(changed());
    f.settle();
    f.lacks(" READY ");
    f.has("review 7 changed on its host");
    let pull = update(&mut f);
    said(&mut f.app, pull, Said::Done(Ok(())));
    f.has(" READY ");

    let resolved = format!(r#"{},"resolved":true"#, posted("done"));
    let done = comment("done", 1, "pub fn flags(x: u8) {}", "", &resolved);
    let mut f = Fixture::discussed(&[done], (160, 50));
    f.has("every posted comment is resolved");
    let pull = update(&mut f);
    f.settle();
    f.lacks("every posted comment is resolved");
    said(&mut f.app, pull, Said::Done(Ok(())));
    f.has("every posted comment is resolved");
    f.app.event(changed());
    f.settle();
    f.lacks("every posted comment is resolved");
}
