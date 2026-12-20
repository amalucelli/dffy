//! `dffy walkthrough`: printing the one kept, writing one and deleting it.
//! What's written is checked against the diff first, so that all of what a
//! page names is there when someone opens it: anything wrong is refused,
//! with all that is and what it may have meant.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::io::{self, IsTerminal as _, Read as _, Write as _};
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::SystemTime;

use dffy_core::bstr::{BStr, BString, ByteSlice as _};
use dffy_core::diff::{Options, Text};
use dffy_core::document::{Lines, Side};
use dffy_core::git::{FileChange, FileDiff, Repo, Revisions, Snapshot};
use dffy_core::outline::{Group as Kind, Outline};

use super::super::decisions::settle;
use super::super::request::each;
use super::super::sorted::{Changed, Left, Part, Unsaid, left_words};
use super::super::{What, entries, kept, unread};
use super::files::Files;
use super::given::{self, Problems};
use super::{NamesIn, Of, Page, Walkthrough, Which};
use crate::cli::{WalkthroughAction, WalkthroughArgs};
use crate::control;
use crate::plugin::json::{self, Value};
use crate::print::{self, Plan, Summary, Target};
use crate::render::{Canvas, thousands};
use crate::review::model::text::{age, now, one_line};
use crate::review::session::plural;
use crate::review::{self, number};
use crate::theme::Role;
use crate::{Ctx, Error};

/// The columns texts are printed in.
const PROSE: usize = 80;

/// The most files listed of what isn't covered, and changes of each.
const LISTED: usize = 30;
const LISTED_OF_ONE: usize = 8;

pub(crate) fn run(dir: Option<&Path>, args: WalkthroughArgs, ctx: &Ctx) -> Result<ExitCode, Error> {
    let revs = match &args.action {
        Some(
            WalkthroughAction::Apply { revs, .. }
            | WalkthroughAction::Rm { revs }
            | WalkthroughAction::Show { revs, .. },
        ) => revs,
        None => &args.revs,
    };
    if args.action.is_some() && (args.show.json || args.show.changes || !args.revs.is_empty()) {
        return Err(Error::fatal(
            "what's printed of one, and the revisions, go after show, apply or rm",
        ));
    }
    let revisions = Revisions {
        revs: revs.clone(),
        ..Revisions::default()
    };
    let plan = print::prepare(dir, &Target::Diff(&revisions), &[], Summary::Diff, false)?;
    let of = Of::new(&plan.repo, (&revisions, false), None);
    match args.action {
        Some(WalkthroughAction::Apply { author, asked, .. }) => {
            apply(&plan, &of, (author, asked), ctx)
        }
        Some(WalkthroughAction::Rm { .. }) => {
            let gone = of.remove().map_err(Error::fatal)?;
            let words = if gone {
                "deleted the walkthrough"
            } else {
                "there's no walkthrough of these changes"
            };
            writeln!(io::stdout().lock(), "{words}")?;
            Ok(ExitCode::SUCCESS)
        }
        Some(WalkthroughAction::Show { show: how, .. }) => {
            show((&plan, &of), how.json, how.changes, ctx)
        }
        None => show((&plan, &of), args.show.json, args.show.changes, ctx),
    }
}

/// Has the lines that `walkthrough` names be where they are now in the diff
/// of `plan`, found by their text, and leaves out those that are gone, which
/// it gives.
pub(super) fn relocate(
    plan: &Plan,
    walkthrough: &mut Walkthrough,
    ctx: &Ctx,
) -> Result<Problems, Error> {
    let mut gone = Problems::default();
    let names = walkthrough.pages.iter().flat_map(|page| &page.changes);
    let by_line: HashSet<String> = names
        .filter(|name| matches!(name.which, Which::Lines { .. } | Which::Unchanged { .. }))
        .map(|name| name.path.clone())
        .collect();
    if by_line.is_empty() {
        return Ok(gone);
    }
    let mut changes = Vec::new();
    plan.for_each_change(ctx, &mut |change| {
        changes.extend(change.filter(|of| by_line.contains(&*of.path.to_str_lossy())));
        Ok(())
    })?;
    let mut texts: HashMap<String, [Option<Text>; 2]> = HashMap::new();
    for change in changes {
        let path = change.path.to_str_lossy().into_owned();
        if let Ok(diff) = plan.repo.file_diff(change, &Options::default()) {
            texts.insert(path, [Some(diff.old), Some(diff.new)]);
        }
    }
    let unlisted = unlisted(&plan.repo, plan.spec.snapshots(false));
    for path in by_line {
        texts
            .entry(path)
            .or_insert_with_key(|path| [None, unlisted(path)]);
    }
    for (at, page) in walkthrough.pages.iter_mut().enumerate() {
        let page: &mut Page = Arc::make_mut(page);
        for name in &mut page.changes {
            let words = name.words();
            let (side, lines, anchor) = match &mut name.which {
                Which::Lines {
                    side,
                    lines,
                    anchor,
                } => (*side, lines, anchor),
                Which::Unchanged { lines, anchor } => (Side::New, lines, anchor),
                Which::File | Which::Folder | Which::Id(_) => continue,
            };
            let text = texts[&name.path][usize::from(side == Side::New)].as_ref();
            let now = text.and_then(|text| anchor.place(text, lines.start).same());
            if now.is_none() {
                gone.add(Some(at), words);
            }
            *lines = now.unwrap_or_default();
        }
        page.keep(|name| match &name.which {
            Which::Lines { lines, .. } | Which::Unchanged { lines, .. } => !lines.is_empty(),
            Which::File | Which::Folder | Which::Id(_) => true,
        });
    }
    Ok(gone)
}

/// The walkthrough kept of the diff of `plan`, if there's one, its lines
/// where they are now, and what of it is gone since, in words.
pub(crate) fn kept_now(
    plan: &Plan,
    of: &Of,
    ctx: &Ctx,
) -> Result<Option<(Walkthrough, Option<String>)>, Error> {
    let Some(mut walkthrough) = of.read().map_err(Error::fatal)? else {
        return Ok(None);
    };
    let gone = relocate(plan, &mut walkthrough, ctx)?;
    let gone = (gone.len() > 0).then(|| {
        let words = by_page(&walkthrough, &gone);
        format!("left out, as they're gone since it was written:\n{words}")
    });
    Ok(Some((walkthrough, gone)))
}

/// `walkthrough` as it's given, which can be given again.
pub(crate) fn as_given(walkthrough: &Walkthrough) -> Value {
    kept::object(walkthrough.given(false))
}

/// `problems` under the titles of the pages that have them.
fn by_page(walkthrough: &Walkthrough, problems: &Problems) -> String {
    let pages = walkthrough.pages.iter();
    let titles: Vec<&str> = pages.map(|page| page.title.as_str()).collect();
    problems.words(&titles)
}

fn show((plan, of): (&Plan, &Of), json: bool, changes: bool, ctx: &Ctx) -> Result<ExitCode, Error> {
    let walkthrough = if json || changes {
        let kept = kept_now(plan, of, ctx)?;
        if let Some((_, Some(gone))) = &kept {
            writeln!(io::stderr().lock(), "{gone}")?;
        }
        kept.map(|(walkthrough, _)| walkthrough)
    } else {
        of.read().map_err(Error::fatal)?
    };
    if json {
        let mut out = String::new();
        let value = walkthrough.as_ref().map_or(Value::Null, as_given);
        json::write(&mut out, &value);
        out.push('\n');
        io::stdout().lock().write_all(out.as_bytes())?;
        return Ok(ExitCode::SUCCESS);
    }
    let mut c = Canvas::default();
    let Some(walkthrough) = walkthrough else {
        c.line(Role::Dim, "there's no walkthrough of these changes");
        return crate::write_stdout(ctx, &c);
    };
    let prose = |c: &mut Canvas, indent: usize, text: &str| {
        for line in dffy_graph::wrap(&one_line(text), PROSE - indent) {
            c.spaces(Role::Plain, indent);
            c.line(Role::Plain, &line);
        }
    };
    c.push(Role::FileHeader, "What's this");
    let by = format!("  {}, {}", walkthrough.by(), age(&walkthrough.at, now()));
    c.line(Role::Dim, &by);
    prose(&mut c, 2, &walkthrough.what);
    for (i, page) in walkthrough.pages.iter().enumerate() {
        c.end_line();
        let title = format!("{} {}", i + 1, one_line(&page.title));
        c.push(Role::FileHeader, &title);
        c.line(Role::Dim, &format!("  {}", one_line(&page.line)));
        prose(&mut c, 2, &page.text);
        if changes {
            for name in &page.changes {
                c.spaces(Role::Plain, 4);
                c.line(Role::Dim, &one_line(&name.words()));
            }
            continue;
        }
        let paths: HashSet<&str> = page.changes.iter().map(|of| of.path.as_str()).collect();
        let folders = paths.iter().filter(|path| path.ends_with('/')).count();
        let files = match (paths.len() - folders, folders) {
            (files, 0) => plural(files, "file"),
            (0, folders) => plural(folders, "folder"),
            (files, folders) => {
                format!(
                    "{} and {}",
                    plural(files, "file"),
                    plural(folders, "folder")
                )
            }
        };
        c.spaces(Role::Plain, 2);
        let names = page.changes.len();
        c.line(
            Role::Dim,
            &if names == paths.len() {
                files
            } else {
                format!("{} in {files}", plural(names, "change"))
            },
        );
    }
    crate::write_stdout(ctx, &c)
}

fn apply(
    plan: &Plan,
    of: &Of,
    (author, asked): (String, Option<String>),
    ctx: &Ctx,
) -> Result<ExitCode, Error> {
    if io::stdin().is_terminal() {
        return Err(Error::Fatal {
            message: "dffy walkthrough apply reads JSON from stdin, and stdin is a terminal".into(),
            hint: Some("dffy agents show has an example".into()),
        });
    }
    let mut input = Vec::new();
    io::stdin().lock().read_to_end(&mut input)?;
    let value = json::parse(&input)
        .map_err(|e| Error::fatal(format!("nothing written: that isn't JSON: {e}")))?;
    let (walkthrough, left) = match write(plan, of, (&value, author, asked), ctx)? {
        Written::Kept(walkthrough, left) => (walkthrough, left),
        Written::Refused(message) => {
            let hint = "dffy --json --outline --stat lists each file's changes, each with its id";
            return Err(Error::Fatal {
                message,
                hint: Some(hint.into()),
            });
        }
    };
    let mut c = Canvas::default();
    c.line(Role::Plain, &said(&walkthrough));
    left.print(&mut c);
    crate::write_stdout(ctx, &c)
}

/// What came of [`write`].
pub(crate) enum Written {
    /// What's kept, and what of the change it leaves out.
    Kept(Walkthrough, NotCovered),
    /// Every problem with what was given, in words: nothing was written.
    Refused(String),
}

/// That `walkthrough` is kept: `kept the walkthrough by claude: 2 pages`.
pub(crate) fn said(walkthrough: &Walkthrough) -> String {
    let pages = plural(walkthrough.pages.len(), "page");
    format!("kept the walkthrough {}: {pages}", walkthrough.by())
}

/// Keeps the walkthrough `value` gives of the diff of `plan`, in the name of
/// `author`, once all that it names is found there. Only a key that dffy
/// `asked` with says that they wrote the change.
pub(crate) fn write(
    plan: &Plan,
    of: &Of,
    (value, author, asked): (&Value, String, Option<String>),
    ctx: &Ctx,
) -> Result<Written, Error> {
    let (mut walkthrough, mut problems) = given::parse(value);
    let files = read(plan, &walkthrough, ctx)?;
    if files.changed.is_empty() {
        return Err(Error::fatal(
            "nothing written: there are no changes to write one of",
        ));
    }
    for (at, page) in walkthrough.pages.iter_mut().enumerate() {
        let page: &mut Page = Arc::make_mut(page);
        for why in files.settle(page) {
            problems.add(Some(at), why);
        }
    }
    if problems.len() > 0 {
        let n = plural(problems.len(), "problem");
        let words = by_page(&walkthrough, &problems);
        return Ok(Written::Refused(format!("nothing written: {n}\n{words}")));
    }
    walkthrough.agent = author;
    // Only now, as a key is good once, and what's refused is given again.
    walkthrough.wrote = (asked.zip(plan.repo.workdir()))
        .is_some_and(|(key, root)| control::listen::asked_editor(root, &key));
    walkthrough.at = review::timestamp(SystemTime::now());
    of.keep(&walkthrough)
        .map_err(|e| Error::fatal(format!("the walkthrough isn't kept: {e}")))?;
    let left = NotCovered::of(&files, &walkthrough);
    Ok(Written::Kept(walkthrough, left))
}

/// The diff's files, read whole, with the diffs of those a page names
/// something in.
fn read(plan: &Plan, walkthrough: &Walkthrough, ctx: &Ctx) -> Result<Files<'static>, Error> {
    let mut changes: Vec<FileChange> = Vec::new();
    plan.for_each_change(ctx, &mut |change| {
        changes.extend(change);
        Ok(())
    })?;
    let (mut files, mut diffs, mut renamed) = (Vec::new(), HashMap::new(), HashMap::new());
    let options = Options {
        whitespace: ctx.config.whitespace,
        ..Options::default()
    };
    let stop = AtomicBool::new(false);
    let repo = plan.repo.without_object_cache();
    let names = NamesIn::new(walkthrough);
    let read = |repo: &Repo, change: FileChange| {
        let (path, old) = (change.path.clone(), change.old_path().to_owned());
        let diff = repo.file_diff(change, &options).ok();
        let outline = (diff.as_ref()).and_then(|of| Outline::of(of, crate::grammars()).ok());
        let entries = match (&diff, &outline) {
            (Some(diff), Some(outline)) => entries(diff, outline),
            _ => vec![unread(path.clone())],
        };
        let diff = diff.filter(|_| names.has(&path.to_str_lossy()));
        (path, old, entries, outline, diff)
    };
    let take = |(path, old, entries, outline, diff): (BString, BString, Vec<_>, _, _)| {
        if old != path {
            let words = |path: &BString| path.to_str_lossy().into_owned();
            renamed.insert(words(&old), words(&path));
        }
        files.push(Changed {
            file: files.len(),
            entries: entries.into(),
            outline: Option::map(outline, Arc::new),
        });
        diffs.extend(Option::map(diff, |diff: FileDiff| (path, Cow::Owned(diff))));
    };
    each(&repo, changes, &stop, read, take);
    Ok(Files {
        changed: files,
        diffs,
        renamed,
        unlisted: Box::new(unlisted(&repo, plan.spec.snapshots(false))),
    })
}

/// What reads a file of `repo` on the new one of `snapshots`.
pub(in crate::review::groups) fn unlisted(
    repo: &Repo,
    snapshots: Option<[Snapshot; 2]>,
) -> impl Fn(&str) -> Option<Text> + use<> {
    let repo = repo.clone();
    move |path| settle::loader(&repo, snapshots)(BStr::new(path), Side::New)
}

/// What of the change no page names, so that one more apply can name it.
pub(crate) struct NotCovered {
    /// The first [`LISTED`] files, the code first: which kind it is, how many
    /// lines, and of one that's named in part, what's left of it.
    files: Vec<(String, Kind, usize, Vec<String>)>,
    /// How many there are, and of which kinds in words.
    of: usize,
    kinds: String,
    unsaid: Option<Unsaid>,
}

impl NotCovered {
    /// Of `walkthrough` as it's kept, in the diff of `plan`, which is read
    /// whole.
    pub(crate) fn read(plan: &Plan, walkthrough: &Walkthrough, ctx: &Ctx) -> Result<Self, Error> {
        Ok(Self::of(&read(plan, walkthrough, ctx)?, walkthrough))
    }

    fn of(files: &Files, walkthrough: &Walkthrough) -> Self {
        let sorted = files.sorted(walkthrough);
        let unsaid = sorted.unsaid();
        let left = match unsaid {
            Some(Unsaid { alone: true, .. }) => &[],
            _ => sorted.left(),
        };
        let file = |left: &Left| {
            let path = files.changed[left.file].path();
            let rest = files.diffs.contains_key(path);
            let rest = rest.then(|| rest_of(left, sorted.rest(), files));
            let path = path.to_str_lossy().into_owned();
            (path, left.kind, left.lines, rest.unwrap_or_default())
        };
        Self {
            files: left.iter().take(LISTED).map(file).collect(),
            of: left.len(),
            kinds: left_words(left.iter().map(|left| left.kind)),
            unsaid,
        }
    }

    pub(crate) fn print(&self, c: &mut Canvas) {
        if let Some(unsaid) = self.unsaid.filter(|unsaid| unsaid.alone) {
            let says = format!("covered: everything but {}", unsaid.words());
            c.line(Role::Plain, &says);
            return;
        }
        if self.files.is_empty() {
            c.line(Role::Plain, "every change is on a page");
            return;
        }
        c.line(Role::Plain, &format!("not covered: {}", self.kinds));
        let mut last = None;
        for (path, kind, lines, rest) in &self.files {
            if last.replace(*kind) != Some(*kind) {
                let kind = match kind {
                    Kind::Other => "other files",
                    kind => kind_name(*kind),
                };
                c.line(Role::Dim, &format!("  {kind}"));
            }
            let lines = plural(*lines, "line");
            c.line(Role::Plain, &format!("    {}  {lines}", one_line(path)));
            for what in rest {
                c.line(Role::Dim, &format!("      {what}"));
            }
        }
        if self.of > self.files.len() {
            let more = thousands(self.of - self.files.len());
            c.line(Role::Dim, &format!("    and {more} more files"));
        }
        if let Some(unsaid) = self.unsaid {
            c.line(Role::Dim, &format!("  and {}", unsaid.words()));
        }
    }

    /// As JSON: `files`, each its `path`, `kind`, `lines` and the `rest` of
    /// one named in part, of `total_files`, and in `also`, in words, what's
    /// left out that has nothing to read.
    pub(crate) fn to_json(&self) -> Value {
        let files = self.files.iter().map(|(path, kind, lines, rest)| {
            let rest = rest.iter().map(|of| kept::string(of)).collect();
            kept::object(vec![
                ("path", kept::string(path)),
                ("kind", kept::string(kind_name(*kind))),
                ("lines", number(*lines)),
                ("rest", Value::Array(rest)),
            ])
        });
        let also = self.unsaid.map(Unsaid::words);
        kept::object(vec![
            ("files", Value::Array(files.collect())),
            ("total_files", number(self.of)),
            ("also", also.map_or(Value::Null, |of| kept::string(&of))),
        ])
    }
}

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Code => "code",
        Kind::Tests => "tests",
        Kind::Docs => "docs",
        Kind::Other => "other",
    }
}

/// What's left of a file that pages name some of, each as a page would name
/// it: `function:cancel`, `lines 3-5`, `old lines 8-9`.
fn rest_of(left: &Left, rest: &[Part], files: &Files) -> Vec<String> {
    let runs = |lines: &Lines, side: Side| {
        let old = match side {
            Side::Old => "old ",
            Side::New => "",
        };
        let runs = lines.ranges(side).iter();
        runs.map(move |run| format!("{old}lines {}-{}", run.start + 1, run.end))
            .collect::<Vec<_>>()
    };
    let of = rest.iter().filter(|part| part.file == left.file);
    let mut out: Vec<String> = Vec::new();
    for part in of {
        let change = part.change();
        if matches!(change.what, What::Item(_)) {
            out.push(change.id.clone());
            continue;
        }
        let outside = || {
            let outline = files.changed[part.file].outline.as_ref()?;
            let on = |side| {
                let places = outline.outside.iter().filter(move |of| of.side == side);
                places.map(|of| of.lines.clone()).collect::<Vec<_>>()
            };
            Some(Arc::new(Lines::new(on(Side::Old), on(Side::New))))
        };
        if let Some(lines) = part.lines.clone().or_else(outside) {
            out.extend(runs(&lines, Side::New));
            out.extend(runs(&lines, Side::Old));
        }
    }
    if out.len() > LISTED_OF_ONE {
        let more = out.len() - LISTED_OF_ONE;
        out.truncate(LISTED_OF_ONE);
        out.push(format!("and {more} more"));
    }
    out
}
