use super::super::summary::pages::{self, Story};
use super::decisions::{DONE, SAYS, raises};
use super::readers::{ends, folder};
use super::summary::prompt_of;
use super::*;
use crate::review::groups::walkthrough::{Of, Which};

const WHAT: &str = r#"{"what":"Adding two large numbers now says when they don't fit."}"#;

/// A page titled `title` about `changes`, each as JSON.
fn page(title: &str, changes: &str) -> String {
    format!(
        r#"{{"page":{{"title":"{title}","line":"What {title} is.","text":"It's about {title}.","changes":[{changes}]}}}}"#
    )
}

/// A walkthrough of the whole change that somebody wrote, as `run` a run did
/// or not.
fn kept_before(f: &Fixture, run: bool) -> (Of, Walkthrough) {
    let of = Of::new(&f.repo(), (&Revisions::default(), false), None);
    let written = Walkthrough {
        run,
        ..of_file("src/sum.rs")
    };
    let file = f.0.path().join(".git/dffy/walkthrough.json");
    kept::put(&file, "branch main", &written).expect("kept");
    assert_eq!(of.read(), Ok(Some(written.clone())));
    (of, written)
}

fn titles(walkthrough: &Walkthrough) -> Vec<&str> {
    let pages = walkthrough.pages.iter();
    pages.map(|page| page.title.as_str()).collect()
}

/// Each change of a page, by its words.
fn names(walkthrough: &Walkthrough, page: usize) -> Vec<String> {
    let names = walkthrough.pages[page].changes.iter();
    names.map(walkthrough::Name::words).collect()
}

/// What's asked besides the decisions: of the one reader there is, of one of
/// several, and of the last, which writes the person's pages from theirs, by
/// what the change was asked to do and its authors say of it.
#[test]
fn what_is_asked_for_pages() {
    insta::assert_snapshot!("one_reader", pages::ask(true));
    insta::assert_snapshot!("one_of_several", pages::ask(false));
    let f = Fixture::large(2);
    git(
        f.0.path(),
        &[
            "commit",
            "-qam",
            "feat: calls\n\nSo that people can be called.",
        ],
    );
    let mut grouping = Grouping::default();
    let reading = grouping.summarize(1, f.subject(), None);
    let reading = reading.unwrap_or_else(|e| panic!("{e:?}"));
    let reading = reading.with(Vec::new(), Some("Let me call people.".to_owned()), None);
    let (first, _) = grouping.ask(1, reading.prepare(&f.repo(), f.committed()));
    grouping.said(1, claude());
    let mut asks = vec![first.expect("a reader")];
    asks.extend(grouping.take_asks());
    let asks: Vec<&Ask> = asks.iter().step_by(2).collect();
    for (ask, of) in asks.into_iter().zip(["calls", "`mod.rs`"]) {
        let path = format!(r#"{{"path":"{}/mod.rs"}}"#, folder(ask));
        ends(&mut grouping, ask, &[SAYS, WHAT, &page(of, &path), DONE]);
    }
    let [last] = grouping.take_asks().try_into().expect("one more");
    insta::assert_snapshot!("the_last", prompt_of(&last));
}

/// The first read of a share is asked for pages after all that both are
/// asked, whose words are the same.
#[test]
fn only_the_first_read_is_asked_for_pages() {
    let f = Fixture::new();
    let mut grouping = Grouping::default();
    let first = f.summarize(&mut grouping, 1);
    let [second] = grouping.take_asks().try_into().expect("the other read");
    let (first, second) = (prompt_of(&first), prompt_of(&second));
    assert_eq!(first.strip_prefix(second), Some(&*pages::ask(true)));
    assert!(!second.contains("page"), "{second}");
}

/// One reader's pages are the walkthrough, with no more asked. What it names
/// that isn't there is left out and counted, with what the rest of the pages
/// keep.
#[test]
fn one_readers_pages_are_the_walkthrough() {
    let f = Fixture::new();
    let mut grouping = Grouping::default();
    f.summarize(&mut grouping, 1);
    grouping.said(1, claude());
    grouping.take_asks();
    let sums = page(
        "Sums",
        r#"{"path":"src/sum.rs","lines":"3-6"},{"path":"src/gone.rs"},{"path":"src/sum.rs","lines":"90-91"}"#,
    );
    let sums = sums.replace(
        "]}}",
        r#"],"diagram":{"boxes":[{"label":"a","path":"b"}]}}}"#,
    );
    let lines = [
        SAYS,
        &raises("API", "8-10"),
        WHAT,
        &sums,
        &page("Nothing", r#"{"path":"src/gone.rs"}"#),
        r#"{"page":{"title":"No words"}}"#,
        &page("All of it", r#"{"path":"src/"}"#),
        DONE,
    ];
    let (none, _) = grouping.said(1, answered(&lines.join("\n")));
    assert!(none.is_none(), "the other read");
    let other = [SAYS, &page("Not asked", r#"{"path":"src/sum.rs"}"#), DONE];
    let (taking, _) = grouping.said(twin(1), answered(&other.join("\n")));
    assert!(grouping.take_asks().is_empty(), "nothing to join");
    let said = grouping.taken(1, taking.expect("all").take());
    let words = "claude read the change · not used: 1 part that can't be read, 1 part about nothing in the diff, 3 changes that can't be found in the diff, 1 diagram that can't be drawn";
    assert_eq!(said[0], Effect::Say(words.to_owned()));
    let of = Of::new(&f.repo(), (&Revisions::default(), false), None);
    let kept = of.read().expect("reads").expect("kept");
    assert_eq!(grouping.walkthrough().map(|of| &**of), Some(&kept));
    assert_eq!(
        (kept.agent.as_str(), kept.wrote, kept.run),
        ("claude", false, true)
    );
    assert_eq!(
        kept.what,
        "Adding two large numbers now says when they don't fit."
    );
    assert_eq!(titles(&kept), ["Sums", "All of it"]);
    // Lines that are all of a definition are it, which stays after an edit.
    assert_eq!(names(&kept, 0), ["function:checked_sum in src/sum.rs"]);
    assert_eq!(names(&kept, 1), ["src/"]);
    assert_eq!(
        grouping
            .summary()
            .and_then(|of| of.raised())
            .map(<[_]>::len),
        Some(1)
    );
}

/// With no page of use there's no walkthrough: what's decided stands, and
/// it's said. What a run wrote before stays.
#[test]
fn no_pages_leave_what_there_was() {
    let f = Fixture::new();
    let mut grouping = Grouping::default();
    let api = raises("API", "8-10");
    f.summarize(&mut grouping, 1);
    let bad = page("Sums", r#"{"path":"src/gone.rs"}"#);
    let said = taken(&mut grouping, 1, &[SAYS, &api, &bad, DONE].join("\n"));
    let Effect::Say(words) = &said[0] else {
        panic!("{said:?}");
    };
    assert!(words.ends_with("no parts to read it by"), "{words}");
    assert!(grouping.walkthrough().is_none());
    let decisions = grouping.summary().and_then(|of| of.raised());
    assert_eq!(decisions.map(<[_]>::len), Some(1));

    let (of, before) = kept_before(&f, true);
    grouping.walk(Some(before.clone()));
    f.summarize(&mut grouping, 2);
    taken(&mut grouping, 2, &[SAYS, DONE].join("\n"));
    assert_eq!(of.read(), Ok(Some(before)));
}

/// What the change's author wrote, or any other with a command, is never
/// replaced by a run, which isn't asked for pages then. What a run wrote is.
#[test]
fn a_run_replaces_only_a_runs_pages() {
    let f = Fixture::new();
    let sums = page("Sums", r#"{"path":"src/sum.rs"}"#);
    let answer = [SAYS, WHAT, &sums, DONE].join("\n");
    for run in [false, true] {
        let (of, before) = kept_before(&f, run);
        let mut grouping = Grouping::default();
        grouping.walk(Some(before.clone()));
        assert_eq!(grouping.writes_pages(), run);
        let ask = f.summarize(&mut grouping, 1);
        let asked = prompt_of(&ask).contains("write the pages that the person reads");
        assert_eq!(asked, run);
        taken(&mut grouping, 1, &answer);
        let kept = of.read().expect("reads").expect("kept");
        assert_eq!(kept == before, !run);
        assert_eq!(grouping.walkthrough().map(|of| &**of), Some(&kept));
    }
    // One written while the run went stays, though the run wrote some.
    let (_, before) = kept_before(&f, true);
    let mut grouping = Grouping::default();
    grouping.walk(Some(before));
    f.summarize(&mut grouping, 1);
    let (of, meanwhile) = kept_before(&f, false);
    taken(&mut grouping, 1, &answer);
    assert_eq!(of.read(), Ok(Some(meanwhile)));
}

/// What several wrote is joined by the last ask, which may reorder and word
/// anew, and adds no change that a reader didn't name. It's the one ask that
/// there is, with the decisions or without.
#[test]
fn the_last_ask_joins_the_pages() {
    let f = Fixture::large(2);
    let mut grouping = Grouping::default();
    let asks = f.readers(&mut grouping, 1);
    let folders: Vec<&str> = asks.iter().map(folder).collect();
    for (ask, folder) in asks.iter().zip(&folders) {
        let one = page(
            &format!("One of {folder}"),
            &format!(r#"{{"path":"{folder}/mod.rs","lines":"2-4"}}"#),
        );
        let two = page(
            &format!("Two of {folder}"),
            &format!(r#"{{"path":"{folder}/"}}"#),
        );
        let taking = ends(&mut grouping, ask, &[SAYS, &one, &two, DONE]);
        assert!(taking.is_none(), "not yet");
    }
    let [last] = grouping.take_asks().try_into().expect("one more");
    assert_eq!(
        grouping.summary_state(),
        State::Asking("claude is putting the parts together, from 4 drafts…".to_owned())
    );
    assert!(!prompt_of(&last).contains("call();"), "no code");
    let text = r#"{"what":"Calls are made.","pages":[{"of":[3,1],"title":"Calls","line":"Both call.","text":"They call."},{"of":[2],"changes":[{"path":"other.rs"}]},{"of":[2,9]}]}"#;
    let (taking, _) = grouping.said(last.id, answered(text));
    let said = grouping.taken(last.id, taking.expect("all").take());
    let words = "claude read the change · not used: 1 part left out";
    assert_eq!(said[0], Effect::Say(words.to_owned()));
    let of = grouping.walkthrough().expect("one");
    assert_eq!(of.what, "Calls are made.");
    let two = format!("Two of {}", folders[0]);
    assert_eq!(titles(of), ["Calls", &two]);
    let lines = |folder: &str| format!("lines 2-4 of {folder}/mod.rs");
    assert_eq!(names(of, 0), [lines(folders[1]), lines(folders[0])]);
    assert_eq!(names(of, 1), [format!("{}/", folders[0])]);
}

/// What several wrote is none of the change's pages until the last ask
/// answers, also when the run is stopped before that.
#[test]
fn drafts_are_no_pages() {
    let f = Fixture::large(2);
    let mut grouping = Grouping::default();
    for ask in f.readers(&mut grouping, 1) {
        let path = format!(r#"{{"path":"{}/mod.rs"}}"#, folder(&ask));
        ends(&mut grouping, &ask, &[SAYS, &page("Mine", &path), DONE]);
        assert!(grouping.walkthrough().is_none());
    }
    let (id, taking) = grouping.stop().0.expect("something to take");
    grouping.taken(id, taking.take());
    assert!(grouping.summary().is_some() && grouping.walkthrough().is_none());
    let of = Of::new(&f.repo(), (&Revisions::default(), false), None);
    assert_eq!(of.read(), Ok(None));
}

/// When the last ask says nothing of use, the pages are as the readers wrote
/// them, in the readers' order, at most as many as there can be.
#[test]
fn pages_stay_as_they_are_without_the_last_ask() {
    let f = Fixture::large(2);
    let mut grouping = Grouping::default();
    let asks = f.readers(&mut grouping, 1);
    for (n, ask) in asks.iter().enumerate() {
        let path = format!(r#"{{"path":"{}/mod.rs"}}"#, folder(ask));
        let pages: Vec<String> = (0..5)
            .map(|i| page(&format!("Page {n}{i}"), &path))
            .collect();
        let mut lines = vec![SAYS];
        lines.extend(pages.iter().map(String::as_str));
        lines.push(DONE);
        ends(&mut grouping, ask, &lines);
    }
    let [last] = grouping.take_asks().try_into().expect("one more");
    let failed = Said::Answered(Err("it has no time left".to_owned()));
    let (taking, _) = grouping.said(last.id, failed);
    grouping.taken(1, taking.expect("all the same").take());
    let of = grouping.walkthrough().expect("one");
    assert_eq!(
        titles(of),
        [
            "Page 00", "Page 01", "Page 02", "Page 03", "Page 04", "Page 10", "Page 11"
        ]
    );
}

/// A run again of what changed writes pages of that alone, and what an
/// earlier run wrote of the rest is joined with them.
#[test]
fn pages_of_the_rest_stay_on_a_run_again() {
    let f = Fixture::large(3);
    let mut grouping = Grouping::default();
    let asks = f.readers(&mut grouping, 1);
    let folders: Vec<&str> = asks.iter().map(folder).collect();
    let about = |folder: &str| page(folder, &format!(r#"{{"path":"{folder}/mod.rs"}}"#));
    for ask in &asks {
        let page = about(folder(ask));
        ends(&mut grouping, ask, &[SAYS, &page, DONE]);
    }
    let [last] = grouping.take_asks().try_into().expect("one more");
    let (taking, _) = grouping.said(last.id, answered(r#"{"pages":[1,2,3]}"#));
    grouping.taken(1, taking.expect("all").take());
    assert_eq!(titles(grouping.walkthrough().expect("one")), folders);

    f.call(folders[1], 4990);
    let first = f.summarize(&mut grouping, 2);
    grouping.said(2, claude());
    grouping.take_asks();
    let lines = [
        &*page("Anew", &format!(r#"{{"path":"{}/"}}"#, folders[1])),
        DONE,
    ]
    .join("\n");
    grouping.said(first.id, answered(&lines));
    grouping.said(twin(first.id), answered(DONE));
    let [last] = grouping.take_asks().try_into().expect("one more");
    let prompt = prompt_of(&last);
    for title in [folders[0], folders[2], "Anew"] {
        assert!(prompt.contains(&format!(". {title}\n")), "{prompt}");
    }
    assert!(!prompt.contains(&format!(". {}\n", folders[1])), "{prompt}");
    let (taking, _) = grouping.said(last.id, answered(r#"{"pages":[1,3,2]}"#));
    grouping.taken(2, taking.expect("all").take());
    let of = grouping.walkthrough().expect("one");
    assert_eq!(titles(of), [folders[0], "Anew", folders[2]]);
}

/// A run again whose reader fails, is stopped at its turns or writes no
/// pages has none for what it read: those there were stay, all of them.
#[test]
fn pages_stay_when_a_run_again_has_not_all() {
    let f = Fixture::large(2);
    let mut grouping = Grouping::default();
    let about = |folder: &str| page(folder, &format!(r#"{{"path":"{folder}/mod.rs"}}"#));
    for ask in &f.readers(&mut grouping, 1) {
        ends(&mut grouping, ask, &[SAYS, &about(folder(ask)), DONE]);
    }
    let [last] = grouping.take_asks().try_into().expect("one more");
    let (taking, _) = grouping.said(last.id, answered(r#"{"pages":[1,2]}"#));
    grouping.taken(1, taking.expect("all").take());
    let before = Walkthrough::clone(grouping.walkthrough().expect("one"));

    let anew = [&*page("Anew", r#"{"path":"a/"}"#), DONE].join("\n");
    let cut = "its parts, as it didn't finish";
    let runs = [
        (Err("it has no time left".to_owned()), false, cut),
        (Ok(anew), true, cut),
        (
            Ok(DONE.to_owned()),
            false,
            "its parts, as some of the change has none",
        ),
    ];
    for (id, (answer, out_of_turns, why)) in (2..).zip(runs) {
        f.call("a", 4980 + usize::try_from(id).expect("small"));
        let first = f.summarize(&mut grouping, id);
        grouping.said(id, claude());
        grouping.take_asks();
        if out_of_turns {
            grouping.out_of_turns(first.id);
        }
        let answer = answer.map_or_else(|why| Said::Answered(Err(why)), |text| answered(&text));
        grouping.said(first.id, answer);
        let (mut taking, _) = grouping.said(twin(first.id), answered(DONE));
        if let Ok([last]) = <[Ask; 1]>::try_from(grouping.take_asks()) {
            taking = grouping.said(last.id, answered(r#"{"pages":[1,2]}"#)).0;
        }
        let said = grouping.taken(id, taking.expect("all").take());
        assert_eq!(grouping.walkthrough().map(|of| &**of), Some(&before));
        let Effect::Say(words) = &said[0] else {
            panic!("{said:?}");
        };
        assert!(words.ends_with(&format!("not used: {why}")), "{words}");
    }
}

/// Two readers that call a page the same wrote one page, in the first one's
/// words.
#[test]
fn pages_of_one_title_are_one() {
    let f = Fixture::large(2);
    let mut grouping = Grouping::default();
    let asks = f.readers(&mut grouping, 1);
    let path = |ask| format!(r#"{{"path":"{}/mod.rs"}}"#, folder(ask));
    let more = page("More", &path(&asks[1]));
    for ask in &asks {
        let calls = page("Calls", &path(ask)).replace("It's about", folder(ask));
        ends(&mut grouping, ask, &[SAYS, &calls, &more, DONE]);
    }
    let [last] = grouping.take_asks().try_into().expect("one more");
    let (taking, _) = grouping.said(last.id, answered("No."));
    grouping.taken(1, taking.expect("all the same").take());
    let of = grouping.walkthrough().expect("one");
    assert_eq!(titles(of), ["Calls", "More"]);
    let named = |ask| format!("{}/mod.rs", folder(ask));
    assert_eq!(names(of, 0), [named(&asks[0]), named(&asks[1])]);
    assert!(of.pages[0].text.starts_with(folder(&asks[0])));
}

/// With no pages to keep for the rest, a run again that writes some reads all
/// of the change: those of what changed since would be taken for all of it.
#[test]
fn a_run_again_without_pages_reads_it_all() {
    let f = Fixture::large(3);
    let mut grouping = Grouping::default();
    let asks = f.readers(&mut grouping, 1);
    let ended = asks
        .iter()
        .map(|ask| ends(&mut grouping, ask, &[SAYS, DONE]));
    let taking = ended.last().flatten().expect("all");
    grouping.taken(1, taking.take());
    assert!(grouping.summary().is_some() && grouping.walkthrough().is_none());

    f.call("a", 4990);
    let first = f.summarize(&mut grouping, 2);
    grouping.said(2, claude());
    let asks = 1 + grouping.take_asks().len();
    assert_eq!(asks, 6, "two reads of each of three shares");
    assert!(!prompt_of(&first).contains("was read before"));
}

/// A piece has pages of its own, kept beside the change's. What somebody
/// wrote of the whole change is shown over them.
#[test]
fn a_piece_has_its_own_pages() {
    let f = Fixture::new();
    let piece = f.subject().piece(&["src/sum.rs".into()]);
    let mut grouping = Grouping::default();
    let reading = grouping.summarize(1, piece.clone(), None);
    let reading = reading.unwrap_or_else(|e| panic!("{e:?}"));
    grouping.ask(1, reading.prepare(&f.repo(), f.diff()));
    let sums = page("Sums", r#"{"path":"src/sum.rs"}"#);
    taken(&mut grouping, 1, &[SAYS, WHAT, &sums, DONE].join("\n"));
    let kept = piece.kept_pages().expect("reads").expect("kept");
    assert_eq!(grouping.walkthrough().map(|of| &**of), Some(&kept));
    assert!(grouping.shows_pages_of_piece());
    let whole = Of::new(&f.repo(), (&Revisions::default(), false), None);
    assert_eq!(whole.read(), Ok(None));

    grouping.turn_to(f.subject());
    assert!(grouping.walkthrough().is_none(), "it's the piece's");
    let (_, authors) = kept_before(&f, false);
    grouping.walk(Some(authors.clone()));
    grouping.turn_to(piece);
    grouping.show_pages(Some(kept));
    assert_eq!(grouping.walkthrough().map(|of| &**of), Some(&authors));
}

/// The last answer's pages are by the numbers it was given, each of them
/// once, and its words are used where they're words.
#[test]
fn a_story_is_of_the_pages_there_are() {
    for (text, read) in [
        ("No.", false),
        (r#"{"pages":[]}"#, false),
        (r#"{"pages":[0,4,"1"]}"#, false),
        (r#"{"order":[1]} {"pages":[{"of":[3]},1]}"#, true),
    ] {
        assert_eq!(Story::read(text, 3).is_some(), read, "{text}");
    }
}

/// What a page names is looked for in the change as the command does, so a
/// folder nothing changed in is none, and one that's there is.
#[test]
fn a_page_may_name_a_folder() {
    let f = Fixture::new();
    let mut grouping = Grouping::default();
    f.summarize(&mut grouping, 1);
    let all = page("All", r#"{"path":"src/"},{"path":"docs/"}"#);
    taken(&mut grouping, 1, &[SAYS, &all, DONE].join("\n"));
    let of = grouping.walkthrough().expect("one");
    let which: Vec<&Which> = of.pages[0].changes.iter().map(|name| &name.which).collect();
    assert_eq!(which, [&Which::Folder]);
}
