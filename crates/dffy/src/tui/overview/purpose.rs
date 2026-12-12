//! What a change is: an agent's summary ([`Summed`]), and what its authors
//! say it's for, a review's title and description or the commits' messages.

use std::process::{Command, Stdio};

use dffy_core::git::{Repo, Revisions};

use crate::review::model::text::{one_line, plain_text};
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
    Said { title: String, body: Vec<String> },
    /// Several commits do: their subjects, the oldest first.
    Commits(Vec<String>),
    /// Nothing does.
    Nothing,
}

impl Purpose {
    /// The review of `title`, with its `description`, in Markdown.
    pub(crate) fn review(title: &str, description: &str) -> Self {
        Self::Said {
            title: one_line(title),
            body: (plain_text(description).into_iter())
                .filter(|line| !line.trim().is_empty())
                .collect(),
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

/// The paragraphs of `message`, a commit's, each on a line, but for the
/// trailers it ends with.
fn paragraphs(message: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut open = false;
    let mut blocks: Vec<&str> = message.split("\n\n").collect();
    if (blocks.last()).is_some_and(|last| last.lines().all(is_trailer)) {
        blocks.pop();
    }
    for block in blocks {
        for line in block.lines() {
            // Those of a list, or of what's laid out by hand, stay apart.
            let apart = line.starts_with(['-', '*', ' ', '\t', '>']);
            match out.last_mut().filter(|_| open && !apart) {
                Some(paragraph) => {
                    paragraph.push(' ');
                    paragraph.push_str(&one_line(line.trim()));
                }
                None => out.push(one_line(line.trim())),
            }
            open = true;
        }
        open = false;
    }
    out.retain(|paragraph| !paragraph.is_empty());
    out
}

/// Whether `line` is one such as `Signed-off-by: Ada`.
fn is_trailer(line: &str) -> bool {
    (line.split_once(": ")).is_some_and(|(key, _)| !key.is_empty() && !key.contains(' '))
        || line.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_is_its_paragraphs_without_its_trailers() {
        let message = "Sums wrapped\npast the end.\n\n- one\n- two,\n  and more\n\nFixes: 1234567 (\"sum: add\")\nSigned-off-by: Ada <a@b>\n";
        assert_eq!(
            paragraphs(message),
            ["Sums wrapped past the end.", "- one", "- two,", "and more"]
        );
        assert_eq!(paragraphs(""), [""; 0]);
        assert_eq!(paragraphs("Signed-off-by: Ada <a@b>\n"), [""; 0]);
    }

    #[test]
    fn what_is_said_is_escaped() {
        let said = Purpose::review("a\u{1b}[31mb", "<!-- told -->\n\nOne\u{7}.\n\n- two");
        assert_eq!(
            said,
            Purpose::Said {
                title: "a^[[31mb".to_owned(),
                body: vec!["One^G.".to_owned(), "- two".to_owned()],
            }
        );
        assert_eq!(paragraphs("a\u{1b}b"), ["a^[b"]);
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
