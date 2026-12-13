use std::collections::HashSet;
use std::sync::Arc;

use super::*;

fn part(name: &str, state: State, added: usize, removed: usize) -> Part {
    Part {
        path: name.into(),
        name: name.to_owned(),
        words: None,
        state,
        added,
        removed,
        paths: Arc::new(HashSet::new()),
        elsewhere: false,
    }
}

fn arrow(from: usize, to: usize, link: Link) -> Arrow {
    Arrow {
        from,
        to,
        link,
        files: 1,
    }
}

/// The lines between the fences, after the chart's first.
fn chart(text: &str) -> Vec<&str> {
    let (_, chart) = text
        .split_once("```mermaid\nflowchart TD\n")
        .expect("a chart");
    let (chart, after) = chart.split_once("```\n").expect("its end");
    assert_eq!(after, "", "{text}");
    chart.lines().collect()
}

/// A node's id and label, the label as Mermaid reads its entity codes.
fn node(line: &str) -> Option<(&str, String)> {
    let (id, label) = line.strip_prefix("    ")?.split_once("[\"")?;
    let label = label.strip_suffix("\"]")?;
    let mut out = String::new();
    let mut rest = label;
    while let Some(at) = rest.find('#') {
        out.push_str(&rest[..at]);
        let (code, after) = rest[at + 1..].split_once(';').expect("a code");
        out.push(char::from_u32(code.parse().expect("decimal")).expect("a char"));
        rest = after;
    }
    out.push_str(rest);
    Some((id, out))
}

/// Parts are nodes by name with their lines, new and removed ones say so,
/// and arrows are imports: new or gone between parts that were there and
/// stay, dotted where they're gone.
#[test]
fn the_map_as_markdown() {
    let parts = [
        part("tui/overview", State::Changed, 1_200, 30),
        part("outline", State::New, 400, 0),
        part("legacy", State::Removed, 0, 80),
        part("render", State::Changed, 5, 1),
        part("keys", State::Changed, 0, 2),
    ];
    let arrows = [
        arrow(0, 1, Link::New),
        arrow(0, 3, Link::Kept),
        arrow(3, 0, Link::New),
        arrow(0, 4, Link::Removed),
        arrow(3, 2, Link::Removed),
    ];
    insta::assert_snapshot!(markdown(&parts, &arrows));
}

/// Whatever a part is called, each line of the chart is a node or an edge
/// Mermaid reads, and the name comes back from the label as it was.
#[test]
fn awkward_names_keep_the_chart_whole() {
    let names = [
        "say \"hi\"",
        "a]b[c(d){e}|f",
        "```\nend",
        "<script>&amp;#quot;</script>",
        "ação/日本語 🦀",
        "end",
        "o",
        "x;y%%z",
    ];
    let parts: Vec<Part> = (names.iter())
        .map(|name| part(name, State::Changed, 1, 1))
        .collect();
    let arrows: Vec<Arrow> = (1..names.len()).map(|i| arrow(0, i, Link::Kept)).collect();
    let text = markdown(&parts, &arrows);
    let lines = chart(&text);
    for (i, name) in names.iter().enumerate() {
        let (id, label) = node(lines[i]).unwrap_or_else(|| panic!("{}", lines[i]));
        assert_eq!(id, format!("p{i}"));
        assert_eq!(label, format!("{name} · +1 -1"), "{}", lines[i]);
        let raw = &lines[i][id.len() + 6..lines[i].len() - 2];
        assert!(!raw.contains(['"', '`', '<', '>', '&', '\n']), "{raw}");
    }
    for (i, line) in lines[names.len()..].iter().enumerate() {
        assert_eq!(*line, format!("    p0 --> p{}", i + 1));
    }
}
