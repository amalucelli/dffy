use super::*;

const ONE: &str = r#"{"path":"src/a.rs","start":3,"end":4,"check":"wrong","says":"It drops the last row.","because":"The last order is never sent.","known":"ran"}"#;

fn one() -> Given {
    read(ONE.as_bytes()).expect("reads").findings.remove(0)
}

/// A list, an object with `findings` and an object a line are the same.
#[test]
fn findings_are_read_however_they_are_listed() {
    let given = one();
    assert_eq!(given.place.words(), "src/a.rs:3-4");
    assert_eq!(given.finding.harm, Harm::Wrong, "without one");
    assert!(given.finding.holds());
    let twice = [given.clone(), Given { at: 2, ..given }];
    for input in [
        format!("[{ONE},{ONE}]"),
        format!("{{\"findings\":[{ONE},{ONE}]}}"),
        format!("{ONE}\n\n{ONE}\n"),
    ] {
        let read = read(input.as_bytes()).expect("reads");
        assert_eq!(read.findings, twice, "{input}");
    }
    assert_eq!(read(b"[]"), Ok(Report::default()), "nothing found");
}

/// What was asked for is read among the findings, told by a field of its own.
#[test]
fn what_was_asked_for_is_answered_among_them() {
    let part = r#"{"asked":"Pay back an order","state":"part","missing":"Cards.","path":"src/a.rs","start":1}"#;
    let missing = r#"{"asked":"Tell the customer","state":"missing"}"#;
    let report = read(format!("{ONE}\n{part}\n{missing}").as_bytes()).expect("reads");
    assert_eq!(report.findings.len(), 1);
    let [part, missing] = &report.asked[..] else {
        panic!("{report:?}");
    };
    assert_eq!(part.answer, Answer::Part);
    assert_eq!(part.missing.as_deref(), Some("Cards."));
    assert_eq!(
        part.place.as_ref().map(Place::words).as_deref(),
        Some("src/a.rs:1")
    );
    assert_eq!((missing.answer, &missing.place), (Answer::Missing, &None));
    let bad = read(br#"{"asked":"A","state":"half"}"#).expect_err("refused");
    assert_eq!(
        bad,
        ["finding 1: `state` must be done, part, missing or extra"]
    );
}

/// What an agent's answer has too long, or with a field that says nothing,
/// is made to fit, and how it's known is never made out surer.
#[test]
fn an_answer_is_made_to_fit() {
    let long = ONE
        .replace("It drops", &"x ".repeat(MAX_SAYS))
        .replace(r#""known":"ran""#, r#""known":"sure","severity":"high""#);
    let value = json::parse(long.as_bytes()).expect("JSON");
    assert!(given(1, &value).is_err());
    let fits = given(1, &tidied(&value)).expect("fits");
    assert_eq!(fits.says.chars().count(), MAX_SAYS);
    assert_eq!(fits.finding.known, Known::Suspects);
}

/// All that's wrong is said at once, each by its finding's number.
#[test]
fn every_problem_is_said_with_its_number() {
    let bad = r#"{"path":"a","start":4,"end":3,"check":"wrong","says":"","because":"x","known":"sure","harm":"huge","line":1}"#;
    let problems = read(format!("[{ONE},{bad}]").as_bytes()).expect_err("refused");
    assert_eq!(
        problems,
        [
            "finding 2: there's no field `line`: path, side, start, end, check, says, because, \
             harm, known",
            "finding 2: `end` is before `start`",
            "finding 2: needs `says`, some text",
            "finding 2: `harm` must be loses, wrong or minor",
            "finding 2: `known` must be ran, traced or suspects",
        ]
    );
    let long = ONE.replace("It drops", &"x".repeat(MAX_SAYS));
    let problems = read(long.as_bytes()).expect_err("refused");
    assert_eq!(
        problems,
        ["finding 1: `says` has 214 characters: at most 200"]
    );
    let lines = read(format!("{ONE}\nnot json\n").as_bytes()).expect_err("refused");
    assert!(lines[0].starts_with("line 2: that isn't JSON"), "{lines:?}");
}

/// A check that isn't one of the five keeps its name, and holds nothing.
#[test]
fn a_check_may_have_a_name_of_its_own() {
    let own = ONE.replace("\"wrong\"", "\"Dead Code\"");
    let given = read(own.as_bytes()).expect("reads").findings.remove(0);
    assert_eq!(given.finding.check, Check::Other("dead code".to_owned()));
    assert!(!given.finding.holds());
}

#[test]
fn a_finding_is_the_same_once_kept() {
    let finding = Finding {
        also: vec!["codex".to_owned()],
        ..one().finding
    };
    assert_eq!(Finding::from_value(&finding.to_value()), Ok(finding));
}

/// What the agent that had it to fix answered last is what came of it, and
/// nothing more once the user said more.
#[test]
fn what_came_of_a_fix_is_how_its_answer_starts() {
    let root = Comment {
        purpose: Some(Purpose::Fix),
        author: "claude".to_owned(),
        ..Comment::default()
    };
    let yours = Comment::default();
    let says = |text: &str| Comment {
        author: "codex".to_owned(),
        text: text.to_owned(),
        ..Comment::default()
    };
    for (text, came) in [
        (
            "**Fixed, with a test.** It kept one.",
            Some(Outcome::Tested),
        ),
        ("Fixed: the bound was off.", Some(Outcome::Fixed)),
        ("Not so. The caller checks.", Some(Outcome::NotSo)),
        ("Couldn\u{2019}t tell: no tests", Some(Outcome::Unclear)),
        ("I looked at it.", None),
        ("Fixedly so", None),
    ] {
        let answer = says(text);
        assert_eq!(Outcome::of(&[&root, &yours, &answer]), came, "{text}");
        assert_eq!(Outcome::of(&[&root, &yours, &answer, &yours]), None);
    }
    let note = Comment {
        purpose: Some(Purpose::Note),
        ..root
    };
    assert_eq!(Outcome::of(&[&note, &yours, &says("Fixed")]), None);
}

/// Only what happens can be made to happen first.
#[test]
fn a_fix_is_asked_to_prove_it_first() {
    let finding = one().finding;
    assert!(asks(&finding, true).contains("write one that fails because of it"));
    assert!(!asks(&finding, false).contains("fails"));
    let simpler = Finding {
        check: Check::Simpler,
        ..finding
    };
    let asks = asks(&simpler, true);
    assert!(!asks.contains("fails") && !asks.contains("with a test"));
    assert!(asks.contains("change nothing"));
}
