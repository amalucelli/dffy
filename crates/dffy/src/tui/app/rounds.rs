//! What the overview says of where a review stands: what came to it since
//! the user last reviewed it, and its comments by what became of them, in
//! words, and the way from each to what it counts.

use std::collections::HashSet;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};

use dffy_core::bstr::BString;
use dffy_core::diff::Options;
use dffy_core::document::Side;
use dffy_core::git::{ChangeSet, ObjectId, Repo, Revisions};
use dffy_core::overview::Edited;

use super::App;
use super::deciding::{Errand, count_commits};
use crate::render::{escape, thousands};
use crate::review::groups::rounds::{self, Came, Posts, Rounds, Shown, Told};
use crate::review::model::Comments;
use crate::review::session::plural;
use crate::theme::Role;
use crate::tui::overview::page::board::{Counted, Leads, Stand};
use crate::tui::overview::proof::Place;

/// The most files whose lines are counted: of a change of more, only how
/// many there are is said. It's a count and not a time, so that a slower
/// machine says the same.
const MOST: usize = 1000;

/// The most counts of open comments said beside the last.
const ROUNDS: usize = 3;

/// A count that [`since`] does on another thread: dropping this ends it.
pub(super) struct Counting {
    of: [String; 3],
    /// `None` until it's counted.
    said: Option<Result<Since, String>>,
    _wanted: Arc<()>,
}

/// What came to a review since the user last reviewed it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Since {
    /// `None` when git can't tell, or the commits were written again.
    pub(super) commits: Option<usize>,
    /// The commit they reviewed isn't one of the review's any more, as after
    /// a rebase or an amend.
    pub(super) rewritten: bool,
    /// The review is from another commit of its base since, so the diff from
    /// the one they reviewed has the base's changes between those too.
    pub(super) base_moved: bool,
    pub(super) files: usize,
    /// `None` for more than [`MOST`] files.
    pub(super) edited: Option<Edited>,
}

/// Counts [`Since`] in `repo` for the head of the user's last review, the
/// review's head and its base, full ids; `None` once it isn't `wanted` any
/// more. It diffs every file changed between the first two, so it's work for
/// another thread than one that draws.
pub(crate) fn since(
    repo: &Repo,
    [last, head, base]: &[String; 3],
    wanted: &Weak<()>,
) -> Result<Option<Since>, String> {
    let id = |hex: &String| ObjectId::from_hex(hex.as_bytes()).map_err(|e| e.to_string());
    let error = |e: dffy_core::git::Error| e.to_string();
    let (from, to, onto) = (id(last)?, id(head)?, id(base)?);
    if !repo.is_ancestor(from, from).map_err(error)? {
        let short = &last[..last.len().min(7)];
        return Err(format!(
            "last reviewed commit {short} isn't in this clone (force-pushed away?)"
        ));
    }
    let rewritten = !repo.is_ancestor(from, to).map_err(error)?;
    let base_of = |of| repo.merge_base(onto, of).map_err(error);
    let base_moved = base_of(from)? != base_of(to)?;
    let commits = repo
        .workdir()
        .filter(|_| !rewritten)
        .and_then(|root| count_commits(root, &[head, &format!("^{last}"), &format!("^{base}")]));
    let revisions = Revisions {
        revs: vec![format!("{last}..{head}")],
        ..Revisions::default()
    };
    let spec = repo.resolve_revisions(&revisions).map_err(error)?;
    let mut set = ChangeSet::new(repo.clone(), spec, revisions, &[], false).with_renames(None);
    let goes_on = || wanted.strong_count() > 0;
    set.enumerate(|_| {
        if goes_on() {
            ControlFlow::Continue(())
        } else {
            ControlFlow::Break(())
        }
    })
    .map_err(error)?;
    if !goes_on() {
        return Ok(None);
    }
    let mut files = set.files();
    let edited = if files.len() > MOST {
        None
    } else {
        files = (set.renamed().map_err(error)?).map_or(files, |paired| paired.files);
        let mut edited = Edited::default();
        for change in &files {
            if !goes_on() {
                return Ok(None);
            }
            let diff = repo.file_diff(change.clone(), &Options::default());
            edited.add(&diff.map_err(error)?, crate::grammars());
        }
        Some(edited)
    };
    Ok(Some(Since {
        commits,
        rewritten,
        base_moved,
        files: files.len(),
        edited,
    }))
}

/// How many of the user's comments in the file `comments` were open after
/// each review they posted, now `submitted` one, which keeps that of now
/// too. It reads and writes files.
pub(crate) fn rounds(repo: &Repo, comments: &Path, submitted: bool) -> Result<Vec<usize>, String> {
    let posts = if submitted {
        Posts::keep(repo, comments)
    } else {
        Posts::read(repo, comments)
    };
    Ok(posts?.open)
}

impl App {
    /// The comments while they're of the review shown.
    fn on_host(&self) -> Option<&Comments> {
        let comments = self.comments.as_ref();
        comments.filter(|_| !self.reviewing.shows_plain())
    }

    /// The user's comments that aren't resolved, in the files at `within` when
    /// that's given.
    pub(super) fn open_of_yours(&self, within: Option<&HashSet<BString>>) -> Vec<String> {
        self.on_host()
            .map_or_else(Vec::new, |of| rounds::open_of_yours(of, within))
    }

    /// What keeps a piece without anything left from being all there is to
    /// approve: the user's comments outside it that aren't resolved, `here`
    /// being those in it. `None` without any, as when no piece is shown.
    pub(super) fn open_elsewhere(&self, here: &[String]) -> Option<String> {
        let n = self.open_of_yours(None).len().saturating_sub(here.len());
        (n > 0).then(|| rounds::unresolved(n, "of yours outside this piece"))
    }

    /// Whether the review has comments on its host, and all of them are
    /// resolved, whatever of the change is shown. Not while some may still
    /// come.
    pub(super) fn all_resolved(&self) -> bool {
        self.reviewing.comments_missing().is_none()
            && self.on_host().is_some_and(rounds::all_resolved)
    }

    /// Has what came since the user's last review counted, once for each two
    /// heads, and what was open after each read, once for each review. A count
    /// for other heads that still goes on ends.
    pub(super) fn count_since(&mut self) {
        let of = (self.reviewing.since_last()).map(|of| of.map(str::to_owned));
        self.since
            .take_if(|was| was.said.is_none() && of.as_ref() != Some(&was.of));
        if let Some(of) = of
            && self.since.as_ref().is_none_or(|was| was.of != of)
        {
            let wanted = Arc::new(());
            self.errands.push(Errand::Since {
                of: of.clone(),
                wanted: Arc::downgrade(&wanted),
            });
            self.since = Some(Counting {
                of,
                said: None,
                _wanted: wanted,
            });
        }
        let file = self.on_host().map(|of| of.file().to_owned());
        if let Some(comments) = file
            && self.rounds.as_ref().is_none_or(|(was, _)| *was != comments)
        {
            self.rounds = Some((comments.clone(), Vec::new()));
            self.errands.push(Errand::Rounds {
                comments,
                submitted: false,
            });
        }
    }

    pub(super) fn since_counted(&mut self, of: &[String; 3], since: Result<Since, String>) {
        if let Some(counting) = self.since.as_mut().filter(|was| was.of == *of) {
            counting.said = Some(since);
            self.dirty |= self.overview_shown();
        }
    }

    pub(super) fn rounds_read(&mut self, comments: PathBuf, open: Result<Vec<usize>, String>) {
        match open {
            Ok(open) => {
                // One read before a review was posted says less.
                let later =
                    |(was, had): &(PathBuf, Vec<usize>)| *was == comments && had.len() > open.len();
                if !self.rounds.as_ref().is_some_and(later) {
                    self.rounds = Some((comments, open));
                    self.dirty |= self.overview_shown();
                }
            }
            Err(why) => self.message(why),
        }
    }

    /// Where the review stands, but for the threads that `listed` has.
    pub(super) fn stands(&self, listed: &HashSet<String>) -> Vec<Stand> {
        let mut out = Vec::new();
        out.extend(self.stands_since());
        out.extend(self.stands_reread());
        let Some(comments) = self.on_host() else {
            return out;
        };
        let within = self.piece_files();
        let files = self.doc.document.files();
        let shown = Shown {
            within: within.as_ref(),
            from_base: !self.reviewing.since_review(),
            is_placed: &|path| comments.is_placed(path.as_bytes(), files),
        };
        let Rounds { yours, others } = Rounds::of(comments, listed, &shown);
        let rows = yours.chunk_by(|(a, _), (b, _)| a == b).map(|same| {
            let says = says(same[0].0, same.len());
            counted(says, same.iter().map(|(_, told)| told))
        });
        out.extend((!yours.is_empty()).then(|| Stand {
            heading: format!("YOUR {}", plural(yours.len(), "comment").to_uppercase()),
            note: self.open_after(comments).unwrap_or_default(),
            rows: rows.collect(),
        }));
        let says = (
            "others' open",
            format!("{} open", others.len()),
            Role::Plain,
        );
        out.extend((!others.is_empty()).then(|| Stand {
            heading: "OTHERS' COMMENTS".to_owned(),
            note: String::new(),
            rows: vec![counted(says, others.iter())],
        }));
        out
    }

    /// How many of the user's `comments` were open after each review they
    /// posted and are now: `open comments: 9 → 3`. `None` until that's other.
    fn open_after(&self, comments: &Comments) -> Option<String> {
        let (_, posts) = (self.rounds.as_ref())
            .filter(|(of, _)| of == comments.file() && !self.shows_piece())?;
        let mut open = posts.clone();
        open.push(rounds::open_of_yours(comments, None).len());
        open.dedup();
        let last = &open[open.len().saturating_sub(ROUNDS + 1)..];
        let last: Vec<String> = last.iter().map(usize::to_string).collect();
        (last.len() > 1).then(|| format!("open comments: {}", last.join(" → ")))
    }

    /// What came to the review since the user's last one: nothing until they
    /// posted one, or while there's nothing new.
    fn stands_since(&self) -> Option<Stand> {
        let of = (self.reviewing.since_last()).filter(|_| !self.shows_piece())?;
        let since = self.since.as_ref().filter(|was| was.of == of)?;
        // On what came since, that's what the outline lists.
        let leads = if self.reviewing.since_review() {
            Leads::Outline
        } else {
            Leads::Since
        };
        let (says, role, leads) = match &since.said {
            None => ("counting what's new…".to_owned(), Role::Dim, None),
            Some(Err(why)) => (escape(why.as_bytes()), Role::Warn, None),
            Some(Ok(since)) => (since.says(), Role::Plain, Some(leads)),
        };
        Some(leading(
            "SINCE YOUR LAST REVIEW",
            ("since", says, role),
            leads,
        ))
    }

    /// The files with code that isn't as it was when the user marked it read,
    /// whenever that was. Not on what came since their last review alone:
    /// less of the code shows there than they marked, which is no change.
    fn stands_reread(&self) -> Option<Stand> {
        let whole = !self.shows_piece() && !self.reviewing.since_review();
        let files = (self.marks.reread.as_ref())
            .filter(|files| whole && !files.is_empty() && self.on_host().is_some())?;
        let says = format!("changed since in {}", plural(files.len(), "file"));
        let leads = Leads::Files("what you had read", files.clone());
        let row = ("reread", says, Role::Warn);
        Some(leading("CODE YOU MARKED READ", row, Some(leads)))
    }

    /// `enter` on a comment of the overview's: its thread in the diff, or why
    /// that can't be shown.
    pub(super) fn open_told(&mut self, root: &str) {
        let comments = self.comments.as_ref();
        let file = comments.and_then(|of| of.file_of(of.home_of(root)?.as_bytes()));
        if file.is_none() {
            return self.message("its file isn't in the diff shown");
        }
        self.leave_to_code();
        if self.land_in_outline(file, None) {
            self.follow_thread(root);
            self.leave_panel();
        }
    }
}

impl Since {
    /// `3 commits · 84 lines to read, 12 of them moved · 120 generated not
    /// counted`.
    pub(super) fn says(&self) -> String {
        let mut out = Vec::new();
        if self.rewritten {
            out.push("commits rewritten".to_owned());
        }
        out.extend(self.commits.map(|n| plural(n, "commit")));
        match &self.edited {
            None => out.push(format!("{} files to read", thousands(self.files))),
            Some(edited) => {
                let lines = thousands(edited.lines);
                let s = if edited.lines == 1 { "" } else { "s" };
                let moved = match edited.moved {
                    0 => String::new(),
                    moved => format!(", {} of them moved", thousands(moved)),
                };
                out.push(format!("{lines} line{s} to read{moved}"));
                if edited.uncounted > 0 {
                    let files = plural(edited.uncounted, "file");
                    out.push(format!("{files} without lines to count"));
                }
                let apart = [
                    (edited.generated, "generated"),
                    (edited.reformatted, "reformatted"),
                ];
                let apart = apart.into_iter().filter(|(n, _)| *n > 0);
                let apart: Vec<String> = apart
                    .map(|(n, what)| format!("{} {what}", thousands(n)))
                    .collect();
                if !apart.is_empty() {
                    out.push(format!("{} not counted", apart.join(", ")));
                }
            }
        }
        if self.base_moved {
            out.push("the base's changes included".to_owned());
        }
        out.join(" · ")
    }
}

/// The one row under `heading`, which opens what it `leads` to.
fn leading(
    heading: &str,
    (what, says, role): (&'static str, String, Role),
    leads: Option<Leads>,
) -> Stand {
    let row = Counted {
        what,
        says,
        role,
        places: Vec::new(),
        about: Vec::new(),
        threads: Vec::new(),
        leads,
    };
    Stand {
        heading: heading.to_owned(),
        note: String::new(),
        rows: vec![row],
    }
}

/// What `n` comments of the user's are that this became of: a name for them,
/// and the words.
fn says(came: Came, n: usize) -> (&'static str, String, Role) {
    let (what, says, role) = match came {
        Came::Resolved => ("resolved", "resolved", Role::Dim),
        Came::Changed => ("changed", "code changed, check it", Role::Warn),
        Came::Replied => ("replied", "replied, code unchanged", Role::Plain),
        Came::Lost => ("lost", "not found in the code, check it", Role::Warn),
        Came::RepliedWithoutLines => (
            "replied without lines",
            "replied, no lines to compare",
            Role::Plain,
        ),
        Came::Unanswered => ("unanswered", "no answer", Role::Plain),
        Came::Away => ("away", "on code not shown here", Role::Plain),
        Came::Unplaced => ("unplaced", "not looked up yet", Role::Dim),
    };
    (what, format!("{n} {says}"), role)
}

fn counted<'a>(
    (what, says, role): (&'static str, String, Role),
    all: impl Iterator<Item = &'a Told> + Clone,
) -> Counted {
    let about = |told: &Told| {
        let says = escape(told.says.as_bytes());
        match told.author.as_str() {
            "" => says,
            author => format!("{}: {says}", escape(author.as_bytes())),
        }
    };
    Counted {
        what,
        says,
        role,
        places: all.clone().map(place).collect(),
        about: all.clone().map(about).collect(),
        threads: all.map(|told| told.root.clone()).collect(),
        leads: None,
    }
}

fn place(told: &Told) -> Place {
    let (side, lines, was) = match &told.on {
        Some((side, lines, was)) => (*side, Some(lines.clone()), was.clone()),
        None => (Side::New, None, None),
    };
    Place {
        path: told.path.clone(),
        side,
        lines,
        note: None,
        was,
        gone: None,
    }
}
