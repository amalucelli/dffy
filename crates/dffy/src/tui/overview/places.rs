//! The places to look at, in words: what each is, what its change means and
//! why it's one.

use dffy_core::bstr::{BStr, ByteSlice as _};
use dffy_core::outline::{Reach, Risk, Silently, Uses};
use dffy_core::overview::{At, Because, Breaks, Means, Overview, Spot, State};

use super::file_name;
use crate::render::{escape, thousands};
use crate::review::groups::summary::Summary;
use crate::review::session::plural;

/// A place to look at, escaped.
#[derive(Debug, Clone)]
pub(crate) struct Place {
    /// Which, for the user's mark.
    pub spot: Spot,
    pub name: String,
    /// What its change means, or else what changed.
    pub means: String,
    /// Why it's one.
    pub why: String,
}

/// `spots` of `overview` in words, the parts called as an agent's `summary`
/// has them.
pub(super) fn places(
    spots: &[Spot],
    overview: &Overview,
    uses: &Uses,
    summary: Option<&Summary>,
) -> Vec<Place> {
    let breaks = overview.breaks(uses);
    let place = |spot: &Spot| Place {
        spot: spot.clone(),
        name: name(&spot.at, overview, summary),
        means: means(spot, overview, &breaks),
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

fn means(spot: &Spot, overview: &Overview, breaks: &Breaks) -> String {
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
        At::Definition { path, id, place } => {
            let told = overview.means(path.as_bstr(), id);
            if !told.is_empty() {
                return said(told);
            }
            let broken = breaks.list.iter().find(|of| {
                let path: &BStr = path.as_ref();
                of.path == path && of.of.iter().any(|broken| broken.id == id)
            });
            let gone = |of: &&dffy_core::overview::Break| {
                of.of.iter().all(|broken| broken.declaration.new.is_none())
            };
            let silent = spot.reasons.iter().find_map(|why| match why {
                Because::Silent(risk) => Some(risk.what),
                _ => None,
            });
            match (broken, silent) {
                (_, Some(Silently::Gone)) => "removed".to_owned(),
                (Some(of), _) if gone(&of) => "removed".to_owned(),
                (Some(_), _) => "declared differently".to_owned(),
                (None, Some(Silently::Body)) => "does something else now".to_owned(),
                (None, Some(Silently::Value)) => "has another value now".to_owned(),
                (None, None) => plural(place.lines.len(), "line"),
            }
        }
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

/// What a declaration's change means for the code that uses it.
fn said(means: &[Means]) -> String {
    let mut out: Vec<String> = Vec::new();
    let word = |text: &str| escape(text.as_bytes());
    let mut listed = |says: &str, name: &dyn Fn(&Means) -> Option<String>| {
        let names: Vec<String> = means.iter().filter_map(name).collect();
        if !names.is_empty() {
            out.push(format!("{says} {}", names.join(", ")));
        }
    };
    listed("callers must now pass", &|of| match of {
        Means::Takes {
            name,
            optional: false,
        } => Some(word(name)),
        _ => None,
    });
    listed("callers can now pass", &|of| match of {
        Means::Takes {
            name,
            optional: true,
        } => Some(word(name)),
        _ => None,
    });
    listed("callers no longer pass", &|of| match of {
        Means::Drops(name) => Some(word(name)),
        _ => None,
    });
    listed("has a new", &|of| match of {
        Means::Gains(name) => Some(word(name)),
        _ => None,
    });
    listed("no longer has", &|of| match of {
        Means::Loses(name) => Some(word(name)),
        _ => None,
    });
    out.extend(means.iter().filter_map(|of| {
        Some(match of {
            Means::Reordered => "takes the same in another order".to_owned(),
            Means::Returns { old, new } => {
                let gives = |of: &Option<Box<str>>| match of {
                    Some(text) => word(text),
                    None => "nothing".to_owned(),
                };
                format!("returns {}, not {}", gives(new), gives(old))
            }
            Means::Async(true) => "callers must now wait for it".to_owned(),
            Means::Async(false) => "callers no longer wait for it".to_owned(),
            Means::Fallible(true) => "can fail now".to_owned(),
            Means::Fallible(false) => "can't fail now".to_owned(),
            Means::Optional(true) => "may return nothing now".to_owned(),
            Means::Optional(false) => "always returns something now".to_owned(),
            Means::Wider(true) => "more code may use it".to_owned(),
            Means::Wider(false) => "less code may use it".to_owned(),
            Means::Value { old, new } => format!("is {} now, not {}", word(new), word(old)),
            Means::Takes { .. } | Means::Drops(_) | Means::Gains(_) | Means::Loses(_) => {
                return None;
            }
        })
    }));
    out.join(", ")
}

/// Why `spot` is a place to look at, the strongest reason first.
fn why(spot: &Spot, overview: &Overview, summary: Option<&Summary>) -> String {
    let reasons = &spot.reasons;
    // Of a file or a part, they're of something in it.
    let alone = matches!(spot.at, At::Definition { .. });
    let has = |is: &dyn Fn(&Because) -> bool| reasons.iter().any(is);
    let declared = has(&|why| {
        matches!(
            why,
            Because::StillUsed
                | Because::Format
                | Because::Looser
                | Because::UsedIn(_)
                | Because::BuiltWith(_)
                | Because::Exposed
        )
    });
    let unreached = has(&|why| matches!(why, Because::Unreached(_)));
    let it = if alone { "it" } else { "what changed in it" };
    let used = |files: usize| match files {
        1 => format!("1 other file uses {it}"),
        n => format!("{} other files use {it}", thousands(n)),
    };
    let mut out: Vec<String> = Vec::new();
    for reason in reasons {
        out.push(match *reason {
            Because::StillUsed if alone => "changed code still uses it".to_owned(),
            Because::StillUsed => "changed code still uses what's gone from it".to_owned(),
            Because::Format => "what it accepts changed".to_owned(),
            Because::Looser => "its type got looser".to_owned(),
            Because::UsedIn(files) => format!("{}, and no build checks them", used(files)),
            Because::BuiltWith(files) => used(files),
            Because::Exposed => "other programs may use it".to_owned(),
            Because::Silent(risk) => silent(risk, alone, !declared),
            Because::Imports(part) => {
                format!("now imports {}", part_name(part, overview, summary))
            }
            Because::ImportedBy(1) => "new, and another part uses it".to_owned(),
            Because::ImportedBy(parts) => format!("new, and {parts} other parts use it"),
            Because::Unreached(1) if alone => "no test reaches it".to_owned(),
            Because::Unreached(n) => {
                format!("no test reaches {} in it", plural(n, "function"))
            }
            Because::New => "much of what's new".to_owned(),
            Because::Marked => "much of what's new, marked as generated".to_owned(),
            Because::Edited => "among the files changed most".to_owned(),
        });
        if let Because::Silent(Risk {
            reach: Reach::No, ..
        }) = reason
            && !unreached
        {
            out.push("no test reaches it".to_owned());
        }
    }
    if let At::Definition { path, .. } = &spot.at {
        out.push(file_name(path.as_bstr()));
    }
    out.join(" · ")
}

/// Why what `risk` says changed silently is worth a look: the place, when
/// it's `alone`, its signature the `same` or not, or something in it.
fn silent(risk: Risk, alone: bool, same: bool) -> String {
    let users = plural(risk.users, "function");
    match risk.what {
        Silently::Gone => {
            let files = plural(risk.files, "file");
            let it = if alone {
                "it"
            } else {
                "something gone from it"
            };
            format!("the code of {files} still names {it}")
        }
        _ if !alone => format!("what changed in it is used by {users}"),
        Silently::Body if same => format!("same signature, used by {users}"),
        Silently::Body | Silently::Value => format!("used by {users}"),
    }
}
