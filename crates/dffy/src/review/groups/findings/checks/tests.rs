use super::*;

fn names(all: &[Wanted]) -> Vec<&str> {
    all.iter().map(|of| of.name.as_str()).collect()
}

/// Everything comes first, then the five, then the user's, of which one with
/// the name of one of these takes its place, and a sentence is its own name.
#[test]
fn the_users_checks_are_listed_after_dffys() {
    let none = choices(&[]);
    assert_eq!(
        names(&none),
        [
            "everything",
            "wrong",
            "unsafe",
            "slow",
            "untested",
            "simpler"
        ]
    );
    let own = [
        "everything: /code-review high",
        "dead code: /deadcode",
        "check that every query filters by company",
        "/security: high",
        "",
    ];
    let all = choices(&own.map(str::to_owned));
    assert_eq!(
        names(&all)[6..],
        [
            "dead code",
            "check that every query filters by company",
            "/security: high"
        ]
    );
    assert_eq!(all[0].says.as_deref(), Some("/code-review high"));
    assert_eq!(all[6].says.as_deref(), Some("/deadcode"));
    assert!(all[0].answers_asked() && all[1].answers_asked() && !all[2].answers_asked());
}

/// What an answer reports is found wherever its JSON is in it, what can't be
/// used of it is counted, and one with none says nothing at all.
#[test]
fn an_answers_lines_are_found_in_it() {
    let one =
        r#"{"path":"a.rs","start":1,"check":"wrong","says":"S.","because":"B.","known":"ran"}"#;
    let answer = format!(
        "## Review\n\nIt calls `fn a() {{ b }}`.\n\n```json\n{one}\n{{\"asked\":\"A\",\"state\":\"done\"}}\n{{\"check\":\"slow\"}}\n```\n"
    );
    let told = Told::read(&answer);
    assert_eq!(
        (told.report.findings.len(), told.report.asked.len()),
        (1, 1)
    );
    assert!(told.ended);
    assert_eq!(told.dropped(), ["1 line with a part missing"]);
    let listed = Told::read(&format!("{{\"findings\":[{one},\n{one}]}}"));
    assert_eq!(listed.report.findings.len(), 2);
    assert!(Told::read(r#"Nothing. {"findings":[]}"#).ended);
    assert!(!Told::read("I changed nothing.").ended);
}

fn ran(what: &str, files: &[(&str, u64)]) -> Ran {
    Ran {
        what: what.to_owned(),
        part: None,
        by: "claude".to_owned(),
        at: "2026-12-20T10:00:00Z".to_owned(),
        took: None,
        files: (files.iter())
            .map(|&(path, hash)| (path.to_owned(), hash))
            .collect(),
        left_out: HashMap::new(),
        dropped: Vec::new(),
    }
}

/// One of what changed since alone leaves the other files as they were
/// checked, and the last check is the last made.
#[test]
fn a_check_of_what_changed_adds_to_the_one_before() {
    let mut checked = Checked {
        turned_down: Some("a new host".to_owned()),
        ..Checked::default()
    };
    let asked = |rows: &[(Answer, &str)]| AskedFor {
        by: "claude".to_owned(),
        from: From::Prompts,
        rows: rows.iter().map(|&(of, says)| row(of, says)).collect(),
    };
    let before = asked(&[(Answer::Missing, "A"), (Answer::Done, "B")]);
    let all = ran("everything", &[("a", 1), ("b", 1)]);
    checked.take_in(Some(all), Some(before), false);
    checked.take_in(Some(ran("unsafe", &[("a", 1)])), None, false);
    let since = asked(&[(Answer::Done, "A"), (Answer::Missing, "B")]);
    let again = ran("everything", &[("b", 2)]);
    checked.take_in(Some(again), Some(since), true);
    let whats: Vec<&str> = checked.runs.iter().map(|ran| ran.what.as_str()).collect();
    assert_eq!(whats, ["unsafe", "everything"]);
    let last = checked.last().expect("there");
    assert_eq!((last.files["a"], last.files["b"]), (1, 2));
    let both = asked(&[(Answer::Done, "A"), (Answer::Done, "B")]);
    assert_eq!(checked.asked, Some(both), "B is done in what wasn't read");
    assert!(checked.turned_down.is_some());
}

/// Of what several read, each some of the files, something is missing only
/// where none of them found it.
#[test]
fn what_one_reader_misses_another_may_have() {
    let says = |answer, asked: &str| Answered {
        answer,
        asked: asked.to_owned(),
        missing: None,
        place: None,
    };
    let all = vec![
        says(Answer::Missing, "A"),
        says(Answer::Missing, "B"),
        says(Answer::Missing, "only here"),
        says(Answer::Done, "a"),
        says(Answer::Missing, "B"),
    ];
    let (out, unsure) = settled(all.clone(), Some(2));
    assert_eq!(out, [says(Answer::Done, "a"), says(Answer::Missing, "B")]);
    assert_eq!(unsure, 1);
    let (out, unsure) = settled(all, None);
    assert_eq!(out, [says(Answer::Done, "a")], "another didn't finish");
    assert_eq!(unsure, 2);
}

fn row(answer: Answer, says: &str) -> Raised {
    Raised::other(
        Kind::Asked(answer),
        (format!("asked {says}"), "claude".to_owned()),
        (says.to_owned(), None),
        Vec::new(),
    )
}

/// What's kept reads back the same.
#[test]
fn what_was_checked_is_the_same_once_kept() {
    let checked = Checked {
        runs: vec![Ran {
            part: Some("Paying back".to_owned()),
            left_out: HashMap::from([("b.lock".to_owned(), LeftOut::Lock)]),
            dropped: vec!["1 line".to_owned()],
            ..ran("unsafe", &[("a", u64::MAX)])
        }],
        asked: Some(AskedFor {
            by: "claude".to_owned(),
            from: From::Description,
            rows: vec![row(Answer::Missing, "A"), row(Answer::Done, "B")],
        }),
        turned_down: Some("a new host".to_owned()),
    };
    let value = kept::object(checked.fields());
    assert_eq!(Checked::decode(&value), Some(checked));
}

/// A skill goes first as it's written, then what it's to report and how. A
/// check alone asks for that and no other, and only one that's to say what
/// of what was asked for is done is told how.
#[test]
fn a_request_says_what_to_check_and_how_to_report_it() {
    let all = choices(&["dead code: /deadcode".to_owned()]);
    let whole = request::review(&all[0]);
    insta::assert_snapshot!(format!("{}[the change]\n\n{}", whole.top, whole.end));
    let slow = request::review(&all[3]);
    assert!(slow.top.contains("- `slow`:") && !slow.top.contains("- `unsafe`:"));
    assert!(!slow.end.contains("asked"));
    let skill = request::review(&all[6]);
    assert!(skill.top.starts_with("/deadcode\n\n"), "{}", skill.top);
    assert!(skill.top.contains("change nothing"));
}

/// The line for a session says what to do on one line, with the command last.
#[test]
fn a_check_handed_over_is_a_line() {
    let all = choices(&["dead code: /deadcode".to_owned()]);
    let part = Wanted {
        part: Some(Part {
            title: Some("Paying back".to_owned()),
            paths: vec!["a.rs".to_owned(), "b.rs".to_owned()],
        }),
        ..all[2].clone()
    };
    let command = "dffy findings apply --checked unsafe --as <your name> -- a.rs b.rs";
    let left = ["Pay back".to_owned(), "Tell them".to_owned()];
    insta::assert_snapshot!(request::handed(&part, (true, &left), command), @r#"Review the change dffy shows for what's unsafe, report what you find and change nothing. Review only the files after -- in the command below. An earlier review says this was asked for and not done yet, in its words: "Pay back", "Tell them". Say of each whether these files do it now. Read "Review a change" in dffy agents show, and give what you found with this command as it is, with your name in it, which reads it on stdin: dffy findings apply --checked unsafe --as <your name> -- a.rs b.rs"#);
    let skill = request::handed(&all[6], (false, &[]), command);
    assert!(
        skill.starts_with("/deadcode · Do that on the change"),
        "{skill}"
    );
}
