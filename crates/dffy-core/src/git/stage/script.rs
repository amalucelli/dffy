//! Which changes of a shown diff the index has already, and what taking some
//! of them changes.
//!
//! What a line says doesn't tell: `}` and blank lines are in every function,
//! and a diff of the index against one of the sides pairs them as it likes.
//! So a diff is read as a script, the lines of its sides in order, and the
//! index as what that gives with some of its changes made. Which those are is
//! known where the index is one of the sides or dffy made it ([`Taken::made`]).
//! Otherwise [`read`] goes through every way to make the index with as few
//! lines of it unexplained as there can be. Unless they all come to the same,
//! nothing of the file goes, which would be lost, and the index gets what's
//! likeliest, which is said and put back with one key.

mod read;

use super::{Edit, Picked};
use crate::diff::{LineKind, Text};
use crate::git::FileDiff;

/// A line of a diff.
#[derive(Debug, Clone, Copy)]
struct Step<'a> {
    kind: LineKind,
    /// What it says on each side; one that's on one side only says the same
    /// twice.
    says: [&'a [u8]; 2],
    /// Its line on the new side, or where a removed one would be there.
    at: usize,
    /// Its line on the side it's on, the new one for one that's on both.
    line: usize,
    picked: bool,
}

impl Step<'_> {
    fn changed(&self) -> bool {
        self.kind != LineKind::Context
    }

    /// Whether the index has its line where the change is `made` or not.
    fn is_here(&self, made: bool) -> bool {
        !self.changed() || (self.kind == LineKind::Added) == made
    }
}

/// The changes of a diff that the index has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Made {
    /// Lines of the old side that aren't in it, and of the new one that are.
    pub lines: Picked,
    /// Or else that's the likeliest of others that say the same.
    pub sure: bool,
}

/// What taking lines leaves.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Taken {
    /// All of the side that changes, after.
    pub now: Text,
    /// What the index has after, by the lines of `file`.
    pub made: Option<Made>,
    /// The new side of the diff after: what it was, but for a discard.
    pub file: Text,
    /// Other lines that say the same may be the ones meant.
    pub likely: bool,
}

/// What taking lines comes to.
struct Comes {
    now: Text,
    /// Per step, whether the index has it made before, and whether that's
    /// sure.
    made: Option<(Vec<bool>, bool)>,
    likely: bool,
    /// The index has lines that nothing explains.
    loose: bool,
}

/// All of it, whatever the index has made.
impl From<&Text> for Comes {
    fn from(whole: &Text) -> Self {
        Self {
            now: whole.clone(),
            made: None,
            likely: false,
            loose: false,
        }
    }
}

/// Why nothing is taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Cant {
    /// It's done already.
    Nothing,
    /// The index may have it done already, or has others that say the same.
    Alike,
    /// Other lines that say the same can't be told from those picked.
    Unsure,
    /// The same, in a file that has too many of those to go through.
    TooLarge,
    /// Some of a change that was edited since it was staged.
    Part,
    /// The file has other lines there than the diff shows.
    Since,
    /// A line would be put after one that ends the file with no newline.
    Newline,
}

impl Cant {
    /// Why `edit` does nothing, for the user.
    pub(super) fn says(self, edit: Edit) -> String {
        let verb = edit.verb();
        match (self, edit) {
            (Self::Nothing, _) => format!("nothing to {verb} in the lines picked"),
            (Self::Alike, Edit::Unstage) => {
                "nothing to unstage: only others just like these lines may be staged".to_owned()
            }
            (Self::Alike, Edit::Stage | Edit::Discard) => {
                format!("nothing to {verb}: these lines are staged, or others just like them")
            }
            (Self::Unsure, _) => {
                "can't tell these lines from others like them; pick the whole change".to_owned()
            }
            (Self::TooLarge, _) => format!(
                "can't {verb} some of it: the file is too large to tell its lines apart; pick the \
                 whole change"
            ),
            (Self::Part, _) => format!(
                "can't {verb}: some of it was edited since it was staged; pick the whole change"
            ),
            (Self::Since, _) => {
                format!("can't {verb}: the file changed since it was shown; look again")
            }
            (Self::Newline, _) => {
                "the last line's missing newline at the end of the file changes too; pick its old \
                 and new versions together"
                    .to_owned()
            }
        }
    }
}

/// A diff's lines, in order.
#[derive(Debug)]
pub(super) struct Script<'a> {
    steps: Vec<Step<'a>>,
    old: &'a Text,
    new: &'a Text,
}

impl<'a> Script<'a> {
    pub(super) fn new(shown: &'a FileDiff, picked: &Picked) -> Self {
        let flags = picked.flags(shown);
        let (old, new) = (&shown.old, &shown.new);
        let mut steps = Vec::with_capacity(old.len().max(new.len()));
        let (mut i, mut j) = (0, 0);
        let same = |i: usize, j: usize| Step {
            kind: LineKind::Context,
            says: [old.line(i), new.line(j)],
            at: j,
            line: j,
            picked: false,
        };
        for line in shown.hunks.iter().flat_map(|hunk| &hunk.lines) {
            while i < line.old && j < line.new {
                steps.push(same(i, j));
                (i, j) = (i + 1, j + 1);
            }
            let (says, of, picked) = match line.kind {
                LineKind::Context => continue,
                LineKind::Removed => (old.line(line.old), line.old, flags[0][line.old]),
                LineKind::Added => (new.line(line.new), line.new, flags[1][line.new]),
            };
            steps.push(Step {
                kind: line.kind,
                says: [says; 2],
                at: j,
                line: of,
                picked,
            });
            i += usize::from(line.kind == LineKind::Removed);
            j += usize::from(line.kind == LineKind::Added);
        }
        while i < old.len() && j < new.len() {
            steps.push(same(i, j));
            (i, j) = (i + 1, j + 1);
        }
        Self { steps, old, new }
    }

    /// What `edit` makes of the lines picked, the index and the file as they
    /// are now. `known` is what the index has made, if that's known of this
    /// diff.
    ///
    /// What a discard takes is certain. The index only has what's likely where
    /// nothing is, as that shows and is put back.
    ///
    /// # Errors
    ///
    /// Where nothing is to be done, or what to do can't be told.
    pub(super) fn take(
        &self,
        [index, file]: [&Text; 2],
        edit: Edit,
        known: Option<&Made>,
    ) -> Result<Taken, Cant> {
        if edit == Edit::Stage && self.is_stale(file) {
            return Err(Cant::Since);
        }
        let mut comes = self.comes_to(index, edit, known)?;
        let was = if edit == Edit::Discard {
            self.new
        } else {
            // Were it done again it would do something else, as where the
            // index has what neither side does.
            let lasts = || match self.comes_to(&comes.now, edit, None) {
                Ok(then) => then.now == comes.now,
                Err(_) => true,
            };
            if comes.loose && comes.now != *index && !lasts() {
                comes = self.whole(index, edit).ok_or(Cant::Unsure)?.into();
            }
            index
        };
        // As where a line that replaced another one says the same.
        if comes.now == *was {
            return Err(if comes.likely {
                Cant::Alike
            } else {
                Cant::Nothing
            });
        }
        let made = comes.made.map(|(made, sure)| Made {
            lines: self.after(&made, edit),
            sure,
        });
        let (now, file) = if edit == Edit::Discard {
            let now = onto([self.new, &comes.now, file]).ok_or(Cant::Since)?;
            (now, comes.now)
        } else {
            (comes.now, self.new.clone())
        };
        Ok(Taken {
            now,
            made,
            file,
            likely: comes.likely,
        })
    }

    /// What the side that `edit` changes comes to: by what the index is known
    /// to have, or what every way to read it agrees on, or for the index what
    /// was likely before, or else is.
    fn comes_to(&self, index: &Text, edit: Edit, known: Option<&Made>) -> Result<Comes, Cant> {
        let given = |made: Vec<bool>, sure: bool| {
            let lines = self.given(&made, index, edit)?;
            let now = joined(&lines).ok_or(Cant::Newline);
            Some(now.map(|now| Comes {
                now,
                made: Some((made, sure)),
                likely: !sure,
                loose: false,
            }))
        };
        let known = |sure: bool| {
            let known = known.filter(|known| known.sure == sure)?;
            given(self.made(&known.lines)?, sure)
        };
        let side = |made: bool| given(vec![made; self.steps.len()], true);
        let certain = side(false).or_else(|| side(true)).or_else(|| known(true));
        if let Some(comes) = certain {
            return comes;
        }
        let whole = self.whole(index, edit).map(Comes::from);
        if whole.is_some() && self.fits(index) {
            return whole.ok_or(Cant::Unsure);
        }
        let read = |guess: bool| {
            let read = read::read(self, index, edit, guess)?;
            let cut = if guess { Cant::Unsure } else { Cant::Newline };
            Ok(Comes {
                now: joined(&read.now).ok_or(cut)?,
                made: read.made.map(|made| (made, read.one_way && !guess)),
                likely: guess,
                loose: read.loose,
            })
        };
        match read(false) {
            Err(why) if edit == Edit::Discard => Err(why),
            Err(why @ (Cant::Unsure | Cant::TooLarge)) if whole.is_some() => whole.ok_or(why),
            Err(why @ (Cant::Unsure | Cant::Alike)) => known(false).unwrap_or_else(|| {
                if why == Cant::Alike {
                    return Err(why);
                }
                read(true)
            }),
            read => read,
        }
    }

    /// With every change picked, what the side that `edit` changes is after,
    /// whichever of them the index has. Unchanged lines that differ in what
    /// the diff ignores aren't shown, so there it's not for this to say.
    fn whole<'s>(&'s self, index: &'s Text, edit: Edit) -> Option<&'s Text> {
        let each = |step: &Step<'_>| step.picked || !step.changed() && step.says[0] == step.says[1];
        self.steps.iter().all(each).then_some(match edit {
            Edit::Stage => self.new,
            Edit::Unstage => self.old,
            Edit::Discard => index,
        })
    }

    /// Per step, whether it's one of the changes `made`, each of which has to
    /// be a change here.
    fn made(&self, made: &Picked) -> Option<Vec<bool>> {
        let mut left = made.old.len() + made.new.len();
        let of = |step: &Step<'_>| {
            let lines = match step.kind {
                LineKind::Context => return false,
                LineKind::Removed => &made.old,
                LineKind::Added => &made.new,
            };
            let is = lines.binary_search(&step.line).is_ok();
            left -= usize::from(is);
            is
        };
        let out = self.steps.iter().map(of).collect();
        (left == 0).then_some(out)
    }

    /// The lines of the side that `edit` changes, after, where the index has
    /// each step `made` or not; `None` where that isn't `index`.
    fn given<'s>(&'s self, made: &[bool], index: &'s Text, edit: Edit) -> Option<Vec<&'s [u8]>> {
        let mut out = Vec::with_capacity(self.steps.len());
        let mut line = 0;
        for (step, &made) in self.steps.iter().zip(made) {
            let here = step.is_here(made);
            let has = (here && line < index.len()).then(|| index.line(line));
            if here && !has.is_some_and(|has| step.says.contains(&has)) {
                return None;
            }
            line += usize::from(here);
            out.extend(puts(step, made, has, edit));
        }
        (line == index.len()).then_some(out)
    }

    /// What's made after `edit`, of what was before, by the lines of the file
    /// after.
    fn after(&self, made: &[bool], edit: Edit) -> Picked {
        let mut out = Picked::default();
        let mut line = 0;
        for (step, &was) in self.steps.iter().zip(made) {
            let now = match edit {
                Edit::Stage => was || step.picked,
                Edit::Unstage => was && !step.picked,
                Edit::Discard => was,
            };
            // Whether the file has the change after.
            let there = edit != Edit::Discard || was || !step.picked;
            match step.kind {
                LineKind::Removed if now => out.old.push(step.line),
                LineKind::Added if now => out.new.push(line),
                _ => {}
            }
            line += usize::from(match step.kind {
                LineKind::Context => true,
                LineKind::Added => there,
                LineKind::Removed => !there,
            });
        }
        out
    }

    /// Whether `file` may not have the lines picked as they're shown any more.
    fn is_stale(&self, file: &Text) -> bool {
        if file == self.new {
            return false;
        }
        let (edited, _) = window(self.new, file);
        (self.steps.iter().filter(|step| step.picked)).any(|step| match step.kind {
            // One that's back may be right where it was.
            LineKind::Removed => (edited.start..=edited.end).contains(&step.at),
            _ => edited.contains(&step.at),
        })
    }

    /// Whether `index` can be made of some of the changes.
    fn fits(&self, index: &Text) -> bool {
        // A second's worth.
        const MOST: usize = 1 << 30;
        if self.steps.len().saturating_mul(index.len()) > MOST {
            return false;
        }
        let lines: Vec<&[u8]> = index.lines().collect();
        let mut on = vec![false; lines.len() + 1];
        on[0] = true;
        for step in &self.steps {
            for at in (0..=lines.len()).rev() {
                let here = at > 0 && on[at - 1] && step.says.contains(&lines[at - 1]);
                on[at] = here || on[at] && step.changed();
            }
        }
        on[lines.len()]
    }
}

/// The line that the side `edit` changes has for `step` after, with the
/// change `made` in the index or not, whose line it is `has`.
fn puts<'s>(step: &Step<'s>, made: bool, has: Option<&'s [u8]>, edit: Edit) -> Option<&'s [u8]> {
    // Whether that side has the change after.
    let there = match edit {
        Edit::Stage => made || step.picked,
        Edit::Unstage => made && !step.picked,
        Edit::Discard => made || !step.picked,
    };
    if edit == Edit::Discard {
        return step.is_here(there).then_some(step.says[1]);
    }
    // An unchanged line that the index lacks isn't put back.
    let there = if step.changed() {
        step.is_here(there)
    } else {
        has.is_some()
    };
    there.then(|| has.unwrap_or(step.says[0]))
}

/// `lines` as a text; `None` where one follows another that has no newline.
fn joined(lines: &[&[u8]]) -> Option<Text> {
    let ended = |line: &&[u8]| line.ends_with(b"\n");
    let before_last = lines.split_last().map_or(&[][..], |(_, before)| before);
    before_last
        .iter()
        .all(ended)
        .then(|| Text::new(lines.concat()))
}

/// The lines of `a` that may have been edited to make `b`, and how many more
/// there are in `b`. Where the edit could be at one place or a few lines on, as
/// with a line put in beside others that say the same, it's all of those.
pub(super) fn window(a: &Text, b: &Text) -> (std::ops::Range<usize>, isize) {
    let least = a.len().min(b.len());
    let before = (0..least).take_while(|&i| a.line(i) == b.line(i)).count();
    let after = (0..least)
        .take_while(|&i| a.line(a.len() - 1 - i) == b.line(b.len() - 1 - i))
        .count();
    let start = before.min(least - after);
    let end = a.len() - after.min(least - before);
    (start..end, b.len().cast_signed() - a.len().cast_signed())
}

/// The edit that makes `then` of `shown`, done to `file`, which was edited
/// elsewhere since; `None` where they may touch.
fn onto([shown, then, file]: [&Text; 3]) -> Option<Text> {
    if file == shown {
        return Some(then.clone());
    }
    let (ours, by) = window(shown, then);
    let (theirs, shift) = window(shown, file);
    let shift = if ours.end < theirs.start {
        0
    } else if theirs.end < ours.start {
        shift
    } else {
        return None;
    };
    let [start, end] = [ours.start, ours.end].map(|at| at.saturating_add_signed(shift));
    let put = then.offset(ours.start)..then.offset(ours.end.saturating_add_signed(by));
    let parts = [
        &file.bytes()[..file.offset(start)],
        &then.bytes()[put],
        &file.bytes()[file.offset(end)..],
    ];
    Some(Text::new(parts.concat()))
}

#[cfg(test)]
mod tests;
