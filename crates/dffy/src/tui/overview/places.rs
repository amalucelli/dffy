//! The places to look at, in words: what each is, what its change means and
//! why it's one. They're parts and files: what of a definition could break
//! is listed apart from them.

use std::collections::HashMap;

use dffy_core::bstr::{BStr, ByteSlice as _};
use dffy_core::outline::{Reach, Risk, Silently};
use dffy_core::overview::{At, Because, Overview, Spot, State};

use super::{file_name, file_names};
use crate::render::{escape, thousands};
use crate::review::groups::summary::Summary;
use crate::review::session::plural;

/// A place to look at, escaped.
#[derive(Debug, Clone)]
pub(crate) struct Place {
    /// Which, for the user's mark.
    pub spot: Spot,
    pub name: String,
    /// What changed.
    pub means: String,
    /// Why it's one.
    pub why: String,
}

/// `spots` of `overview` in words, the parts called as an agent's `summary`
/// has them.
pub(super) fn places(spots: &[Spot], overview: &Overview, summary: Option<&Summary>) -> Vec<Place> {
    let files: Vec<&BStr> = (spots.iter())
        .filter_map(|spot| match &spot.at {
            At::File(path) => Some(path.as_bstr()),
            At::Definition { .. } | At::Part(_) => None,
        })
        .collect();
    let names: HashMap<&BStr, String> = files.iter().copied().zip(file_names(&files)).collect();
    let place = |spot: &Spot| Place {
        spot: spot.clone(),
        name: match &spot.at {
            At::File(path) => names[path.as_bstr()].clone(),
            at => name(at, overview, summary),
        },
        means: means(spot, overview),
        why: why(spot, overview, summary),
    };
    spots.iter().map(place).collect()
}

fn name(at: &At, overview: &Overview, summary: Option<&Summary>) -> String {
    match at {
        At::Definition { id, .. } => {
            let name = escape(id.name.as_bytes());
            match id.container.as_deref() {
                Some(container) => format!("{}::{name}", escape(container.as_bytes())),
                None => name,
            }
        }
        At::File(path) => file_name(path.as_bstr()),
        At::Part(path) => {
            let parts = overview.parts();
            let part = parts.iter().position(|part| part.path() == *path);
            part.map_or_else(|| escape(path), |part| part_name(part, overview, summary))
        }
    }
}

/// What part `part` is called: by an agent, or else by its folder.
fn part_name(part: usize, overview: &Overview, summary: Option<&Summary>) -> String {
    let Some(part) = overview.parts().get(part) else {
        return "another part".to_owned();
    };
    match (summary.and_then(|summary| summary.part(part)), &part.name) {
        (Some(words), _) => escape(words.name.as_bytes()),
        (None, Some(name)) => escape(name.as_bytes()),
        (None, None) => "other files".to_owned(),
    }
}

/// How many of its lines changed.
fn means(spot: &Spot, overview: &Overview) -> String {
    let lines = |added: usize, removed: usize| match removed {
        0 => format!("+{}", thousands(added)),
        _ => format!("+{} -{}", thousands(added), thousands(removed)),
    };
    let lines = |state: State, (added, removed)| match state {
        State::New if added == 1 => "new, 1 line".to_owned(),
        State::New => format!("new, {} lines", thousands(added)),
        State::Removed => "removed".to_owned(),
        State::Changed if added + removed == 1 => format!("{} line", lines(added, removed)),
        State::Changed => format!("{} lines", lines(added, removed)),
    };
    match &spot.at {
        At::Definition { place, .. } => plural(place.lines.len(), "line"),
        At::File(path) => {
            let file = overview.files().iter().find(|file| file.path == *path);
            file.map_or_else(String::new, |of| lines(of.state, (of.added, of.removed)))
        }
        At::Part(path) => {
            let part = overview.parts().iter().find(|part| part.path() == *path);
            part.map_or_else(String::new, |of| lines(of.state, (of.added, of.removed)))
        }
    }
}

/// Why `spot` is a place to look at, the strongest reason first. Its
/// reasons are of what's in it.
fn why(spot: &Spot, overview: &Overview, summary: Option<&Summary>) -> String {
    let reasons = &spot.reasons;
    let unreached = reasons
        .iter()
        .any(|why| matches!(why, Because::Unreached(_)));
    // As what could break words them.
    let in_files = |files: usize| match files {
        1 => "in another file".to_owned(),
        n => format!("in {} files", thousands(n)),
    };
    // Which functions use what changed silently and which files use what
    // it declares are two measures of the place, said as one reason.
    let used_by = |why: &Because| match *why {
        Because::Silent(risk) => risk.what != Silently::Gone,
        _ => false,
    };
    let paired = (reasons.iter())
        .find_map(|why| match *why {
            Because::BuiltWith(files) => Some(files),
            _ => None,
        })
        .filter(|_| reasons.iter().any(used_by));
    let mut out: Vec<String> = Vec::new();
    for reason in reasons {
        out.push(match *reason {
            Because::StillUsed => "changed code still uses what's gone from it".to_owned(),
            Because::Format => "what it accepts changed".to_owned(),
            Because::Looser => "its type got looser".to_owned(),
            Because::UsedIn(files) => format!("used {}, and no build checks them", in_files(files)),
            Because::BuiltWith(_) if paired.is_some() => continue,
            Because::BuiltWith(files) => format!("used {}", in_files(files)),
            Because::Exposed => "other programs may use it".to_owned(),
            Because::Silent(risk) => match paired.filter(|_| used_by(reason)) {
                Some(files) => format!("{} and {}", silent(risk), in_files(files)),
                None => silent(risk),
            },
            Because::Imports(part) => {
                format!("now imports {}", part_name(part, overview, summary))
            }
            Because::ImportedBy(1) => "new, and another part uses it".to_owned(),
            Because::ImportedBy(parts) => format!("new, and {parts} other parts use it"),
            Because::Powers(1) => "1 new power in it".to_owned(),
            Because::Powers(kinds) => format!("{kinds} new powers in it"),
            Because::Unreached(n) => {
                format!("no test reaches {} in it", plural(n, "function"))
            }
            // As what's worth a look says it.
            Because::Untested(1) => "1 new function in it no test calls directly".to_owned(),
            Because::Untested(n) => format!("{n} new functions in it no test calls directly"),
            Because::New => "much of what's new".to_owned(),
            Because::Marked => "much of what's new, marked as generated".to_owned(),
            Because::Edited => "among the files changed most".to_owned(),
        });
        if let Because::Silent(Risk {
            reach: Reach::No, ..
        }) = reason
            && !unreached
        {
            out.push("no test reaches that".to_owned());
        }
    }
    if let At::Definition { path, .. } = &spot.at {
        out.push(file_name(path.as_bstr()));
    }
    out.join(" · ")
}

/// Why what `risk` says changed silently in a place is worth a look.
fn silent(risk: Risk) -> String {
    match risk.what {
        Silently::Gone => {
            let files = plural(risk.files, "file");
            format!("the code of {files} still names something gone from it")
        }
        Silently::Body | Silently::Value => format!("used by {}", plural(risk.users, "function")),
    }
}
