//! The files of a diff, to find what a walkthrough names in before it's
//! kept: each name is given what it's found again by, or why there's no such
//! thing and what there is.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

use dffy_core::annotation::Anchor;
use dffy_core::bstr::{BString, ByteSlice as _};
use dffy_core::diff::Text;
use dffy_core::document::Side;
use dffy_core::git::FileDiff;
use dffy_core::outline;
use dffy_core::suggest::closest;

use super::super::sorted::{Changed, Sorted};
use super::found::{File, NamesIn};
use super::{Name, Page, Walkthrough, Was, Which};
use crate::review::session::plural;

/// The most names offered for one that isn't there.
const OFFERED: usize = 6;

/// What reads a file by its path.
type Reads<'a> = Box<dyn Fn(&str) -> Option<Text> + 'a>;

/// A diff's files, read whole.
pub(in crate::review::groups) struct Files<'a> {
    pub changed: Vec<Changed>,
    /// The diffs of those that could be read, by path.
    pub diffs: HashMap<BString, Cow<'a, FileDiff>>,
    /// What a renamed file was called, and is.
    pub renamed: HashMap<String, String>,
    /// What reads a file that the diff doesn't list, as it's on its new side.
    pub unlisted: Reads<'a>,
}

impl Files<'_> {
    /// Gives each name of `page` what it's found again by. Those that name
    /// nothing leave it, each with why, and the boxes of these.
    pub(in crate::review::groups) fn settle(&self, page: &mut Page) -> Vec<String> {
        let mut wrong = Vec::new();
        let mut left = Vec::with_capacity(page.changes.len());
        let mut now = Vec::with_capacity(page.changes.len());
        for mut name in std::mem::take(&mut page.changes) {
            match self.find(&mut name) {
                Ok(()) => {
                    left.push(Some(now.len()));
                    now.push(name);
                }
                Err(why) => {
                    left.push(None);
                    wrong.push(why);
                }
            }
        }
        page.changes = now;
        if !page.renumber(&left) {
            page.diagram = None;
        }
        wrong
    }

    /// Gives `name` what it's found again by, or has one that has that be of
    /// the lines it's on now; `Err` says why it names nothing, and what's
    /// there that it may have meant.
    fn find(&self, name: &mut Name) -> Result<(), String> {
        if name.which == Which::Folder {
            return self.folder(name);
        }
        let path = name.path.as_bytes().as_bstr();
        if let Which::Unchanged { lines, anchor } = &mut name.which {
            let diff = self.diffs.get(path);
            let text = diff.map(|diff| diff.new.clone());
            let text = text.or_else(|| (self.unlisted)(&name.path));
            let Some(text) = text else {
                return Err(self.no_file(&name.path));
            };
            if !anchor.lines.is_empty() {
                let Some(now) = anchor.place(&text, lines.start).same() else {
                    return Err(format!("{}: they're gone", name.words()));
                };
                *lines = now;
            }
            if lines.end > text.len() {
                let len = plural(text.len(), "line");
                return Err(format!("{}: it has {len}", name.words()));
            }
            let changes = |diff: &FileDiff| {
                outline::changed_lines(diff)
                    .any(|(side, line)| side == Side::New && lines.contains(&line))
            };
            if diff.is_some_and(|diff| changes(diff)) {
                return Err(format!(
                    "{}: some of those changed, so leave out `unchanged`",
                    name.words()
                ));
            }
            if anchor.lines.is_empty() {
                *anchor = Anchor::new(&text, lines.clone());
            }
            return Ok(());
        }
        let Some(file) = self.changed.iter().find(|file| file.path() == path) else {
            return Err(self.no_file(&name.path));
        };
        let Some(diff) = self.diffs.get(path) else {
            if name.which != Which::File {
                return Err(format!(
                    "{} couldn't be read: name it by its path alone",
                    name.path
                ));
            }
            name.was = without_diff(file);
            return Ok(());
        };
        let read = File::new(diff, file.outline.as_deref(), &file.entries);
        if let Which::Lines {
            side,
            lines,
            anchor,
        } = &mut name.which
        {
            let text = match side {
                Side::Old => &diff.old,
                Side::New => &diff.new,
            };
            if anchor.lines.is_empty() {
                if lines.end <= text.len() {
                    *anchor = Anchor::new(text, lines.clone());
                }
            } else if let Some(now) = anchor.place(text, lines.start).same() {
                *lines = now;
            }
        }
        if read.find(&name.which).is_empty() {
            return Err(match &name.which {
                Which::Id(id) => self.no_id(id, file),
                _ => no_lines(name, diff),
            });
        }
        name.was = read.was(&name.which);
        Ok(())
    }

    fn folder(&self, name: &mut Name) -> Result<(), String> {
        let each = self.changed.iter().filter_map(|file| {
            let path = file.path().to_str_lossy().into_owned();
            path.starts_with(&name.path).then_some(())?;
            let was = match self.diffs.get(file.path()) {
                Some(diff) => {
                    let read = File::new(diff, file.outline.as_deref(), &file.entries);
                    read.was(&Which::Folder)
                }
                None => without_diff(file),
            };
            Some((path, was))
        });
        name.each = each.collect::<Vec<(String, Was)>>();
        if name.each.is_empty() {
            let folders = self.changed.iter().filter_map(|file| {
                let end = file.path().rfind_byte(b'/')?;
                Some(file.path()[..=end].to_str_lossy().into_owned())
            });
            let folders: Vec<String> = folders.collect();
            let near = near(std::iter::empty(), || {
                closest(&name.path, folders.iter().map(String::as_str))
            });
            return Err(format!(
                "nothing changed under {}{}",
                name.path,
                meant(&near)
            ));
        }
        Ok(())
    }

    /// Has the lines that `page` names that are all of some definitions name
    /// those instead, which stay on it after an edit.
    pub(in crate::review::groups) fn name_definitions(&self, page: &mut Page) {
        let mut left = Vec::with_capacity(page.changes.len());
        let mut now: Vec<Name> = Vec::with_capacity(page.changes.len());
        for name in std::mem::take(&mut page.changes) {
            let of = self.definitions(&name).filter(|of| !of.is_empty());
            let mut first = None;
            for name in of.unwrap_or_else(|| vec![name]) {
                let there = now.iter().position(|of| of.names(&name));
                first = first.or(there).or(Some(now.len()));
                if there.is_none() {
                    now.push(name);
                }
            }
            left.push(first);
        }
        page.changes = now;
        page.renumber(&left);
    }

    /// The definitions that `name`, some lines, is all of, if it's that.
    fn definitions(&self, name: &Name) -> Option<Vec<Name>> {
        matches!(name.which, Which::Lines { .. }).then_some(())?;
        let path = name.path.as_bytes().as_bstr();
        let file = self.changed.iter().find(|file| file.path() == path)?;
        let diff = self.diffs.get(path)?;
        let read = File::new(diff, file.outline.as_deref(), &file.entries);
        let found = read.find(&name.which);
        let whole = found.iter().map(|(at, lines)| {
            let at = (*at)?;
            let all = lines.as_ref().is_none_or(|lines| read.is_all(at, lines));
            let entry = file.entries.get(at).filter(|_| all)?;
            matches!(entry.what, super::super::What::Item(_)).then_some(())?;
            let which = Which::Id(entry.id.clone());
            Some(Name {
                was: read.was(&which),
                path: name.path.clone(),
                which,
                each: Vec::new(),
            })
        });
        whole.collect()
    }

    fn no_file(&self, path: &str) -> String {
        if let Some(now) = self.renamed.get(path) {
            return format!("{path} is {now} now");
        }
        let paths: Vec<String> = (self.changed.iter())
            .map(|file| file.path().to_str_lossy().into_owned())
            .collect();
        let paths = || paths.iter().map(String::as_str);
        let last = |path: &str| path.rsplit('/').next().unwrap_or_default().to_owned();
        let near = near(paths().filter(|of| last(of) == last(path)), || {
            closest(path, paths())
        });
        format!("{path} isn't in the diff{}", meant(&near))
    }

    fn no_id(&self, id: &str, file: &Changed) -> String {
        let path = file.path();
        let last = |id: &str| {
            let name = id.rsplit(':').next().unwrap_or_default();
            name.split('@').next().unwrap_or_default().to_owned()
        };
        let ids: Vec<&str> = file.entries.iter().map(|entry| entry.id.as_str()).collect();
        let near = near(
            ids.iter().copied().filter(|of| last(of) == last(id)),
            || closest(id, ids.iter().copied()),
        );
        if !near.is_empty() {
            return format!("{id} isn't a change in {path}{}", meant(&near));
        }
        let has = |file: &&Changed| file.entries.iter().any(|entry| entry.id == id);
        if let Some(other) = self.changed.iter().find(has) {
            let other = other.path();
            return format!("{id} isn't a change in {path}: it's in {other}");
        }
        if ids == ["file"] {
            return format!("{path} has no changes by id: name it by its path alone, or by lines");
        }
        let more = match ids.len().saturating_sub(OFFERED) {
            0 => String::new(),
            more => format!(" and {more} more"),
        };
        let some = ids[..ids.len().min(OFFERED)].join(", ");
        format!("{id} isn't a change in {path}: it has {some}{more}")
    }

    /// Where the diff's changes are in `walkthrough`.
    pub(super) fn sorted(&self, walkthrough: &Walkthrough) -> Sorted {
        let names = NamesIn::new(walkthrough);
        Sorted::new(walkthrough, &self.changed, |k: usize| {
            let file = &self.changed[k];
            let path = file.path();
            names.has(&path.to_str_lossy()).then(|| {
                let diff = self.diffs.get(path).map(|diff| &**diff);
                Arc::new(walkthrough.find(&names, file, diff))
            })
        })
    }
}

/// [`Was`] of `file`, whose diff is withheld, as one that may hold secrets or
/// where there's no room for it: what changes in it is known.
fn without_diff(file: &Changed) -> Was {
    Was {
        text: 0,
        change: file.entries.first().map_or(0, |entry| entry.file),
    }
}

impl Page {
    /// Leaves only those of its changes that are to `stay`, and no diagram
    /// that has another.
    pub(in crate::review::groups) fn keep(&mut self, stay: impl Fn(&Name) -> bool) {
        let mut left = Vec::with_capacity(self.changes.len());
        let mut count = 0;
        self.changes.retain(|name| {
            let stays = stay(name);
            left.push(stays.then_some(count));
            count += usize::from(stays);
            stays
        });
        if !self.renumber(&left) {
            self.diagram = None;
        }
    }

    /// Adds what `other` is about, and its diagram where there's none.
    pub(in crate::review::groups) fn take_in(&mut self, mut other: Self) {
        let mut now = Vec::with_capacity(other.changes.len());
        for name in std::mem::take(&mut other.changes) {
            let at = self.changes.iter().position(|of| of.names(&name));
            now.push(Some(at.unwrap_or(self.changes.len())));
            if at.is_none() {
                self.changes.push(name);
            }
        }
        if self.diagram.is_none() && other.renumber(&now) {
            self.diagram = other.diagram;
        }
    }

    /// Has the diagram's boxes be of the changes at `now`, by where they
    /// were. False when one's is gone.
    fn renumber(&mut self, now: &[Option<usize>]) -> bool {
        let boxes = self.diagram.iter_mut().flat_map(|of| &mut of.boxes);
        for (_, at) in boxes {
            match now[*at] {
                Some(now) => *at = now,
                None => return false,
            }
        }
        true
    }
}

/// The first few of `alike`, and the one closest to what was given.
fn near<'a>(
    alike: impl Iterator<Item = &'a str>,
    closest: impl FnOnce() -> Option<&'a str>,
) -> Vec<&'a str> {
    let mut near: Vec<&str> = alike.take(OFFERED).collect();
    near.extend(closest().filter(|of| !near.contains(of)));
    near
}

/// `: did you mean a, b or c?`, nothing without any.
fn meant(near: &[&str]) -> String {
    match near {
        [] => String::new(),
        [one] => format!(": did you mean {one}?"),
        [some @ .., last] => format!(": did you mean {} or {last}?", some.join(", ")),
    }
}

/// Why the lines `name` names are no change of `diff`'s file.
fn no_lines(name: &Name, diff: &FileDiff) -> String {
    let words = name.words();
    let Which::Lines { side, lines, .. } = &name.which else {
        return format!("{words} isn't a change");
    };
    let len = match side {
        Side::Old => diff.old.len(),
        Side::New => diff.new.len(),
    };
    if lines.end > len {
        return format!("{words}: that side of it has {}", plural(len, "line"));
    }
    let changed: Vec<usize> = outline::changed_lines(diff)
        .filter(|(of, _)| of == side)
        .map(|(_, line)| line)
        .collect();
    let unchanged = match side {
        Side::New => ". With \"unchanged\": true they're code to read beside it",
        Side::Old => "",
    };
    let far = |line: usize| line.abs_diff(lines.start).min(line.abs_diff(lines.end));
    let Some(at) = (0..changed.len()).min_by_key(|&at| far(changed[at])) else {
        return format!("{words}: nothing changed on that side{unchanged}");
    };
    let (mut first, mut last) = (at, at);
    while first > 0 && changed[first - 1] + 1 == changed[first] {
        first -= 1;
    }
    while last + 1 < changed.len() && changed[last] + 1 == changed[last + 1] {
        last += 1;
    }
    let (first, last) = (changed[first] + 1, changed[last] + 1);
    format!(
        "{words}: none of those changed, and the nearest that did are {first}-{last}{unchanged}"
    )
}
