//! `dffy findings`: listing what reviewers found in a change, and taking
//! more of it. What's given is checked against the diff first, and anything
//! wrong is refused with all that is.

use std::collections::HashMap;
use std::io::{self, IsTerminal as _, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::SystemTime;

use dffy_core::diff::Options;
use dffy_core::document::Side;
use dffy_core::git::{FileChange, Revisions, WhichCheckpoint};

use super::super::{Subject, kept};
use super::checks::{AskedFor, From, Ran};
use super::{Added, Files};
use crate::cli::{FindingsAction, FindingsArgs};
use crate::plugin::json::{self, Value};
use crate::print::{self, Plan, Summary, Target};
use crate::render::Canvas;
use crate::review::finding::{self, Place, Report};
use crate::review::model::text::{age, now, one_line};
use crate::review::session::plural;
use crate::review::{self, Comment, number};
use crate::theme::Role;
use crate::{Ctx, Error};

/// The columns texts are printed in.
const PROSE: usize = 80;

/// Where findings are kept: `file`, the threads of `branch` there.
pub(crate) struct At {
    pub file: PathBuf,
    pub branch: Option<String>,
}

pub(crate) fn run(
    (dir, file): (Option<&Path>, Option<&Path>),
    args: FindingsArgs,
    ctx: &Ctx,
) -> Result<ExitCode, Error> {
    if args.action.is_some() && (args.json || !args.revs.is_empty()) {
        return Err(Error::fatal(
            "--json is for listing, and revisions go after apply",
        ));
    }
    let (revisions, reverse) = match &args.action {
        Some(FindingsAction::Apply { revs, sides, .. }) => {
            let revisions = Revisions {
                revs: revs.clone(),
                staged: sides.staged,
                unstaged: sides.unstaged,
                merge_base: sides.merge_base,
                since_checkpoint: sides.since_checkpoint.map(WhichCheckpoint::Number),
            };
            (revisions, sides.reverse)
        }
        None => {
            let revisions = Revisions {
                revs: args.revs.clone(),
                ..Revisions::default()
            };
            (revisions, false)
        }
    };
    let plan = print::prepare(dir, &Target::Diff(&revisions), &[], Summary::Diff, reverse)?;
    let at = At {
        // A review's file keeps no branches apart.
        branch: (file.is_none())
            .then(|| review::current_branch(&plan.repo))
            .flatten(),
        file: crate::comments_file(dir, file, Some(&plan.repo))?,
    };
    match args.action {
        None => list(&plan, &at, args.json, ctx),
        Some(FindingsAction::Apply {
            author,
            checked,
            part,
            change,
            paths,
            ..
        }) => {
            if io::stdin().is_terminal() {
                return Err(Error::Fatal {
                    message: "dffy findings apply reads JSON from stdin, and stdin is a terminal"
                        .into(),
                    hint: Some("dffy agents show has an example".into()),
                });
            }
            let mut input = Vec::new();
            io::stdin().lock().read_to_end(&mut input)?;
            let given = finding::read(&input);
            let snapshots = plan.spec.snapshots(reverse);
            let subject = Subject::of_command(&plan.repo, (&revisions, snapshots), change);
            let by = Reviewer {
                name: author,
                checked: checked.map(|what| Check { what, part, paths }),
            };
            let added = write((&plan, &at, &subject), given, by, ctx)?;
            let mut c = Canvas::default();
            c.line(Role::Plain, &added.words());
            crate::write_stdout(ctx, &c)
        }
    }
}

/// Who found something, and what they checked.
pub(crate) struct Reviewer {
    pub name: String,
    pub checked: Option<Check>,
}

/// A check that someone made.
pub(crate) struct Check {
    pub what: String,
    /// The part of the walkthrough it was of.
    pub part: Option<String>,
    /// The files and folders it was of, by their paths in the change: all of
    /// it without any.
    pub paths: Vec<String>,
}

impl Check {
    /// Whether it was of the file at `path`.
    fn is_of(&self, path: &str) -> bool {
        let mut paths = self.paths.iter().map(|of| of.trim_end_matches('/'));
        self.paths.is_empty()
            || paths.any(|of| {
                let rest = path.strip_prefix(of);
                rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
            })
    }
}

/// Starts the threads of those `given` that there are none of yet, `by` a
/// reviewer, and keeps what they checked of `subject`. With anything wrong in
/// any, all of that is the error, and nothing is written.
pub(crate) fn write(
    (plan, at, subject): (&Plan, &At, &Subject),
    given: Result<Report, Vec<String>>,
    by: Reviewer,
    ctx: &Ctx,
) -> Result<Added, Error> {
    let refused = |problems: Vec<String>| {
        let n = plural(problems.len(), "problem");
        Error::fatal(format!("nothing written: {n}\n{}", problems.join("\n")))
    };
    let Report {
        findings: given,
        asked,
    } = given.map_err(refused)?;
    let there = review::read(&at.file).map_err(Error::fatal)?.comments;
    let there: Vec<Comment> = there
        .into_iter()
        .filter(|of| of.finding.is_some())
        .collect();
    let (changes, options) = changes(plan, ctx)?;
    let diff = (&changes[..], &options);
    // What was checked is kept with what each file has then.
    let files = if by.checked.is_some() || !asked.is_empty() {
        Files::read(&plan.repo, diff, |_| true)
    } else {
        Files::of(&plan.repo, diff, &given, &there)
    };
    let found = files.comments(&given, &by.name).map_err(refused)?;
    let mut read = files.held.hashes();
    if let Some(check) = &by.checked {
        read.retain(|path, _| check.is_of(path));
        // One of several may have gone from the change since it was read.
        if read.is_empty() && !check.paths.is_empty() {
            let paths = check.paths.iter();
            let paths = paths.map(|path| format!("{path} isn't in the change"));
            return Err(refused(paths.collect()));
        }
    }
    let added = files.add(found, &at.file, at.branch.as_deref());
    let added = added.map_err(|why| Error::fatal(format!("nothing written: {why}")))?;
    if by.checked.is_none() && asked.is_empty() {
        return Ok(added);
    }
    let asked = AskedFor::of(&asked, &files, &by.name, From::Reviewer);
    let some = by.checked.as_ref().is_some_and(|of| !of.paths.is_empty());
    let ran = by.checked.map(|of| Ran {
        what: of.what,
        part: of.part,
        by: by.name,
        at: review::timestamp(SystemTime::now()),
        took: None,
        files: read,
        left_out: HashMap::new(),
        dropped: Vec::new(),
    });
    let kept = subject.keep_checked(ran, asked, some);
    kept.map_err(|why| Error::fatal(format!("that it was checked isn't kept: {why}")))?;
    Ok(added)
}

fn changes(plan: &Plan, ctx: &Ctx) -> Result<(Vec<FileChange>, Options), Error> {
    let mut changes = Vec::new();
    plan.for_each_change(ctx, &mut |change| {
        changes.extend(change);
        Ok(())
    })?;
    let options = Options {
        whitespace: ctx.config.whitespace,
        ..Options::default()
    };
    Ok((changes, options))
}

/// The open findings in the diff of `plan`, each where it is now.
pub(crate) fn open(plan: &Plan, at: &At, ctx: &Ctx) -> Result<Vec<(Comment, Place)>, Error> {
    let all = review::read(&at.file).map_err(Error::fatal)?.comments;
    let open = all
        .into_iter()
        .filter(|of| of.finding.is_some() && !of.resolved && of.on_branch(at.branch.as_deref()));
    let open: Vec<Comment> = open.collect();
    let (changes, options) = changes(plan, ctx)?;
    let files = Files::of(&plan.repo, (&changes, &options), &[], &open);
    let mut out: Vec<(Comment, Place)> = (open.into_iter())
        .filter_map(|of| {
            let place = files.now(&of).or_else(|| super::written(&of))?;
            files.held.diff(&place.path, place.side)?;
            Some((of, place))
        })
        .collect();
    out.sort_by(|(a, _), (b, _)| {
        let of = |of: &Comment| of.finding.as_ref().map(|of| (of.check.clone(), of.harm));
        of(a).cmp(&of(b))
    });
    Ok(out)
}

/// A finding as `dffy findings apply` takes it.
pub(crate) fn as_given(comment: &Comment, place: &Place) -> Value {
    let (says, because) = finding::words(comment);
    let mut fields = vec![
        ("path", kept::string(&place.path)),
        (
            "side",
            kept::string(match place.side {
                Side::Old => "old",
                Side::New => "new",
            }),
        ),
        ("start", number(place.lines.start + 1)),
        ("end", number(place.lines.end)),
    ];
    if let Some(finding) = &comment.finding {
        fields.extend([
            ("check", kept::string(finding.check.name())),
            ("says", kept::string(says)),
            ("because", kept::string(because)),
            ("harm", kept::string(finding.harm.name())),
            ("known", kept::string(finding.known.name())),
        ]);
    }
    kept::object(fields)
}

fn list(plan: &Plan, at: &At, json: bool, ctx: &Ctx) -> Result<ExitCode, Error> {
    let open = open(plan, at, ctx)?;
    if json {
        let all = open.iter().map(|(of, place)| as_given(of, place));
        let mut out = String::new();
        json::write(&mut out, &Value::Array(all.collect()));
        out.push('\n');
        io::stdout().lock().write_all(out.as_bytes())?;
        return Ok(ExitCode::SUCCESS);
    }
    let mut c = Canvas::default();
    if open.is_empty() {
        c.line(Role::Dim, "there are no findings in these changes");
    }
    for (i, (of, place)) in open.iter().enumerate() {
        if i > 0 {
            c.end_line();
        }
        let Some(finding) = &of.finding else {
            continue;
        };
        c.push(Role::FileHeader, &one_line(finding.check.name()));
        c.push(Role::Plain, &format!("  {}", one_line(&place.words())));
        let who = one_line(&review::who(&of.author));
        let known = finding.known.name();
        let when = age(&of.created, now());
        c.line(Role::Dim, &format!("  {who} {known} it, {when}"));
        let (says, because) = finding::words(of);
        for text in [says, because] {
            for line in dffy_graph::wrap(&one_line(text), PROSE - 2) {
                c.spaces(Role::Plain, 2);
                c.line(Role::Plain, &line);
            }
        }
    }
    crate::write_stdout(ctx, &c)
}
