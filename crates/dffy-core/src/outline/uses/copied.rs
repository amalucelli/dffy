//! New code that the repository has already, and new code that it has no
//! use for. Both take all the code there is, so [`Codebase`] tells.

use std::ops::Range;

use gix::bstr::BStr;

use super::{At, Codebase, Def, File, Uses, reach, to_u32};
use crate::outline::{Facts, Mark, Place};
use crate::view::Side;

/// A new function that's another one's copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Copied<'a> {
    /// The file it's in.
    pub path: &'a BStr,
    /// Where it is.
    pub place: Place,
    /// The file of the one that it's a copy of, on the new side.
    pub of: &'a BStr,
    /// That one's lines, 0-based.
    pub lines: Range<usize>,
    /// It's word for word the same. Otherwise it calls things by other
    /// names.
    pub exact: bool,
}

/// New code that nothing names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unused<'a> {
    /// The file it's in.
    pub path: &'a BStr,
    /// Where it is.
    pub place: Place,
}

/// Code that came from another file as it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Came<'a> {
    /// The file it's in now.
    pub path: &'a BStr,
    /// Where it is.
    pub place: Place,
    /// The file it was in.
    pub from: &'a BStr,
}

impl Uses {
    /// The code that moved from one file to another, as [`Uses::moved`]
    /// says, tests left out.
    #[must_use]
    pub fn came(&self) -> Vec<Came<'_>> {
        let mut out: Vec<Came> = (self.new_code())
            .filter_map(|(path, at, def)| {
                let end = self.other_end(at, def).filter(|end| end.0 != at.0)?;
                Some(Came {
                    path,
                    place: new_place(def),
                    from: self.file(end.0)?.path.as_ref(),
                })
            })
            .collect();
        out.sort_unstable_by_key(|of| (of.path, of.place.lines.start));
        out
    }

    /// The new functions, of some length, that another function, as
    /// `codebase` has them, is the same as. Of those that are copies of each
    /// other alone the first isn't said to be one. Tests are left out, and
    /// what moved.
    #[must_use]
    pub fn copied<'a>(&'a self, codebase: &'a Codebase) -> Vec<Copied<'a>> {
        let mut out = Vec::new();
        for (path, at, def) in self.new_code() {
            let Some(twin) = def.twin else { continue };
            let place = new_place(def);
            let here = (path, place.lines.start);
            // What else is the same, the first of those there are.
            let other = |key: u64, exact: bool| {
                let all = codebase.twins.get(&(key, exact))?.iter();
                let mut all = all.map(|(of, lines)| (of.as_ref(), lines));
                all.find(|&(of, lines): &(&BStr, &Range<usize>)| {
                    let there = (of, lines.start);
                    there < here || (there > here && !self.is_new(there))
                })
            };
            let found = other(twin.exact, true).map(|of| (of, true));
            let found = found.or_else(|| Some((other(twin.alike?, false)?, false)));
            let moved = self.other_end(at, def).is_some();
            if let Some(((of, lines), exact)) = found.filter(|_| !moved) {
                out.push(Copied {
                    path,
                    place,
                    of,
                    lines: lines.clone(),
                    exact,
                });
            }
        }
        out.sort_unstable_by_key(|of| (of.path, of.place.lines.start));
        out
    }

    /// The new functions, types and constants whose name nothing else in
    /// the repository has, as `codebase` has it, in code, text or data, and
    /// that no code outside it may name.
    #[must_use]
    pub fn unused<'a>(&'a self, codebase: &Codebase) -> Vec<Unused<'a>> {
        let mut out = Vec::new();
        for (path, at, def) in self.new_code() {
            let hidden = def.facts.is(Facts::HIDDEN)
                || (def.facts.is(Facts::SHOWN) && codebase.is_closed(path));
            let alone = hidden && codebase.is_said_once(def.name);
            if alone && self.other_end(at, def).is_none() {
                out.push(Unused {
                    path,
                    place: new_place(def),
                });
            }
        }
        out.sort_unstable_by_key(|of| (of.path, of.place.lines.start));
        out
    }

    /// The items that the change adds, tests' and examples' left out.
    fn new_code(&self) -> impl Iterator<Item = (&BStr, At, &Def)> {
        let files = (0..).zip(&self.files);
        let files = files.filter_map(|(id, file)| Some((id, file.as_ref()?)));
        let code = files.filter(|(_, file)| !file.tests && !reach::is_example(file.path.as_ref()));
        code.flat_map(|(id, file): (u32, &File)| {
            let items = file.items.iter().enumerate();
            let new = items.filter(|(_, def)| def.mark == Some(Mark::New) && !def.test);
            new.map(move |(i, def)| (file.path.as_ref(), (id, to_u32(i)), def))
        })
    }

    /// Whether the change adds what starts on a line of a file.
    fn is_new(&self, (path, line): (&BStr, usize)) -> bool {
        let file = self.ids.get(path).and_then(|&id| self.file(id));
        let mut items = file.into_iter().flat_map(|file| &file.items);
        items.any(|def| def.mark == Some(Mark::New) && def.lines.0 as usize == line)
    }
}

/// Where `def`, which is new, is.
fn new_place(def: &Def) -> Place {
    Place {
        side: Side::New,
        lines: def.lines.0 as usize..def.lines.1 as usize,
    }
}

#[cfg(test)]
mod tests;
