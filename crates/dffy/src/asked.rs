//! What the user asked their coding agent for, kept so that a change can be
//! shown beside it. An agent's hook hands each prompt to `dffy asked add`
//! ([`hear`]), and the user can write down themselves what they asked for
//! ([`Asked::write`]). Both stay in the working tree's git directory
//! ([`kept`]), as prompts can hold secrets.
//!
//! [`Asked::read`] gives what a diff is about, by a rule that would rather
//! leave a request out than show one that's about other work ([`about`]).
//!
//! The words are whatever was typed or pasted, terminal escapes included, so
//! whoever draws them escapes them. [`Asked::for_agent`] and
//! [`Request::line`] are escaped already.

mod about;
mod hear;
mod kept;

use std::path::Path;
use std::process::ExitCode;
use std::time::SystemTime;

use dffy_core::git::{Repo, Revisions};

use self::about::About;
pub(crate) use self::hear::hear;
use self::kept::{Entry, Place};
use crate::render::Canvas;
use crate::review;
use crate::review::model::text::{lines, one_line};
use crate::theme::Role;
use crate::{Ctx, Error};

/// The most of a prompt that's kept, and the longest text by hand, in bytes.
const MAX_TEXT: usize = 8 << 10;
const MAX_HAND: usize = 64 << 10;

/// One thing the user asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Request {
    pub text: String,
    /// When, RFC 3339.
    pub at: String,
    pub by: By,
}

/// Where a request comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum By {
    /// The user's prompt to the agent of this name.
    Prompt(String),
    /// The user, written by hand for the diff that this names.
    Hand(String),
}

/// A diff to say what was asked for.
#[derive(Clone, Copy)]
pub(crate) struct Diff<'a> {
    pub revisions: &'a Revisions,
    /// The plugin and id of the review it shows, as
    /// [`crate::review::session::Reviewing::reviewed`] gives them.
    pub review: Option<&'a str>,
}

/// Why no prompt is given for a diff.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Why {
    /// None was kept that's about it.
    NoneKept,
    /// The user has `keep-prompts` off.
    Off,
    /// Nothing tells which are about it.
    Elsewhere,
}

impl Why {
    pub(crate) fn words(self) -> &'static str {
        match self {
            Self::NoneKept => "no prompt was kept for these changes",
            Self::Off => "keep-prompts is off",
            Self::Elsewhere => "the code this shows isn't checked out here",
        }
    }
}

/// What the user asked for that a diff is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Asked {
    /// The newest last. What's written by hand comes first, and stands for
    /// every prompt before it.
    pub requests: Vec<Request>,
    /// Why none of them is a prompt.
    pub no_prompts: Option<Why>,
}

/// The few of them to show where there's no room for all.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Short<'a> {
    /// The first, which usually says what the work is for, and the latest.
    pub requests: Vec<&'a Request>,
    /// How many aren't here.
    pub more: usize,
}

impl Asked {
    /// What was asked for `diff`, without `prompts` unless the user keeps
    /// them. It reads a file and looks commits up, so it's work for another
    /// thread than one that draws. `Err` when the file can't be read.
    pub(crate) fn read(repo: &Repo, diff: Diff, prompts: bool) -> Result<Self, String> {
        Self::read_at(repo, diff, prompts, SystemTime::now())
    }

    fn read_at(repo: &Repo, diff: Diff, prompts: bool, now: SystemTime) -> Result<Self, String> {
        let entries = match kept::path(repo) {
            Some(path) => kept::read(&path, now)?,
            None => Vec::new(),
        };
        let mut none = if prompts { Why::NoneKept } else { Why::Off };
        let mut requests = Vec::new();
        // In most repositories it's empty, and no commit need be looked up.
        if !entries.is_empty() {
            let mut about = About::of(repo, diff);
            if prompts && !about.tells() {
                none = Why::Elsewhere;
            }
            for Entry { request, place } in entries {
                match &request.by {
                    By::Hand(diff) if *diff == about.key => requests = vec![request],
                    By::Prompt(_) if prompts && about.holds(repo, &request.at, &place) => {
                        requests.push(request);
                    }
                    By::Hand(_) | By::Prompt(_) => {}
                }
            }
        }
        let any = requests.iter().any(|r| matches!(r.by, By::Prompt(_)));
        Ok(Self {
            requests,
            no_prompts: (!any).then_some(none),
        })
    }

    /// Keeps `text`, what the user says they asked `diff` for, in place of
    /// what they said before. Blank text takes that back, which leaves the
    /// prompts. `Err` for text that's too long, with nothing changed.
    pub(crate) fn write(repo: &Repo, diff: Diff, text: &str) -> Result<(), String> {
        Self::write_at(repo, diff, text, SystemTime::now())
    }

    fn write_at(repo: &Repo, diff: Diff, text: &str, now: SystemTime) -> Result<(), String> {
        let path = kept::path(repo).ok_or("there's no git directory of yours to keep it in")?;
        let by = By::Hand(About::of(repo, diff).key);
        let text = text.trim();
        if text.len() > MAX_HAND {
            let (is, most) = (text.len().div_ceil(1 << 10), MAX_HAND >> 10);
            return Err(format!("it's {is} KB, and no more than {most} KB is kept"));
        }
        let entry = (!text.is_empty()).then(|| Entry {
            request: Request {
                text: text.to_owned(),
                at: review::timestamp(now),
                by: by.clone(),
            },
            place: Place::of(repo),
        });
        kept::update(&path, now, |list| {
            list.retain(|old| old.request.by != by);
            list.extend(entry);
            true
        })
    }

    /// Those that say something, unless none does: not `yes` or `continue`.
    fn telling(&self) -> Vec<&Request> {
        let telling = self.requests.iter().filter(|r| !r.is_small());
        let telling: Vec<_> = telling.collect();
        if telling.is_empty() {
            self.requests.iter().collect()
        } else {
            telling
        }
    }

    /// The ones to show on `rows` rows, at most one a row.
    pub(crate) fn short(&self, rows: usize) -> Short<'_> {
        let mut requests = self.telling();
        if requests.len() > rows {
            let latest = requests.len() - rows.saturating_sub(1);
            requests.drain(rows.min(1)..latest);
        }
        Short {
            more: self.requests.len() - requests.len(),
            requests,
        }
    }

    /// The text for the user to edit into what [`Asked::write`] keeps.
    pub(crate) fn to_edit(&self) -> String {
        let texts = self.telling().into_iter().map(|r| r.text.as_str());
        texts.collect::<Vec<_>>().join("\n\n")
    }

    /// All of it as text for an agent, in order and with times, in at most
    /// `most` bytes. Over that, the ones that say little go first, then the
    /// oldest but the first, and then the middle of what's left. `None` when
    /// nothing was asked for.
    pub(crate) fn for_agent(&self, most: usize) -> Option<String> {
        // Each with the blank line after it.
        let size = |blocks: &[(&Request, String)]| -> usize {
            blocks.iter().map(|(_, block)| block.len() + 1).sum()
        };
        let blocks = self.requests.iter().map(|r| (r, r.block(usize::MAX)));
        let mut blocks: Vec<(&Request, String)> = blocks.collect();
        let all = blocks.len();
        let more = |n: usize| format!("[{n} more]\n\n");
        let most = most.saturating_sub(more(all).len());
        while blocks.len() > 1 && size(&blocks) > most {
            let small = blocks.iter().position(|(request, _)| request.is_small());
            let past_first = || (blocks.len() > 2).then_some(1);
            let Some(at) = small.or_else(past_first) else {
                break;
            };
            blocks.remove(at);
        }
        if size(&blocks) > most {
            let each = most / blocks.len();
            for (request, block) in &mut blocks {
                *block = request.block(each.saturating_sub(1));
            }
        }
        let left_out = all - blocks.len();
        let mut blocks = blocks.into_iter().map(|(_, block)| block + "\n");
        let mut out = blocks.next()?;
        if left_out > 0 {
            out.push_str(&more(left_out));
        }
        out.extend(blocks);
        out.pop();
        Some(out)
    }
}

impl Request {
    /// It on one line, to draw.
    pub(crate) fn line(&self) -> String {
        let words: Vec<&str> = self.text.split_whitespace().collect();
        one_line(&words.join(" "))
    }

    /// A heading and its lines, indented, so none passes for a heading. Its
    /// text is cut for it to be at most `most` bytes.
    fn block(&self, most: usize) -> String {
        let how = match &self.by {
            By::Prompt(agent) => format!("to {}", one_line(agent)),
            By::Hand(_) => "written by hand".to_owned(),
        };
        let mut room = most;
        loop {
            let mut out = format!("{}, {how}:\n", one_line(&self.at));
            for line in lines(&clip(&self.text, room)) {
                if !line.is_empty() {
                    out.push_str("  ");
                    out.push_str(&line);
                }
                out.push('\n');
            }
            // The indents and what's escaped take room too.
            match out.len().checked_sub(most) {
                Some(over) if over > 0 && room > 0 => room = room.saturating_sub(over),
                _ => return out,
            }
        }
    }

    /// Whether it says nothing of what was asked for, as `yes, go on` does.
    fn is_small(&self) -> bool {
        const SMALL: &[&str] = &[
            "a", "again", "agreed", "ahead", "all", "and", "carry", "continue", "cool", "correct",
            "do", "done", "exactly", "fine", "go", "good", "great", "it", "just", "k", "keep",
            "going", "lgtm", "looks", "me", "more", "next", "nice", "no", "nope", "now", "ok",
            "okay", "on", "perfect", "please", "pls", "proceed", "resume", "retry", "right",
            "sure", "thank", "thanks", "that", "the", "then", "this", "to", "try", "ty", "yeah",
            "yep", "yes", "you", "yup", "y", "n",
        ];
        let words = self.text.split(|c: char| !c.is_alphanumeric());
        let mut words = words.filter(|word| !word.is_empty());
        let says = |word: &str| {
            let number = word.bytes().all(|b| b.is_ascii_digit());
            // A choice among the agent's: `b`, `2`.
            let letter = word.len() == 1;
            !(number || letter || SMALL.contains(&word.to_lowercase().as_str()))
        };
        matches!(self.by, By::Prompt(_)) && !words.any(says)
    }

    /// What names it, for the user to delete it by.
    fn id(&self) -> String {
        let text = format!("{}\0{}", self.at, self.text);
        let mut id = dffy_core::cache::digest(text.as_bytes())
            .to_hex()
            .to_string();
        // ASCII throughout, so any byte is a boundary.
        id.truncate(8);
        id
    }
}

/// `text`, less of its middle when it's over `most` bytes: what was asked is
/// mostly at its start, or at its end after something pasted.
fn clip(text: &str, most: usize) -> String {
    const CUT: &str = "\n[… cut …]\n";
    if text.len() <= most {
        return text.to_owned();
    }
    let room = most.saturating_sub(CUT.len());
    let mut head = room / 4 * 3;
    while !text.is_char_boundary(head) {
        head -= 1;
    }
    let mut tail = text.len() - (room - room / 4 * 3);
    while !text.is_char_boundary(tail) {
        tail += 1;
    }
    format!("{}{CUT}{}", &text[..head], &text[tail..])
}

/// Deletes what's too old of what's kept in `repo`'s working tree.
pub(crate) fn expire(repo: &Repo) {
    if let Some(path) = kept::path(repo) {
        kept::read(&path, SystemTime::now()).ok();
    }
}

/// Where dffy run in `dir` keeps them.
fn file(dir: Option<&Path>) -> Result<std::path::PathBuf, Error> {
    let repo = Repo::discover(&crate::base_dir(dir)?)?;
    kept::path(&repo).ok_or_else(|| {
        Error::fatal("this repository's git directory isn't yours, so no prompt is kept in it")
    })
}

/// `dffy asked`: all that's kept in this working tree.
pub(crate) fn list(dir: Option<&Path>, ctx: &Ctx) -> Result<ExitCode, Error> {
    let entries = kept::read(&file(dir)?, SystemTime::now()).map_err(Error::fatal)?;
    let mut c = Canvas::default();
    if entries.is_empty() {
        c.line(Role::Dim, "nothing is kept in this working tree");
    }
    for (i, Entry { request, place }) in entries.iter().enumerate() {
        if i > 0 {
            c.end_line();
        }
        c.push(Role::Dim, &request.id());
        let who = match &request.by {
            By::Prompt(agent) => one_line(agent),
            By::Hand(_) => "by hand".to_owned(),
        };
        c.push(Role::Plain, &format!(" {who}"));
        let on = match (&place.branch, &place.head) {
            (Some(branch), _) => format!(", branch {}", one_line(branch)),
            (None, Some(head)) => format!(", at {}", one_line(head.get(..8).unwrap_or(head))),
            (None, None) => String::new(),
        };
        c.push(Role::Dim, &format!(", {}{on}", one_line(&request.at)));
        c.end_line();
        for line in lines(&request.text) {
            c.spaces(Role::Plain, 2);
            c.line(Role::Plain, &line);
        }
    }
    if !ctx.config.keep_prompts {
        c.end_line();
        c.line(Role::Dim, "keep-prompts is off: no new prompt is kept");
    }
    crate::write_stdout(ctx, &c)
}

/// `dffy asked rm`: deletes those with these `ids`, or the file.
pub(crate) fn rm(dir: Option<&Path>, ids: &[String], all: bool) -> Result<ExitCode, Error> {
    use std::io::Write as _;
    let path = file(dir)?;
    let now = SystemTime::now();
    let mut out = std::io::stdout().lock();
    if all {
        kept::delete(&path).map_err(Error::fatal)?;
        writeln!(out, "deleted what was kept in this working tree")?;
        return Ok(ExitCode::SUCCESS);
    }
    let entries = kept::read(&path, now).map_err(Error::fatal)?;
    for id in ids {
        if !entries.iter().any(|e| e.request.id() == *id) {
            return Err(Error::Fatal {
                message: format!("nothing kept has the id {id}"),
                hint: Some("dffy asked lists them with their ids".to_owned()),
            });
        }
    }
    let mut gone = 0;
    kept::update(&path, now, |list| {
        let before = list.len();
        list.retain(|entry| !ids.contains(&entry.request.id()));
        gone = before - list.len();
        true
    })
    .map_err(Error::fatal)?;
    writeln!(out, "deleted {gone}")?;
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) use tests::say_in;
