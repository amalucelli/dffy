//! What a change does that nothing finds by itself: a compiler finds a
//! caller that a signature no longer fits, but not one that relied on what
//! a function did.

use std::cmp::Reverse;

use gix::bstr::BStr;

use super::{Codebase, Def, File, Reach, Uses, to_u32};
use crate::highlight::{DefinitionKind, is_function};
use crate::outline::{Facts, Id, Mark, Place};
use crate::view::Side;

/// What changed silently.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Silently {
    /// What a function does, whether or not its declaration changed too.
    Body,
    /// The value of a constant, or what a variable or a field starts as.
    Value,
    /// It's gone, in a language nothing checks before it runs, and code has
    /// its name still, which nothing else does.
    Gone,
}

/// Existing code that a change changes silently.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Silent<'a> {
    /// The file it's in.
    pub path: &'a BStr,
    /// The item it is, by its index in [`crate::outline::Outline::items`].
    pub item: usize,
    /// Which that is.
    pub id: &'a Id,
    /// Where it is, or was.
    pub place: Place,
    /// What makes it worth a look.
    pub risk: Risk,
    /// Its body changed and nothing else, as [`Mark::BodyOnly`] says; else
    /// no more than that it changed is known.
    pub body_only: bool,
}

/// What makes a silent change worth a look.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Risk {
    /// What changed.
    pub what: Silently,
    /// Little of it did.
    pub slight: bool,
    /// How many other files use it, or have its name when it's gone, as far
    /// as names tell. Tests are left out.
    pub files: usize,
    /// How many definitions do, its own file's among them, or files when
    /// it's gone.
    pub users: usize,
    /// Whether a test reaches it.
    pub reach: Reach,
}

impl Risk {
    /// How much looking at it is worth: by what uses it, less when little of
    /// it changed, and less the surer a test would have failed. A value has
    /// fewer uses than a function that matters as much.
    pub(crate) fn weight(self) -> usize {
        let what = match self.what {
            Silently::Value => 2,
            Silently::Body | Silently::Gone => 1,
        };
        let much = if self.slight { 1 } else { 2 };
        let unsure = match self.reach {
            Reach::No => 4,
            Reach::Unknown => 3,
            Reach::Through => 2,
            Reach::Directly => 1,
        };
        (4 * self.files + self.users) * what * much * unsure
    }
}

/// Whether nothing checks, before it runs, that code in `language` uses what
/// is there, as it's declared.
pub(crate) fn is_unchecked(language: &str) -> bool {
    matches!(
        language,
        "bash" | "elixir" | "javascript" | "lua" | "php" | "python" | "ruby"
    )
}

impl Uses {
    /// The existing code that the change changes silently, the most worth a
    /// look first: what most relies on and no test reaches, as `codebase`,
    /// of the new side, says. Without it, nothing is said: what relies on
    /// the code is mostly left alone by the change. What nothing is seen to
    /// use is left out.
    #[must_use]
    pub fn silent(&self, codebase: Option<&Codebase>) -> Vec<Silent<'_>> {
        let Some(codebase) = codebase else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for file in self.files.iter().flatten().filter(|file| !file.tests) {
            for (item, def) in file.items.iter().enumerate() {
                out.extend(self.silent_item(file, (item, def), codebase));
            }
        }
        out.sort_by_key(|of| (Reverse(of.risk.weight()), of.path, of.item));
        out
    }

    fn silent_item<'a>(
        &'a self,
        file: &'a File,
        (item, def): (usize, &'a Def),
        codebase: &Codebase,
    ) -> Option<Silent<'a>> {
        let path: &BStr = file.path.as_ref();
        let id = def.id.as_deref().filter(|_| !def.test)?;
        let silent = |risk| Silent {
            path,
            item,
            id,
            place: Place {
                side: if def.removed() { Side::Old } else { Side::New },
                lines: def.lines.0 as usize..def.lines.1 as usize,
            },
            risk,
            body_only: def.mark == Some(Mark::BodyOnly),
        };
        if def.removed() {
            if !is_unchecked(file.language()) || !def.several_words {
                return None;
            }
            let at = (*self.ids.get(path)?, to_u32(item));
            let files = codebase.naming(def);
            let gone = files > 0 && self.other_end(at, def).is_none();
            return gone.then(|| {
                silent(Risk {
                    what: Silently::Gone,
                    slight: false,
                    files,
                    users: files,
                    reach: Reach::Unknown,
                })
            });
        }
        let kept = matches!(def.mark, Some(Mark::BodyOnly | Mark::Changed));
        if !kept || !def.facts.is(Facts::EDITED) {
            return None;
        }
        let what = match def.kind {
            kind if is_function(kind) => Silently::Body,
            DefinitionKind::Constant
            | DefinitionKind::Static
            | DefinitionKind::Variable
            | DefinitionKind::Field => Silently::Value,
            _ => return None,
        };
        let known = codebase.known(path, def).filter(|known| known.users > 0)?;
        Some(silent(Risk {
            what,
            slight: def.facts.is(Facts::MOSTLY_KEPT),
            files: known.files,
            users: known.users,
            reach: known.reach,
        }))
    }
}
