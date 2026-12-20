//! A walkthrough as Markdown, for a pull request's description or whoever
//! asks what a change is: what it is, its parts to read in order with their
//! files, what none of them covers, and whose words they are. What anyone
//! found in the change or decided about it isn't in it.

use std::fmt::Write as _;

use super::mermaid;
use super::page::board::walk::Left;
use crate::render::escape;
use crate::review::groups::walkthrough::{Diagram, Name, Page, Walkthrough, Which};
use crate::review::model::text::one_line;

/// The most files named of those that no part covers.
const MOST_LEFT: usize = 10;

pub(crate) fn walkthrough(walk: &Walkthrough, left: Option<&Left>) -> String {
    let mut out = format!("{}\n", prose(&walk.what));
    for (n, page) in (1..).zip(&walk.pages) {
        let title = prose(&one_line(&page.title));
        let _ = writeln!(out, "\n### {n}. {title}\n\n{}", said(page));
        let files: Vec<String> = page.changes.iter().map(named).collect();
        if !files.is_empty() {
            let _ = writeln!(out, "\n{}", files.join(", "));
        }
        if let Some(diagram) = &page.diagram {
            let _ = write!(out, "\n{}", chart(diagram));
        }
    }
    if let Some(left) = left.filter(|left| !left.files.is_empty()) {
        out.push_str(&not_covered(left));
    }
    let wrote = if walk.wrote {
        ", who wrote the change"
    } else {
        ""
    };
    let _ = writeln!(out, "\nBy {}{wrote}.", prose(&one_line(&walk.agent)));
    out
}

/// What `page` says, its line in the list first.
fn said(page: &Page) -> String {
    let (line, text) = (prose(&one_line(&page.line)), prose(&page.text));
    if line.is_empty() {
        return text;
    }
    format!("*{line}*\n\n{text}")
}

fn named(name: &Name) -> String {
    let path = code(&name.path);
    match &name.which {
        Which::Id(id) => format!("{} in {path}", code(id)),
        Which::File | Which::Folder => path,
        Which::Lines { lines, .. } | Which::Unchanged { lines, .. } => {
            code(&format!("{}:{}-{}", name.path, lines.start + 1, lines.end))
        }
    }
}

fn not_covered(left: &Left) -> String {
    let files = left.files.iter().take(MOST_LEFT);
    let files: Vec<String> = files.map(|(path, _)| code(path)).collect();
    let more = left.files.len() - files.len();
    let more = if more > 0 {
        format!(" and {more} more")
    } else {
        String::new()
    };
    format!("\n### Not covered\n\n{}{more}\n", files.join(", "))
}

fn chart(diagram: &Diagram) -> String {
    let mut out = String::from("```mermaid\nflowchart LR\n");
    for (i, (label, _)) in diagram.boxes.iter().enumerate() {
        let _ = writeln!(out, "    b{i}[\"{}\"]", mermaid::label(label));
    }
    for (from, to) in &diagram.arrows {
        let _ = writeln!(out, "    b{from} --> b{to}");
    }
    out.push_str("```\n");
    out
}

/// `text` as code, whatever it holds.
fn code(text: &str) -> String {
    let text = one_line(&escape(text.as_bytes()));
    let mut longest = 0;
    for run in text.split(|c| c != '`') {
        longest = longest.max(run.len());
    }
    let ticks = "`".repeat(longest + 1);
    let pad = if longest > 0 { " " } else { "" };
    format!("{ticks}{pad}{text}{pad}{ticks}")
}

/// An agent's `text` as paragraphs that hold nothing but words and inline
/// code: no markup, image or link of its own, and nobody is named with an
/// `@`, which a code host would tell.
fn prose(text: &str) -> String {
    let paragraphs = text.split("\n\n").map(|of| {
        let of = escape(one_line(of).as_bytes());
        let mut parts = of.split('`').enumerate().peekable();
        let mut out = String::new();
        while let Some((at, part)) = parts.next() {
            // Between two backticks, where there's another to end it.
            if at % 2 == 1 && parts.peek().is_some() {
                let _ = write!(out, "`{part}`");
            } else if at % 2 == 1 {
                let _ = write!(out, "\\`{}", words(part));
            } else {
                out.push_str(&words(part));
            }
        }
        out
    });
    let paragraphs: Vec<String> = paragraphs.filter(|of| !of.trim().is_empty()).collect();
    paragraphs.join("\n\n")
}

fn words(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for word in text.split_inclusive(' ') {
        let bare = word.trim_end_matches([' ', ',', '.', ';', ':', '!', '?', ')']);
        // A code host makes a link of an address on its own.
        let address = bare.contains("://") || bare.to_ascii_lowercase().contains("www.");
        if bare.contains('@') || address {
            let _ = write!(out, "{}{}", code(bare), &word[bare.len()..]);
            continue;
        }
        for c in word.chars() {
            if matches!(
                c,
                '\\' | '*' | '_' | '[' | ']' | '<' | '>' | '#' | '|' | '~'
            ) {
                out.push('\\');
            }
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    /// It reads well on a code host, with nothing an agent wrote taken for
    /// markup there, and what a path or a label holds shown as it is.
    #[test]
    fn a_walkthrough_is_markdown() {
        let (walk, _) = Page::of_dffy("", "");
        let given = |title: &str, line: &str, text: &str, names: Vec<Name>| {
            Arc::new(Page {
                title: title.to_owned(),
                line: line.to_owned(),
                text: text.to_owned(),
                changes: names,
                diagram: None,
            })
        };
        let name = |path: &str, which| Name::of(path, which);
        let mut first = given(
            "Paying back",
            "a cancelled order is paid back",
            "Orders are `paid` back once.\n\nAsk @octocat, not <b>me</b>: [x](http://y).\n\nSee https://example.com/a_b, or (WWW.example.com).",
            vec![
                name("src/orders.py", Which::File),
                name("src/pay`s.py", Which::Id("function:pay_back".to_owned())),
            ],
        );
        Arc::make_mut(&mut first).diagram = Some(Diagram {
            boxes: vec![("Order".to_owned(), 0), ("\"Bank\"".to_owned(), 1)],
            arrows: vec![(0, 1)],
        });
        let walk = Walkthrough {
            agent: "claude".to_owned(),
            wrote: true,
            what: "A cancelled order is paid back.".to_owned(),
            pages: vec![first, given("Docs_", "", "They say so.", Vec::new())],
            ..Walkthrough::clone(&walk)
        };
        let left = Left {
            files: (0..12).map(|i| (format!("tests/{i}.py"), 1)).collect(),
            ..Left::default()
        };
        insta::assert_snapshot!(walkthrough(&walk, Some(&left)));
    }
}
