use super::super::decisions::raised::{Agreed, Raised};
use super::super::decisions::{Agreement, Headline, Kind, MOST, Needs, Sheet};
use super::super::summary::order::{self, Order};
use super::decisions::{DONE, SAYS, stakes};
use super::summary::prompt_of;
use super::*;

/// A decision with `stake` at stake that says `says`, of `lines` of the
/// one file there is.
fn raised(stake: &str, lines: &str, says: &str) -> String {
    format!(
        r#"{{"decision":{{"stake":"{stake}","says":"{says}","proof":[{{"path":"src/sum.rs","lines":"{lines}"}}]}}}}"#
    )
}

/// Run `id` of the one file there is, its first read saying `one` and the
/// other `other`: what's to take, or else the ask that puts it in order.
fn read_twice(
    f: &Fixture,
    grouping: &mut Grouping,
    id: u64,
    [one, other]: [&[&str]; 2],
) -> (Option<Taking>, Option<Ask>) {
    f.summarize(grouping, id);
    grouping.said(id, claude());
    let mut taking = None;
    for (id, lines) in [(id, one), (twin(id), other)] {
        grouping.opened(id, vec!["src/sum.rs".to_owned()]);
        taking = grouping.said(id, answered(&lines.join("\n"))).0;
    }
    let order = grouping
        .take_asks()
        .into_iter()
        .find(|ask| ask.id >> 32 == 2);
    (taking, order)
}

fn reads(sheet: &Sheet) -> Vec<(&str, Agreement)> {
    let decisions = sheet.decisions.iter();
    decisions
        .map(|of| (of.stake.as_str(), of.reads.clone()))
        .collect()
}

/// What both reads raise, by the rule that tells one said again, is raised
/// by both, and goes before what one alone does. That's kept.
#[test]
fn what_both_reads_raise_goes_first() {
    let f = Fixture::new();
    let mut grouping = Grouping::default();
    let (cost, api) = (
        raised("cost", "8-9", "It costs."),
        raised("API", "2-3", "It breaks."),
    );
    let (taking, order) = read_twice(
        &f,
        &mut grouping,
        1,
        [&[SAYS, &cost, &api, DONE], &[SAYS, &api, DONE]],
    );
    assert!(order.is_none(), "nothing to tell apart");
    grouping.taken(1, taking.expect("both ended").take());
    for grouping in [&grouping, &f.opens()] {
        let sheet = f.sheet(grouping);
        let both = [("API", Agreement::Both), ("cost", Agreement::One)];
        assert_eq!(reads(&sheet), both);
    }
}

/// Where the two reads say one thing in other words, or two things of the
/// same code, the ask that puts them in order says which say the opposite.
/// That's one decision to make, with both sentences.
#[test]
fn what_the_reads_say_the_opposite_of_is_one_decision() {
    let f = Fixture::new();
    let mut grouping = Grouping::default();
    let kept = raised("existing users", "2-3", "Old totals are kept.");
    let lost = raised("existing users", "2-3", "Old totals are thrown away.");
    let safe = raised("security", "5", "Nobody else can read it.");
    let open = raised("customer data", "5", "Anyone can read it.");
    let (taking, order) = read_twice(
        &f,
        &mut grouping,
        1,
        [&[SAYS, &kept, &safe, DONE], &[SAYS, &lost, &open, DONE]],
    );
    assert!(taking.is_none(), "not yet");
    let order = order.expect("an ask that puts them in order");
    let prompt = prompt_of(&order);
    for text in [
        "1. existing users (harm 3 of 5, raised by both reads)",
        "  The other read says: Old totals are thrown away.",
        "2. security (harm 3 of 5, raised by one read)",
        "3. customer data (harm 3 of 5, raised by one read)",
        "\"opposite\"",
    ] {
        assert!(prompt.contains(text), "{text}: {prompt}");
    }
    let text = r#"{"order":[[1],[2],[3]],"opposite":[[1],[2,3]]}"#;
    let (taking, _) = grouping.said(order.id, answered(text));
    grouping.taken(1, taking.expect("all").take());
    for grouping in [&grouping, &f.opens()] {
        let sheet = f.sheet(grouping);
        let disagree = |says: &str| Agreement::Disagree(says.to_owned());
        let expected = [
            ("existing users", disagree("Old totals are thrown away.")),
            ("security", disagree("Anyone can read it.")),
        ];
        assert_eq!(reads(&sheet), expected);
        assert_eq!(sheet.headline, Headline::Hold(2), "each is to decide");
    }
}

/// What the reads disagree on is to decide whatever the ask that puts the
/// rest in order leaves out.
#[test]
fn what_the_reads_disagree_on_is_never_left_out() {
    let f = Fixture::new();
    let mut grouping = Grouping::default();
    let kept = raised("existing users", "2-3", "Old totals are kept.");
    let lost = raised("existing users", "2-3", "Old totals are thrown away.");
    let safe = raised("security", "5", "Nobody else can read it.");
    let (_, order) = read_twice(
        &f,
        &mut grouping,
        1,
        [&[SAYS, &kept, &safe, DONE], &[SAYS, &lost, DONE]],
    );
    let order = order.expect("an ask that puts them in order");
    let text = r#"{"order":[[2]],"leave":[1],"opposite":[[1]]}"#;
    let (taking, _) = grouping.said(order.id, answered(text));
    grouping.taken(1, taking.expect("all").take());
    let sheet = f.sheet(&grouping);
    let disagree = Agreement::Disagree("Old totals are thrown away.".to_owned());
    assert!(
        reads(&sheet).contains(&("existing users", disagree)),
        "{sheet:?}"
    );
}

/// One that the ask that puts them in order shows as one with another says
/// what it was raised as, which is kept.
#[test]
fn what_is_merged_into_another_is_kept_with_it() {
    let f = Fixture::new();
    let mut grouping = Grouping::default();
    let data = raised("customer data", "2-3", "Prompts are kept for 30 days.");
    let privacy = raised("privacy", "2-3", "Prompts are saved on disk.");
    let api = raised("API", "8-9", "It breaks.");
    let (_, order) = read_twice(
        &f,
        &mut grouping,
        1,
        [&[SAYS, &data, &api, DONE], &[SAYS, &privacy, DONE]],
    );
    let order = order.expect("alike, of the two reads");
    let prompt = prompt_of(&order);
    assert!(prompt.contains("3. privacy"), "{prompt}");
    let text = r#"{"order":[[1,3],[2]]}"#;
    let (taking, _) = grouping.said(order.id, answered(text));
    grouping.taken(1, taking.expect("all").take());
    for grouping in [&grouping, &f.opens()] {
        let sheet = f.sheet(grouping);
        let merged: Vec<(&str, Vec<(String, String)>)> = (sheet.decisions.iter())
            .map(|of| (of.stake.as_str(), of.merged.clone()))
            .collect();
        let privacy = (
            "privacy".to_owned(),
            "Prompts are saved on disk.".to_owned(),
        );
        assert_eq!(
            merged,
            [("customer data", vec![privacy]), ("API", Vec::new())]
        );
    }
}

/// Past the most there are of, what both reads raised goes before what one
/// did only where they're as bad: what can't be undone stays first.
#[test]
fn what_one_read_raises_goes_after_only_what_is_as_bad() {
    let of = |stake: &str, harm: usize, undo: bool, by: u8| Raised {
        kind: Kind::Decision,
        id: stake.to_owned(),
        agent: "claude".to_owned(),
        mark: None,
        at: String::new(),
        stake: stake.to_owned(),
        says: format!("Of {stake}."),
        wrong: None,
        question: None,
        needs: Needs::You,
        undo: Some(undo),
        harm,
        proof: Vec::new(),
        agreed: Agreed {
            by,
            ..Agreed::default()
        },
        merged: Vec::new(),
    };
    let mut raised: Vec<Raised> = (0..MOST)
        .map(|i| of(&format!("both {i}"), 1, true, 0b11))
        .collect();
    raised.push(of("as bad", 1, true, 0b01));
    raised.push(of("worst", 5, false, 0b10));
    let lost = order::put(&mut raised, None);
    let stakes: Vec<&str> = raised.iter().map(|of| of.stake.as_str()).collect();
    assert_eq!(stakes.first(), Some(&"worst"), "{stakes:?}");
    assert!(!stakes.contains(&"as bad"), "{stakes:?}");
    assert_eq!((raised.len(), lost), (MOST, 2));
}

/// Only what dffy sees is so is taken of that: the two of a pair on the
/// same code, each of another read, and one whose reads said it in other
/// words.
#[test]
fn only_what_could_be_the_opposite_is() {
    let f = Fixture::new();
    let mut grouping = Grouping::default();
    let (api, legal) = (raised("API", "2-3", "One."), raised("legal", "2-3", "Two."));
    let (cost, data) = (
        raised("cost", "2-3", "Three."),
        raised("customer data", "8-9", "Four."),
    );
    let (_, order) = read_twice(
        &f,
        &mut grouping,
        1,
        [&[SAYS, &api, &legal, DONE], &[SAYS, &cost, &data, DONE]],
    );
    let order = order.expect("alike, of the two reads");
    // Of other code, of one read, one said in the same words, and none.
    let text = r#"{"order":[[1],[2],[3],[4]],"opposite":[[1,4],[1,2],[1],[9]]}"#;
    assert!(Order::read(text, 4).is_some());
    let (taking, _) = grouping.said(order.id, answered(text));
    grouping.taken(1, taking.expect("all").take());
    let sheet = f.sheet(&grouping);
    let disagrees = sheet.decisions.iter();
    let disagrees = disagrees.filter(|of| matches!(of.reads, Agreement::Disagree(_)));
    assert_eq!(disagrees.count(), 0, "{sheet:?}");
    assert_eq!(stakes(&sheet).len(), 4);
}

/// A change whose other read failed was read once, which the page says, and
/// what was raised is of neither one read nor both.
#[test]
fn a_change_read_once_says_so() {
    let f = Fixture::new();
    let mut grouping = Grouping::default();
    f.summarize(&mut grouping, 1);
    grouping.said(1, claude());
    grouping.opened(1, vec!["src/sum.rs".to_owned()]);
    let api = raised("API", "2-3", "One.");
    let text = [SAYS, api.as_str(), DONE].join("\n");
    assert!(grouping.said(1, answered(&text)).0.is_none());
    let why = Said::Answered(Err("it has no time left".to_owned()));
    let (taking, _) = grouping.said(twin(1), why);
    grouping.taken(1, taking.expect("both ended").take());
    let sheet = f.sheet(&grouping);
    assert_eq!(reads(&sheet), [("API", Agreement::Unknown)]);
    assert!(
        sheet.notes.iter().any(|note| note.starts_with("read once")),
        "{sheet:?}"
    );
}

/// What was kept before a change was read twice says nothing of reads.
#[test]
fn a_decision_kept_before_two_reads_says_neither() {
    let f = Fixture::new();
    let mut grouping = Grouping::default();
    f.reads(
        &mut grouping,
        1,
        &[SAYS, &raised("API", "2-3", "One."), DONE],
    );
    let path = f.0.path().join(".git/dffy/summaries.json");
    let kept = fs::read_to_string(&path).expect("kept");
    assert!(kept.contains(r#""reads":[0,1]"#), "{kept}");
    fs::write(&path, kept.replace(r#","reads":[0,1]"#, "")).expect("write");
    let sheet = f.sheet(&f.opens());
    assert_eq!(reads(&sheet), [("API", Agreement::Unknown)]);
}
