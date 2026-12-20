//! What a change is: an agent's summary ([`Summed`]), and what its authors
//! say it's for, a review's title and description or the commits' messages.

use std::process::{Command, Stdio};

use dffy_core::git::{Repo, Revisions};
use pulldown_cmark::{Event, Parser, Tag, TagEnd};

use crate::review::model::text::{checkbox, markdown_options, one_line, uncomment};
use crate::theme::Role;

/// What an agent made of the change, escaped.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Summed {
    pub text: Option<String>,
    /// Whose words they are, how old and how far they hold.
    pub notes: Vec<(String, Role)>,
}

/// What the authors say a change is for, escaped.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum Purpose {
    /// Not known yet.
    #[default]
    Unread,
    /// One thing does: its title, and its paragraphs after that.
    Said { title: String, body: Vec<Paragraph> },
    /// Several commits do: their subjects, the oldest first.
    Commits(Vec<String>),
    /// Nothing does.
    Nothing,
}

/// How some words of a paragraph are said.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Voice {
    #[default]
    Plain,
    /// Inline code.
    Code,
    /// In bold.
    Strong,
}

/// A paragraph of what the authors say, escaped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Paragraph {
    /// Words to wrap after `lead`, such as a list item's `- `, which its
    /// rows after the first are as far in as.
    Prose {
        lead: String,
        words: Vec<(String, Voice)>,
    },
    /// The lines of a block of code, each kept whole.
    Code(Vec<String>),
    /// The blank row between two blocks.
    Gap,
}

impl Paragraph {
    /// Of words with no code in them.
    pub(crate) fn plain(text: impl Into<String>) -> Self {
        Self::Prose {
            lead: String::new(),
            words: vec![(text.into(), Voice::Plain)],
        }
    }

    /// Those of `text`, in Markdown.
    pub(crate) fn markdown(text: &str) -> Vec<Self> {
        described(text)
    }
}

impl Purpose {
    /// The review of `title`, with its `description`, in Markdown.
    pub(crate) fn review(title: &str, description: &str) -> Self {
        Self::Said {
            title: one_line(title),
            body: described(description),
        }
    }

    /// The commits between the sides of the diff of `revisions`. It starts
    /// git, so it's a worker's to run.
    pub(crate) fn read(repo: &Repo, revisions: &Revisions) -> Self {
        let Some(range) = range(revisions) else {
            return Self::Nothing;
        };
        let Some(subjects) = log(repo, &range, &["--reverse", "--format=%s"]) else {
            return Self::Nothing;
        };
        let mut subjects: Vec<String> = (subjects.split('\0'))
            .filter(|subject| !subject.is_empty())
            .map(one_line)
            .collect();
        match &subjects[..] {
            [] => Self::Nothing,
            [_] => {
                let message = log(repo, &range, &["--format=%b"]).unwrap_or_default();
                Self::Said {
                    title: subjects.remove(0),
                    body: paragraphs(message.trim_end_matches('\0')),
                }
            }
            _ => Self::Commits(subjects),
        }
    }
}

/// The commits of a diff of `revisions`, as `git log` names them.
fn range(revisions: &Revisions) -> Option<String> {
    match &revisions.revs[..] {
        [] => None,
        // To `git log`, `a...b` is also what only `a` has.
        [rev] => Some(match rev.split_once("...") {
            Some((from, to)) => format!("{from}..{to}"),
            None if ["..", "^!", "^-"].iter().any(|of| rev.contains(of)) => rev.clone(),
            None => format!("{rev}..HEAD"),
        }),
        [from, to, ..] => Some(format!("{from}..{to}")),
    }
}

/// What `git log` with `args` prints of `range`, a NUL after each commit.
fn log(repo: &Repo, range: &str, args: &[&str]) -> Option<String> {
    let ran = Command::new("git")
        .args(["log", "-z", "--no-merges", "--no-color"])
        .arg("--no-show-signature")
        .args(args)
        .args(["--end-of-options", range, "--"])
        .current_dir(repo.workdir().or_else(|| repo.git_dir())?)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    let out = ran.ok().filter(|out| out.status.success())?;
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The paragraphs of `message`, a commit's, but for the trailers it ends
/// with: the lines of each block of it joined, a gap between two blocks.
fn paragraphs(message: &str) -> Vec<Paragraph> {
    let mut blocks: Vec<&str> = message.split("\n\n").collect();
    if (blocks.last()).is_some_and(|last| last.lines().all(is_trailer)) {
        blocks.pop();
    }
    let mut out: Vec<Paragraph> = Vec::new();
    for block in blocks {
        let mut lines: Vec<String> = Vec::new();
        let mut open = false;
        for line in block.lines() {
            // Those of a list, or of what's laid out by hand, stay apart.
            let apart = line.starts_with(['-', '*', ' ', '\t', '>']);
            match lines.last_mut().filter(|_| open && !apart) {
                Some(paragraph) => {
                    paragraph.push(' ');
                    paragraph.push_str(&one_line(line.trim()));
                }
                None => lines.push(one_line(line.trim())),
            }
            open = true;
        }
        lines.retain(|line| !line.is_empty());
        if !lines.is_empty() && !out.is_empty() {
            out.push(Paragraph::Gap);
        }
        out.extend(lines.into_iter().map(Paragraph::plain));
    }
    out
}

/// The paragraphs of `text`, a review's description in Markdown, as it's
/// rendered: a gap between two blocks, a line break inside a paragraph a
/// space, list items under their markers, code blocks line by line, a
/// link's address after its text, HTML comments left out.
fn described(text: &str) -> Vec<Paragraph> {
    let mut w = Described::default();
    let mut links: Vec<(String, usize)> = Vec::new();
    let mut html = String::new();
    for event in Parser::new_ext(text, markdown_options()) {
        match event {
            Event::Text(t) if w.code.is_some() => w.code.iter_mut().for_each(|c| c.push_str(&t)),
            Event::Text(t) => w.push(&t, false),
            Event::Code(t) => w.push(&t, true),
            Event::InlineHtml(h) => w.push(&uncomment(&h), false),
            Event::SoftBreak => w.push(" ", false),
            Event::HardBreak | Event::End(TagEnd::Item | TagEnd::TableRow | TagEnd::TableHead) => {
                w.close();
            }
            Event::TaskListMarker(done) => w.push(checkbox(done), false),
            Event::End(TagEnd::TableCell) => w.push(" | ", false),
            Event::End(TagEnd::Paragraph) if !w.lists.is_empty() => w.close(),
            Event::End(TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::Table) => w.gap(),
            Event::End(TagEnd::BlockQuote(_)) => {
                w.gap();
                w.quote = w.quote.saturating_sub(1);
            }
            Event::Rule => {
                w.gap();
                w.push("---", false);
                w.gap();
            }
            Event::Start(Tag::BlockQuote(_)) => {
                w.close();
                w.quote += 1;
            }
            Event::Start(Tag::List(start)) => {
                w.close();
                w.lists.push(start);
            }
            Event::End(TagEnd::List(_)) => {
                w.lists.pop();
                if w.lists.is_empty() {
                    w.gap();
                }
            }
            Event::Start(Tag::Item) => {
                w.close();
                let marker = match w.lists.last_mut() {
                    Some(Some(n)) => {
                        *n += 1;
                        format!("{}. ", *n - 1)
                    }
                    _ => "- ".to_owned(),
                };
                let indent = "  ".repeat(w.lists.len().saturating_sub(1));
                w.hang = format!("{indent}{}", " ".repeat(marker.len()));
                w.lead = Some(format!("{indent}{marker}"));
            }
            Event::Start(Tag::Strong) => w.strong += 1,
            Event::End(TagEnd::Strong) => w.strong = w.strong.saturating_sub(1),
            Event::Start(Tag::CodeBlock(_)) => {
                w.close();
                w.code = Some(String::new());
            }
            Event::End(TagEnd::CodeBlock) => {
                let code = w.code.take().unwrap_or_default();
                let rows = code.strip_suffix('\n').unwrap_or(&code).split('\n');
                w.out.push(Paragraph::Code(rows.map(one_line).collect()));
                w.gap();
            }
            Event::Html(h) => html.push_str(&h),
            Event::End(TagEnd::HtmlBlock) => {
                for line in uncomment(&std::mem::take(&mut html)).lines() {
                    if !line.trim().is_empty() {
                        w.push(line, false);
                        w.close();
                    }
                }
                w.gap();
            }
            Event::Start(Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. }) => {
                links.push((dest_url.into_string(), w.said().len()));
            }
            Event::End(TagEnd::Link | TagEnd::Image) => {
                if let Some((dest, from)) = links.pop()
                    && !dest.is_empty()
                    && w.said().get(from..) != Some(dest.as_str())
                {
                    w.push(&format!(" <{dest}>"), false);
                }
            }
            _ => {}
        }
    }
    w.close();
    while w.out.last() == Some(&Paragraph::Gap) {
        w.out.pop();
    }
    w.out
}

/// The paragraphs [`described`] makes, the one being written last.
#[derive(Default)]
struct Described {
    out: Vec<Paragraph>,
    /// The one being written, its lead and words.
    open: Option<(String, Vec<(String, Voice)>)>,
    /// The lead of the next one, as a list item's marker, and else how far
    /// in the words of the item it's in are.
    lead: Option<String>,
    hang: String,
    /// The lists it's in, each by the number of its next item if it has
    /// them, and the quotes.
    lists: Vec<Option<u64>>,
    quote: usize,
    /// How deep in bold words it is.
    strong: usize,
    /// The text of the code block it's in.
    code: Option<String>,
}

impl Described {
    fn push(&mut self, text: &str, code: bool) {
        let text = one_line(text);
        if text.is_empty() {
            return;
        }
        let (lead, hang, quote) = (&mut self.lead, &self.hang, self.quote);
        let (_, words) = self.open.get_or_insert_with(|| {
            let lead = lead.take().unwrap_or_else(|| hang.clone());
            (format!("{}{lead}", "> ".repeat(quote)), Vec::new())
        });
        let voice = match (code, self.strong) {
            (true, _) => Voice::Code,
            (false, 0) => Voice::Plain,
            (false, _) => Voice::Strong,
        };
        match words.last_mut() {
            Some((last, was)) if *was == voice => last.push_str(&text),
            _ => words.push((text, voice)),
        }
    }

    /// The words of the one being written.
    fn said(&self) -> String {
        let words = self.open.iter().flat_map(|(_, words)| words);
        words.map(|(text, _)| text.as_str()).collect()
    }

    fn close(&mut self) {
        if let Some((lead, words)) = self.open.take() {
            self.out.push(Paragraph::Prose { lead, words });
        }
    }

    /// Closes the one being written, then parts what comes next with a gap.
    fn gap(&mut self) {
        self.close();
        if self.out.last().is_some_and(|last| *last != Paragraph::Gap) {
            self.out.push(Paragraph::Gap);
        }
        if self.lists.is_empty() {
            self.hang.clear();
        }
    }
}

/// Whether `line` is one such as `Signed-off-by: Ada`.
fn is_trailer(line: &str) -> bool {
    (line.split_once(": ")).is_some_and(|(key, _)| !key.is_empty() && !key.contains(' '))
        || line.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prose(lead: &str, words: &[(&str, bool)]) -> Paragraph {
        Paragraph::Prose {
            lead: lead.to_owned(),
            words: words
                .iter()
                .map(|&(t, code)| (t.to_owned(), if code { Voice::Code } else { Voice::Plain }))
                .collect(),
        }
    }

    #[test]
    fn a_message_is_its_paragraphs_without_its_trailers() {
        let message = "Sums wrapped\npast the end.\n\n- one\n- two,\n  and more\n\nFixes: 1234567 (\"sum: add\")\nSigned-off-by: Ada <a@b>\n";
        assert_eq!(
            paragraphs(message),
            [
                Paragraph::plain("Sums wrapped past the end."),
                Paragraph::Gap,
                Paragraph::plain("- one"),
                Paragraph::plain("- two,"),
                Paragraph::plain("and more"),
            ]
        );
        assert_eq!(paragraphs(""), []);
        assert_eq!(paragraphs("Signed-off-by: Ada <a@b>\n"), []);
    }

    /// A review's description is its paragraphs a gap apart, a line break in
    /// one a space; its lists' items under their markers, its inline code
    /// marked as that, and its code blocks line by line.
    #[test]
    fn a_description_keeps_its_paragraphs_lists_and_code() {
        let text = "`:` turns the file tree\ninto the change's outline.\n\n`y` copies a link; `R` has your agent read it.\n\n- one\n- two with `code`,\n  wrapped\n  1. inside\n\n```mermaid\ngraph TD\n  A --> B\n```\n\n> quoted";
        let Purpose::Said { body, .. } = Purpose::review("t", text) else {
            panic!("said");
        };
        assert_eq!(
            body,
            [
                prose(
                    "",
                    &[
                        (":", true),
                        (" turns the file tree into the change's outline.", false)
                    ]
                ),
                Paragraph::Gap,
                prose(
                    "",
                    &[
                        ("y", true),
                        (" copies a link; ", false),
                        ("R", true),
                        (" has your agent read it.", false),
                    ]
                ),
                Paragraph::Gap,
                prose("- ", &[("one", false)]),
                prose(
                    "- ",
                    &[("two with ", false), ("code", true), (", wrapped", false)]
                ),
                prose("  1. ", &[("inside", false)]),
                Paragraph::Gap,
                Paragraph::Code(vec!["graph TD".to_owned(), "  A --> B".to_owned()]),
                Paragraph::Gap,
                prose("> ", &[("quoted", false)]),
            ]
        );
    }

    #[test]
    fn what_is_said_is_escaped() {
        let said = Purpose::review("a\u{1b}[31mb", "<!-- told -->\n\nOne\u{7}.\n\n- two");
        assert_eq!(
            said,
            Purpose::Said {
                title: "a^[[31mb".to_owned(),
                body: vec![
                    Paragraph::plain("One^G."),
                    Paragraph::Gap,
                    prose("- ", &[("two", false)]),
                ],
            }
        );
        assert_eq!(paragraphs("a\u{1b}b"), [Paragraph::plain("a^[b")]);
    }

    /// What's uncommitted has no commits, nor has what a path is compared
    /// with.
    #[test]
    fn the_commits_are_those_between_the_sides() {
        let of = |revs: &[&str]| {
            range(&Revisions {
                revs: revs.iter().map(|&rev| rev.to_owned()).collect(),
                ..Revisions::default()
            })
        };
        assert_eq!(of(&[]), None);
        assert_eq!(of(&["v1"]).as_deref(), Some("v1..HEAD"));
        assert_eq!(of(&["a..b"]).as_deref(), Some("a..b"));
        assert_eq!(of(&["a...b"]).as_deref(), Some("a..b"));
        assert_eq!(of(&["a^!"]).as_deref(), Some("a^!"));
        assert_eq!(of(&["a", "b"]).as_deref(), Some("a..b"));
    }
}
