//! Annotations: ranges of a file's lines that something outside the diff
//! holds on to, each with the text it was made on, and where they land on a
//! version of the file. An annotation records its lines as they were; when
//! the file changed since, its anchor text finds them again, or what's in
//! their place, which it isn't known to hold for, or tells they're gone.
//! What an annotation says and how it's drawn is the host's: here
//! it's an id and the lines it's on. A suggestion made on anchored lines is
//! applied to the working tree through the same placement.
//!
//! Placement reads only the two sides of a file's diff, so a host runs it
//! off its main thread with the diff it loads. [`AnnotationSet`] stamps
//! each path with the generation its annotations last changed at, so a
//! placement made before a change is told apart from a current one, and a
//! change to one path re-places that path alone.
//!
//! Lines are 0-based lines of a side, as [`crate::diff::Text`] has them.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use gix::bstr::BString;

use crate::diff::Text;
use crate::document::Side;
use crate::git::{self, FileDiff, NewSide, Repo};

/// Lines of context an anchor keeps on each side of the anchored lines.
const CONTEXT: usize = 2;

/// How far from its recorded first line a moved anchor is looked for.
const NEARBY: usize = 1000;

/// Lines shown around a placed annotation that a gap hid.
pub(crate) const REVEAL_CONTEXT: usize = 2;

/// The anchored lines' text and up to two lines around them, each without
/// its `\n` and decoded lossily.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Anchor {
    /// The lines just above, nearest last.
    pub before: Vec<String>,
    /// The anchored lines.
    pub lines: Vec<String>,
    /// The lines just below, nearest first.
    pub after: Vec<String>,
}

impl Anchor {
    /// The lines `range` of `text`, a non-empty range within it, with their
    /// context.
    #[must_use]
    pub fn new(text: &Text, range: Range<usize>) -> Self {
        let line = |i| String::from_utf8_lossy(without_newline(text.line(i))).into_owned();
        Self {
            before: (range.start.saturating_sub(CONTEXT)..range.start)
                .map(line)
                .collect(),
            after: (range.end..(range.end + CONTEXT).min(text.len()))
                .map(line)
                .collect(),
            lines: range.map(line).collect(),
        }
    }

    /// Where the anchored lines are in `text`, recorded as starting at line
    /// `at`, or what's in their place now. All of it is looked for within
    /// 1000 lines of `at` and compared whole, and what's found twice isn't
    /// found:
    ///
    /// 1. Where they are by [`Anchor::exact`].
    /// 2. Between the lines of context, when those of both sides are still
    ///    there in order with few enough lines between. That's where the
    ///    lines were, whatever equals them elsewhere.
    /// 3. Beside the context of one side, which is nowhere else. Else on
    ///    their own, when they have a letter or a digit and neither side's
    ///    context is left anywhere to say that they were there.
    ///
    /// Context counts in 2 and 3 only when it has two different words: a
    /// blank line and an `end` or a brace are beside many lines. Without
    /// context above, lines recorded as the file's first are between its
    /// start and what's below. Its end never stands for context below: an
    /// anchor that another program wrote may just have left that out (see
    /// [`Anchor::place_own`]).
    #[must_use]
    pub fn place(&self, text: &Text, at: usize) -> Place {
        self.place_by(text, at, false)
    }

    /// [`Anchor::place`] of an anchor that [`Anchor::new`] is known to have
    /// made: without context below, its lines were the file's last, so
    /// they're between what's above and the file's end.
    #[must_use]
    pub fn place_own(&self, text: &Text, at: usize) -> Place {
        self.place_by(text, at, self.after.is_empty())
    }

    /// [`Anchor::place`], of lines that were the file's `last` or not known
    /// to be.
    fn place_by(&self, text: &Text, at: usize, last: bool) -> Place {
        match self.find(text, at) {
            Ok(lines) => Place::Same(lines),
            Err(Missing::Repeated) => Place::Lost,
            Err(Missing::Gone) if self.lines.is_empty() || text.is_empty() => Place::Lost,
            Err(Missing::Gone) => self.follow(text, at, last),
        }
    }

    /// Where the anchored lines are in `text` by the rule for a caller that
    /// writes there: at `at`, where they're recorded as starting, when they
    /// still match, else wherever the lines and all their context appear
    /// exactly once within 1000 lines of it.
    #[must_use]
    pub fn exact(&self, text: &Text, at: usize) -> Option<Range<usize>> {
        self.find(text, at).ok()
    }

    /// [`Anchor::place_by`] for lines that aren't where [`Anchor::exact`]
    /// looks.
    fn follow(&self, text: &Text, at: usize, last: bool) -> Place {
        let len = self.lines.len();
        let most = most_between(len);
        let far = at.saturating_add(NEARBY);
        let near = at.saturating_sub(NEARBY)..text.len().min(far.saturating_add(len + most)) + 1;
        let whole = |side: &[String]| -> Vec<usize> {
            if side.is_empty() {
                return Vec::new();
            }
            (near.clone())
                .filter(|&first| matches_at(text, first, side))
                .collect()
        };
        let (above, below) = (whole(&self.before), whole(&self.after));

        let end = [text.len()];
        let ends = if last { &end[..] } else { &below };
        if let Some(between) = self.between((at, most), &above, ends) {
            let mut there = (between.clone()).filter(|&first| {
                first + len <= between.end && matches_at(text, first, &self.lines)
            });
            let beside = |first| first == between.start || first + len == between.end;
            return match (there.next(), there.next()) {
                (Some(first), None) if beside(first) || has_word(&self.lines) => {
                    Place::Same(first..first + len)
                }
                _ if between.is_empty() => {
                    let next = between.start.saturating_sub(1);
                    Place::Changed(next..next + 1, Since::Removed)
                }
                _ => Place::Changed(between, Since::Edited),
            };
        }

        let all: Vec<usize> = (near.start..=far.min(text.len()))
            .filter(|&first| matches_at(text, first, &self.lines))
            .collect();
        let under = |side: &[usize], first: usize| {
            let start = first.checked_sub(self.before.len());
            start.is_some_and(|start| side.binary_search(&start).is_ok())
        };
        let over = |side: &[usize], first: usize| side.binary_search(&(first + len)).is_ok();
        let mut beside =
            (all.iter().copied()).filter(|&first| under(&above, first) || over(&below, first));
        let beside = (beside.next(), beside.next());

        // The places of a side that can tell one from others.
        let telling = |side: Vec<usize>, context: &[String]| {
            let tells = tells(&[context]);
            if tells { side } else { Vec::new() }
        };
        let above = telling(above, &self.before);
        let below = telling(below, &self.after);
        let sure = |first: usize| {
            (above.len() == 1 && under(&above, first)) || (below.len() == 1 && over(&below, first))
        };
        match (beside, &all[..]) {
            ((Some(first), None), _) if sure(first) => Place::Same(first..first + len),
            (_, &[first]) if above.is_empty() && below.is_empty() && has_word(&self.lines) => {
                Place::Same(first..first + len)
            }
            _ => Place::Lost,
        }
    }

    /// The lines between the context of both sides, which is whole from each
    /// of the lines `above` and `below` on, when that's so in one place
    /// only. Where the sides share a line, as the blank ones around a
    /// function taken out do, nothing is between them.
    fn between(
        &self,
        (at, most): (usize, usize),
        above: &[usize],
        below: &[usize],
    ) -> Option<Range<usize>> {
        let top = self.before.is_empty() && at == 0;
        // Both ends of the file are nowhere else.
        let all = top && self.after.is_empty();
        if !all && !tells(&[&self.before, &self.after]) {
            return None;
        }
        let starts = if top { &[0][..] } else { above };
        let mut found = None;
        for &first in starts {
            let end = first + self.before.len();
            if end > at.saturating_add(NEARBY) {
                break;
            }
            let from = below.partition_point(|&side| side < first + usize::from(!top));
            for &side in below[from..].iter().take_while(|&&side| side <= end + most) {
                if found.replace(end..side.max(end)).is_some() {
                    return None;
                }
            }
        }
        found
    }

    /// Where the lines and all their context are, or why they aren't found.
    fn find(&self, text: &Text, at: usize) -> Result<Range<usize>, Missing> {
        let len = self.lines.len();
        if len == 0 {
            return Err(Missing::Gone);
        }
        if matches_at(text, at, &self.lines) {
            return Ok(at..at + len);
        }
        let mut found = None;
        for first in at.saturating_sub(NEARBY)..=at.saturating_add(NEARBY).min(text.len()) {
            let Some(before) = first.checked_sub(self.before.len()) else {
                continue;
            };
            if matches_at(text, before, &self.before)
                && matches_at(text, first, &self.lines)
                && matches_at(text, first + len, &self.after)
            {
                if found.is_some() {
                    return Err(Missing::Repeated);
                }
                found = Some(first..first + len);
            }
        }
        found.ok_or(Missing::Gone)
    }
}

/// Why an anchor's lines weren't placed.
enum Missing {
    Gone,
    /// Found more than once away from where they were recorded.
    Repeated,
}

/// The most lines taken for what `len` lines became: a fix may double them,
/// and turns a single one into a small block, as a check with what to do
/// when it fails. With more between, most of it would be other code.
fn most_between(len: usize) -> usize {
    2 * len + 8
}

/// Whether any of `lines` has a letter or a digit.
fn has_word(lines: &[String]) -> bool {
    words(lines).next().is_some()
}

/// Whether these lines of context have two different words, and so can tell
/// one place in a file from others.
fn tells(context: &[&[String]]) -> bool {
    let mut words = context.iter().flat_map(|side| words(side));
    (words.next()).is_some_and(|first| words.any(|word| word != first))
}

fn words(lines: &[String]) -> impl Iterator<Item = &str> {
    let all = lines
        .iter()
        .flat_map(|line| line.split(|c: char| !c.is_alphanumeric()));
    all.filter(|word| !word.is_empty())
}

/// Where [`Anchor::place`] finds an anchor's lines in a text. A caller that
/// needs them as they were takes [`Place::same`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// These are the anchored lines.
    Same(Range<usize>),
    /// The anchored lines changed, and these are there in their place:
    /// non-empty, also where they were removed.
    Changed(Range<usize>, Since),
    /// They aren't there, or can't be told from others.
    Lost,
}

impl Place {
    /// The lines, when they're the anchored ones.
    #[must_use]
    pub fn same(self) -> Option<Range<usize>> {
        match self {
            Self::Same(lines) => Some(lines),
            Self::Changed(..) | Self::Lost => None,
        }
    }
}

/// What became of an annotation's lines since it was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Since {
    /// Others are between the lines that were around them.
    Edited,
    /// Nothing is: the annotation is on the line that was next to them, the
    /// one above if there's one, which it isn't about.
    Removed,
}

/// Why no suggestion can apply to `shown`'s file, from what the diff
/// already says: no I/O, for a frontend to ask before it offers one.
///
/// # Errors
///
/// [`git::Error::Refused`] for a diff whose new side isn't the working
/// tree, a file deleted there, symbolic links and submodules, binary files,
/// files too large to diff and files shown as read from disk because their
/// filter failed. A file plain `dffy` shows staged, whose new side is the
/// index, counts as the working tree: they match. So does a blob of a
/// commit's tree with [`NewSide::Head`].
pub fn check_suggestion(shown: &FileDiff, new_side: NewSide) -> git::Result<()> {
    git::check_suggestion(shown, new_side)
}

/// What [`apply_suggestion`] wrote, in 0-based lines of the file as git
/// reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Applied {
    /// Where the anchored lines were, before the write.
    pub replaced: Range<usize>,
    /// Where the replacement is, after it: empty where lines were deleted.
    pub lines: Range<usize>,
    /// `lines` anchored in the file as written, to hold on to them; `None`
    /// when they're empty.
    pub anchor: Option<Anchor>,
}

/// Puts `replacement`'s lines in place of the lines `anchor` holds, in the
/// working-tree file that `shown` is a diff of, and returns where they
/// were and where the new ones are.
///
/// `new_side` says whether `shown`'s new side may be a commit's tree: with
/// [`NewSide::Head`], the caller checked it's HEAD's version of the file
/// ([`Repo::side_at`] `HEAD`'s tree), so the working tree was made from
/// it. The lines are found in the file on disk either way, and refused
/// when they no longer match.
///
/// `at` is the first anchored line as recorded on `shown`'s new side. The
/// file is read now and the lines found in it as [`Anchor::exact`] does: at
/// `at` when they still match, else where they and their context appear
/// once nearby. `replacement` holds lines without their endings; none
/// removes the anchored lines.
///
/// Only the working tree is written, never the index or a commit, so the
/// result is an unstaged change. The new lines take the line ending of
/// those they replace, a missing newline at the end of the file stays
/// missing, and the rest of the file is kept byte for byte. The file is
/// replaced through a rename in its directory and keeps its permissions,
/// but it's a new file: another hard link to the old one keeps the old
/// text, and its extended attributes, ACLs and owner aren't carried over.
/// The file isn't locked: an edit saved between the read and the rename
/// is lost.
///
/// # Errors
///
/// [`git::Error::Refused`], writing nothing: as [`check_suggestion`] says;
/// when the file is gone, binary, or converted by git other than in its
/// line endings (a clean or process filter such as LFS, `ident`, an
/// encoding); when the anchored lines changed since, or moved and are
/// found more than once. [`git::Error::Io`] when the file can't be read or
/// replaced.
pub fn apply_suggestion(
    repo: &Repo,
    shown: &FileDiff,
    new_side: NewSide,
    at: usize,
    anchor: &Anchor,
    replacement: &[&str],
) -> git::Result<Applied> {
    let find = |text: &Text| {
        anchor.find(text, at).map_err(|missing| {
            git::Error::Refused(
                match missing {
                    Missing::Gone => {
                        "can't apply the suggestion: its lines changed since it was written"
                    }
                    Missing::Repeated => {
                        "can't apply the suggestion: its lines moved and are in the file \
                         more than once"
                    }
                }
                .to_owned(),
            )
        })
    };
    let (replaced, after) = repo.replace_lines(shown, new_side, find, replacement)?;
    let lines = replaced.start..replaced.start + replacement.len();
    Ok(Applied {
        anchor: (!lines.is_empty()).then(|| Anchor::new(&after, lines.clone())),
        replaced,
        lines,
    })
}

fn matches_at(text: &Text, at: usize, lines: &[String]) -> bool {
    at + lines.len() <= text.len()
        && lines.iter().enumerate().all(|(k, want)| {
            let line = without_newline(text.line(at + k));
            line == want.as_bytes()
                || (std::str::from_utf8(line).is_err() && String::from_utf8_lossy(line) == **want)
        })
}

fn without_newline(line: &[u8]) -> &[u8] {
    line.strip_suffix(b"\n").unwrap_or(line)
}

/// A range of lines of one side of a file, as recorded when it was made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Annotation {
    /// The host's; unique within an [`AnnotationSet`].
    pub id: String,
    /// What made it, named by the host (`comments` for review comments):
    /// a frontend that draws sources differently tells them apart by it,
    /// never by their ids.
    pub source: &'static str,
    /// The file the lines are in.
    pub path: BString,
    /// Where the old side's lines are when the file was renamed: an
    /// old-side annotation also sits on this path's diff, for a list that
    /// shows the rename as a deletion and an addition.
    pub old_path: Option<BString>,
    /// The side `lines` are on.
    pub side: Side,
    /// Non-empty.
    pub lines: Range<usize>,
    /// Without one, the annotation stays at `lines` while the side still
    /// has them.
    pub anchor: Option<Anchor>,
}

/// Where an annotation landed on a version of its file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Placement {
    /// Its lines are found, as they were when it was made.
    Placed {
        /// The annotation's.
        id: String,
        /// Its side.
        side: Side,
        /// Where its lines are now; non-empty.
        lines: Range<usize>,
    },
    /// Its lines changed since it was made: it shows where they were, and
    /// isn't known to hold for what's there now.
    Changed {
        /// The annotation's.
        id: String,
        /// Its side.
        side: Side,
        /// What's in their place, as [`Place::Changed`] has it; non-empty.
        lines: Range<usize>,
        /// What became of them.
        since: Since,
    },
    /// Its lines aren't in this version, or can't be told apart.
    Lost {
        /// The annotation's.
        id: String,
    },
}

impl Placement {
    /// The id of the annotation placed.
    #[must_use]
    pub fn id(&self) -> &str {
        match self {
            Self::Placed { id, .. } | Self::Changed { id, .. } | Self::Lost { id } => id,
        }
    }
}

/// Places `annotations` on the two sides of `diff`, in order.
#[must_use]
pub fn place(annotations: &[Annotation], diff: &FileDiff) -> Vec<Placement> {
    annotations
        .iter()
        .map(|a| {
            let text = match a.side {
                Side::Old => &diff.old,
                Side::New => &diff.new,
            };
            let found = match &a.anchor {
                Some(anchor) => anchor.place(text, a.lines.start),
                None if a.lines.end <= text.len() => Place::Same(a.lines.clone()),
                None => Place::Lost,
            };
            let (id, side) = (a.id.clone(), a.side);
            match found {
                Place::Same(lines) => Placement::Placed { id, side, lines },
                Place::Changed(lines, since) => Placement::Changed {
                    id,
                    side,
                    lines,
                    since,
                },
                Place::Lost => Placement::Lost { id },
            }
        })
        .collect()
}

/// The annotations on one path, and the generation they last changed at.
#[derive(Debug, Clone)]
pub struct Annotated {
    /// A placement made at this generation or later is current.
    pub generation: u64,
    /// In the order they were given.
    pub annotations: Arc<[Annotation]>,
}

/// Generations are unique in the process, so a placement made for one set
/// is never taken as current by another, as when a host's source of
/// annotations is replaced while a placement for the old one runs.
static GENERATIONS: AtomicU64 = AtomicU64::new(0);

/// Every annotation a host holds, by the path whose diff they sit on.
/// Cloning shares the annotations: a host hands a copy to its workers.
#[derive(Debug, Default, Clone)]
pub struct AnnotationSet {
    generation: u64,
    paths: HashMap<BString, Annotated>,
}

impl AnnotationSet {
    /// Moves on with every change to the annotations.
    #[must_use]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Takes `annotations` in place of the ones held. Returns the paths
    /// whose annotations changed, sorted; only those get a new generation.
    pub fn replace(&mut self, annotations: impl IntoIterator<Item = Annotation>) -> Vec<BString> {
        let mut by_path: HashMap<BString, Vec<Annotation>> = HashMap::new();
        for a in annotations {
            if let Some(old) =
                (a.old_path.as_ref()).filter(|old| a.side == Side::Old && **old != a.path)
            {
                by_path.entry(old.clone()).or_default().push(a.clone());
            }
            by_path.entry(a.path.clone()).or_default().push(a);
        }
        let mut changed: Vec<BString> = (self.paths.keys())
            .filter(|p| !by_path.contains_key(*p))
            .cloned()
            .collect();
        let next = GENERATIONS.fetch_add(1, Ordering::Relaxed) + 1;
        let mut paths = HashMap::with_capacity(by_path.len());
        for (path, annotations) in by_path {
            let kept = (self.paths.remove(&path)).filter(|a| *a.annotations == *annotations);
            let annotated = kept.unwrap_or_else(|| {
                changed.push(path.clone());
                Annotated {
                    generation: next,
                    annotations: annotations.into(),
                }
            });
            paths.insert(path, annotated);
        }
        self.paths = paths;
        if !changed.is_empty() {
            self.generation = next;
        }
        changed.sort_unstable();
        changed
    }

    /// The annotations on `path`'s diff: its own, and the old side's of a
    /// file renamed from it.
    #[must_use]
    pub fn on(&self, path: &[u8]) -> Option<&Annotated> {
        self.paths.get(path)
    }

    /// Whether a placement on `path` made at `generation` still holds.
    #[must_use]
    pub fn is_current(&self, path: &[u8], generation: u64) -> bool {
        self.paths
            .get(path)
            .is_none_or(|a| generation >= a.generation)
    }
}

#[cfg(test)]
mod tests;
