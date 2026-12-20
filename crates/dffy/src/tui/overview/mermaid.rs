//! The overview's map as Markdown for a pull request's description: a
//! Mermaid flowchart, which code hosts such as GitHub draw. It says what the
//! map says and no more: each part by its folder's name with its lines,
//! whether it's new or removed, and which part imports which.

use std::fmt::Write as _;

use dffy_core::overview::{Arrow, Link, State};

use super::Part;
use crate::render::thousands;

/// The chart of `parts` and the `arrows` between them, as the page has them,
/// under a line that says what an arrow is.
pub(crate) fn markdown(parts: &[Part], arrows: &[Arrow]) -> String {
    let mut out = String::from(
        "Parts of the change, each arrow from a part to one it imports.\n\n```mermaid\nflowchart TD\n",
    );
    for (i, part) in parts.iter().enumerate() {
        let lines = match (part.added, part.removed) {
            (added, 0) => format!("+{}", thousands(added)),
            (0, removed) => format!("-{}", thousands(removed)),
            (added, removed) => format!("+{} -{}", thousands(added), thousands(removed)),
        };
        let what = match part.state {
            State::New => " · new",
            State::Removed => " · removed",
            State::Changed => "",
        };
        let _ = writeln!(out, "    p{i}[\"{} · {lines}{what}\"]", label(&part.name));
    }
    for &Arrow { from, to, link, .. } in arrows {
        // A new or removed part's arrows are all new or gone, as it says.
        let says = parts[from].state == State::Changed && parts[to].state == State::Changed;
        let arrow = match (link, says) {
            (Link::New, true) => "-->|new|",
            (Link::Removed, true) => "-. gone .->",
            (Link::Removed, false) => "-.->",
            _ => "-->",
        };
        let _ = writeln!(out, "    p{from} {arrow} p{to}");
    }
    out.push_str("```\n");
    out
}

/// `text` as it's safe in a quoted label, whatever it holds: what would end
/// the label or the fence, or be read as markup or an entity, as Mermaid's
/// entity code.
pub(super) fn label(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_control() || matches!(c, '"' | '#' | '&' | '<' | '>' | '`') {
            let _ = write!(out, "#{};", u32::from(c));
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests;
