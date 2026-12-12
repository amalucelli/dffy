//! `dffy asked add`: an agent's hook, which hands over what the user just
//! typed. It runs on every prompt, so it's quick and says nothing, whatever
//! goes wrong.

use std::io::{self, IsTerminal as _, Read as _};
use std::path::Path;
use std::time::SystemTime;

use dffy_core::git::Repo;

use super::kept::{self, Entry, Place};
use super::{By, MAX_TEXT, Request, clip};
use crate::plugin::json::{self, Value};
use crate::review;

/// The most of a hook's input that's read, in bytes.
const MAX_INPUT: u64 = 4 << 20;

/// Set in what `dffy-agent` runs, where the user's hooks run too: the
/// prompt is dffy's.
const ASK: &str = "DFFY_ASK";

/// Keeps the prompt on stdin, as the user's to `agent`, when `keep` says to:
/// the JSON that hooks get, whose `prompt` it is, and whose `cwd` is where
/// it was typed, unless `dir` says.
pub(crate) fn hear(dir: Option<&Path>, agent: &str, keep: bool) {
    let stdin = io::stdin();
    if stdin.is_terminal() {
        return;
    }
    let mut input = Vec::new();
    let mut stdin = stdin.lock();
    let read = stdin.by_ref().take(MAX_INPUT).read_to_end(&mut input);
    // All of it is taken, as the agent may mind a pipe that closes early.
    io::copy(&mut stdin, &mut io::sink()).ok();
    if read.is_ok() && keep && std::env::var_os(ASK).is_none() {
        keep_prompt(dir, agent, &input, SystemTime::now());
    }
}

/// `None` when it isn't kept.
pub(super) fn keep_prompt(
    dir: Option<&Path>,
    agent: &str,
    input: &[u8],
    now: SystemTime,
) -> Option<()> {
    let input = json::parse(input).ok()?;
    let text = |key| input.get(key).and_then(Value::as_str);
    // A subagent's, whose prompts the agent writes.
    if text("agent_id").is_some() {
        return None;
    }
    let text_asked = request(text("prompt")?)?;
    let base = crate::base_dir(dir.or_else(|| text("cwd").map(Path::new))).ok()?;
    let repo = Repo::discover(&base).ok()?;
    repo.workdir()?;
    let entry = Entry {
        request: Request {
            text: text_asked,
            at: review::timestamp(now),
            by: By::Prompt(agent.to_owned()),
        },
        place: Place::of(&repo),
    };
    kept::update(&kept::path(&repo)?, now, |list| {
        // As a prompt on a schedule comes again and again.
        let same = |old: &Entry| {
            (&old.request.text, &old.request.by, &old.place)
                == (&entry.request.text, &entry.request.by, &entry.place)
        };
        let new = !list.iter().any(same);
        if new {
            list.push(entry);
        }
        new
    })
    .ok()
}

/// What `prompt` asks for, as it's kept; `None` when that's nothing the user
/// typed, or a command to the agent itself.
pub(super) fn request(prompt: &str) -> Option<String> {
    let mut text = String::new();
    for line in prompt.lines() {
        // Around what was pasted.
        let tag = line.trim_start_matches(['<', '/']);
        if line.starts_with('<') && tag.starts_with("pasted_content ") {
            continue;
        }
        text.push_str(without_images(line).trim_end());
        text.push('\n');
    }
    let text = text.trim();
    let unasked = text.is_empty() || is_command(text) || is_notice(text) || is_handover(text);
    (!unasked).then(|| clip(text, MAX_TEXT))
}

/// `line` less what stands for a pasted image, such as `[Image #1]`.
fn without_images(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(start) = rest.find("[Image") {
        let (before, image) = rest.split_at(start);
        let after = &image["[Image".len()..];
        let stands = after.starts_with(" #") || after.starts_with(": source: ");
        if let Some(end) = image.find(']').filter(|_| stands) {
            out.push_str(before);
            rest = &image[end + 1..];
        } else {
            let taken = start + "[Image".len();
            out.push_str(&rest[..taken]);
            rest = &rest[taken..];
        }
    }
    out.push_str(rest);
    out
}

/// Whether `text` runs one of the agent's commands: `/model`, and not a path
/// such as `/etc/hosts`.
fn is_command(text: &str) -> bool {
    let word = text.split_whitespace().next().unwrap_or_default();
    word.strip_prefix('/').is_some_and(|name| {
        let named = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | ':' | '.');
        !name.is_empty() && name.chars().all(named)
    })
}

/// Whether `text` is the agent's own to itself, such as that a task ended:
/// `<task-notification>…</task-notification>`.
fn is_notice(text: &str) -> bool {
    let Some(rest) = text.strip_prefix('<') else {
        return false;
    };
    let named = |c: char| c.is_ascii_lowercase() || c == '-';
    let name = &rest[..rest.find(|c| !named(c)).unwrap_or(rest.len())];
    name.contains('-') && rest.contains(&format!("</{name}>"))
}

/// Whether `text` is the line that hands threads over, which says nothing of
/// what they ask for ([`review::prompt`]).
fn is_handover(text: &str) -> bool {
    text.starts_with("Address dffy review thread ")
        || text.starts_with("Address the open dffy review threads:")
}
