//! A walkthrough as JSON: the shape an agent gives and `--json` prints, read
//! so that every problem with it is said at once, by page. Kept, each change
//! has the hashes and the text it's found again by too.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::ops::Range;
use std::sync::Arc;

use dffy_core::annotation::Anchor;
use dffy_core::document::Side;

use super::super::decisions::raised::lines;
use super::super::kept;
use super::{
    ASKED, Diagram, LABEL, LINE, MOST_ASKED, MOST_BOXES, MOST_PAGES, Name, Page, TEXT, TITLE, WHAT,
    Walkthrough, Was, Which,
};
use crate::plugin::json::Value;
use crate::review::model::text::one_line;
use crate::review::{number, session::plural};

/// What's wrong with a walkthrough, all of it or a page's own by the page's
/// place.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Problems(BTreeMap<Option<usize>, Vec<String>>);

impl Problems {
    pub(super) fn add(&mut self, page: Option<usize>, what: impl Into<String>) {
        self.0.entry(page).or_default().push(what.into());
    }

    pub(super) fn len(&self) -> usize {
        self.0.values().map(Vec::len).sum()
    }

    /// Each on a line, a page's under its title as `titles` have it.
    pub(super) fn words(&self, titles: &[&str]) -> String {
        let mut out = String::new();
        for (page, problems) in &self.0 {
            let inside = match page {
                Some(page) => {
                    let title = titles.get(*page).map_or("", |title| title);
                    let _ = writeln!(out, "  page {}, \"{}\":", page + 1, one_line(title));
                    "    "
                }
                None => "  ",
            };
            for problem in problems {
                let _ = writeln!(out, "{inside}{}", one_line(problem));
            }
        }
        out.truncate(out.trim_end().len());
        out
    }
}

/// Reads `value`, with empty words where one is wrong, and what's wrong with
/// it. What its names name isn't looked for.
pub(super) fn parse(value: &Value) -> (Walkthrough, Problems) {
    let mut problems = Problems::default();
    known(value, &["what", "asked", "pages"], None, &mut problems);
    let what = text(value, "what", WHAT, None, &mut problems);
    let asked = asked(value, &mut problems);
    let given = value.get("pages").and_then(Value::as_array);
    if given.is_none_or(<[Value]>::is_empty) {
        problems.add(None, "`pages` is to be a list of 1 to 7 pages");
    }
    let given = given.unwrap_or_default();
    if given.len() > MOST_PAGES {
        let words = format!("{} pages, at most {MOST_PAGES}: join some", given.len());
        problems.add(None, words);
    }
    let mut pages: Vec<Arc<Page>> = Vec::new();
    for (at, value) in given.iter().enumerate() {
        let page = page(value, at, &mut problems);
        let same = |of: &Arc<Page>| !page.title.is_empty() && of.title == page.title;
        if pages.iter().any(same) {
            problems.add(Some(at), "another page has this title");
        }
        pages.push(Arc::new(page));
    }
    let out = Walkthrough {
        agent: String::new(),
        at: String::new(),
        wrote: false,
        run: false,
        what,
        asked,
        pages,
    };
    (out, problems)
}

/// What `value` says that whoever made the change was asked for, if it does.
fn asked(value: &Value, problems: &mut Problems) -> Vec<String> {
    let given = match value.get("asked") {
        None | Some(Value::Null) => return Vec::new(),
        Some(given) => given.as_array(),
    };
    let Some(given) = given else {
        problems.add(None, "`asked` is to be a list of what you were asked for");
        return Vec::new();
    };
    if given.len() > MOST_ASKED {
        let words = format!("{} in `asked`, at most {MOST_ASKED}", given.len());
        problems.add(None, words);
    }
    let each = given.iter().enumerate().map(|(at, value)| {
        let text = value.as_str().unwrap_or_default();
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let count = length(&text);
        if count == 0 {
            problems.add(None, format!("`asked` {} says nothing", at + 1));
        } else if count > ASKED {
            let words = plural(count, "character");
            problems.add(
                None,
                format!("`asked` {} is {words}, at most {ASKED}", at + 1),
            );
        }
        text
    });
    each.collect()
}

/// A page as an agent that read the change says it, without what of it
/// [`parse`] would refuse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::review::groups) struct Told {
    pub page: Page,
    /// How many of its changes can't be read.
    pub unread: usize,
    /// Its diagram can't be drawn.
    pub undrawn: bool,
}

/// The page that `value` is; `None` without its words. What's too long is
/// cut. Its changes may have their lines as a decision's proof does.
pub(in crate::review::groups) fn told(value: &Value) -> Option<Told> {
    let words =
        |key: &str, most| Some(cut(value.get(key)?.as_str()?, most)).filter(|t| !t.is_empty());
    let mut page = Page {
        title: words("title", TITLE)?,
        line: words("line", LINE)?,
        text: {
            let says = cut_written(value.get("text")?.as_str()?, TEXT);
            Some(says).filter(|says| !says.is_empty())?
        },
        changes: Vec::new(),
        diagram: None,
    };
    let mut unread = 0;
    let given = value.get("changes").and_then(Value::as_array);
    for value in given.unwrap_or_default() {
        match name(&numbered(value), &[]) {
            Ok(name) if page.changes.iter().any(|of| of.names(&name)) => {}
            Ok(name) => page.changes.push(name),
            Err(_) => unread += 1,
        }
    }
    let mut undrawn = false;
    if let Some(Value::Object(fields)) = value.get("diagram") {
        let boxes = value.get("diagram").and_then(|of| of.get("boxes"));
        let boxes = boxes.and_then(Value::as_array).unwrap_or_default();
        let boxes: Vec<Value> = boxes.iter().map(numbered).collect();
        let mut fields = fields.clone();
        fields.retain(|(key, _)| key != "boxes");
        fields.push(("boxes".to_owned(), Value::Array(boxes)));
        let mut problems = Problems::default();
        let mut changes = page.changes.clone();
        let drawn = diagram(&Value::Object(fields), &mut changes, 0, &mut problems);
        undrawn = problems.len() > 0;
        if !undrawn {
            (page.changes, page.diagram) = (changes, drawn);
        }
    }
    Some(Told {
        page,
        unread,
        undrawn,
    })
}

/// `value`, a change, with its `lines` as `start` and `end`, and without the
/// `note` that a proof has.
fn numbered(value: &Value) -> Value {
    let Value::Object(fields) = value else {
        return value.clone();
    };
    let mut fields = fields.clone();
    fields.retain(|(key, _)| key != "note");
    if let Some(lines) = lines(value) {
        fields.retain(|(key, _)| !matches!(key.as_str(), "lines" | "line" | "start" | "end"));
        fields.extend([
            ("start".to_owned(), number(lines.start + 1)),
            ("end".to_owned(), number(lines.end)),
        ]);
    }
    Value::Object(fields)
}

/// `text` on one line, its words that are past `most` characters left out.
pub(in crate::review::groups) fn cut(text: &str, most: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= most {
        return text;
    }
    let end = (text.char_indices().nth(most - 1)).map_or(text.len(), |(at, _)| at);
    let head = text[..end].rsplit_once(' ').map_or(&text[..end], |of| of.0);
    format!("{head}…")
}

/// How many characters the words of `text` take on one line.
fn length(text: &str) -> usize {
    let words = text.split_whitespace().map(|word| word.chars().count() + 1);
    words.sum::<usize>().saturating_sub(1)
}

/// `text` in its own lines, as Markdown needs them, without the space they
/// end with and with one blank line at most between two.
fn written(text: &str) -> String {
    let mut lines: Vec<&str> = text.lines().map(str::trim_end).collect();
    lines.dedup_by(|a, b| a.is_empty() && b.is_empty());
    lines.join("\n").trim_matches('\n').to_owned()
}

/// [`cut`] of `text` as it's [`written`].
fn cut_written(text: &str, most: usize) -> String {
    let text = written(text);
    if length(&text) <= most {
        return text;
    }
    let end = (text.char_indices().nth(most - 1)).map_or(text.len(), |(at, _)| at);
    let head = text[..end].rsplit_once(char::is_whitespace);
    format!("{}…", head.map_or(&text[..end], |of| of.0.trim_end()))
}

/// [`parse`] of one that was kept, whole.
pub(super) fn read(value: &Value) -> Result<Walkthrough, Problems> {
    let Value::Object(fields) = value else {
        return Err(Problems::default());
    };
    // Beside what's given it has what it's kept with.
    let given = fields
        .iter()
        .filter(|(key, _)| matches!(key.as_str(), "what" | "asked" | "pages"));
    let (out, problems) = parse(&Value::Object(given.cloned().collect()));
    if problems.len() == 0 {
        Ok(out)
    } else {
        Err(problems)
    }
}

fn page(value: &Value, at: usize, problems: &mut Problems) -> Page {
    let page = Some(at);
    let fields = ["title", "line", "text", "changes", "diagram"];
    known(value, &fields, page, problems);
    let title = text(value, "title", TITLE, page, problems);
    let line = text(value, "line", LINE, page, problems);
    text(value, "text", TEXT, page, problems);
    let says = value.get("text").and_then(Value::as_str);
    let says = written(says.unwrap_or_default());
    let given = value.get("changes").and_then(Value::as_array);
    if given.is_none_or(<[Value]>::is_empty) {
        problems.add(page, "`changes` is to be a list of the changes it's about");
    }
    let mut changes: Vec<Name> = Vec::new();
    for value in given.unwrap_or_default() {
        match name(value, &[]) {
            Ok(name) if changes.iter().any(|of| of.names(&name)) => {
                problems.add(page, format!("{} is there twice", name.words()));
            }
            Ok(name) => changes.push(name),
            Err(why) => problems.add(page, why),
        }
    }
    let diagram = match value.get("diagram") {
        None | Some(Value::Null) => None,
        Some(value) => diagram(value, &mut changes, at, problems),
    };
    Page {
        title,
        line,
        text: says,
        changes,
        diagram,
    }
}

/// The change `value` names, `beside` being what else it has.
fn name(value: &Value, beside: &[&str]) -> Result<Name, String> {
    let mut shown = String::new();
    crate::plugin::json::write(&mut shown, value);
    let Value::Object(fields) = value else {
        return Err(format!("{shown} isn't a change: give its `path`"));
    };
    let mine = [
        "path",
        "id",
        "side",
        "start",
        "end",
        "unchanged",
        "hash",
        "change",
        "anchor",
        "files",
    ];
    for (key, _) in fields {
        if !mine.contains(&key.as_str()) && !beside.contains(&key.as_str()) {
            return Err(format!("{shown} has `{key}`, which says nothing"));
        }
    }
    let path = kept::text(value, "path").filter(|path| !path.is_empty());
    let path = path.ok_or_else(|| format!("{shown} has no `path`"))?;
    let id = kept::text(value, "id");
    let line = |key: &str| {
        value
            .get(key)
            .map(|of| of.as_usize().filter(|&line| line > 0))
    };
    let unchanged = match value.get("unchanged") {
        None => false,
        Some(Value::Bool(unchanged)) => *unchanged,
        Some(_) => return Err(format!("{shown}: `unchanged` is `true` or `false`")),
    };
    let which = match (id, line("start"), line("end")) {
        (Some(_), Some(_), _) | (Some(_), _, Some(_)) => {
            return Err(format!("{shown} has an `id` and lines: give one"));
        }
        (Some(_), ..) | (_, None, None) if unchanged => {
            return Err(format!(
                "{shown}: code that's unchanged is named by its lines, `start` and `end`"
            ));
        }
        (Some(_), ..) | (_, Some(_), _) | (.., Some(_)) if path.ends_with('/') => {
            return Err(format!(
                "{shown}: {path} is a folder, which is named by its path alone"
            ));
        }
        (Some(id), None, None) => Which::Id(id),
        (None, None, None) if path.ends_with('/') => Which::Folder,
        (None, None, None) => Which::File,
        (None, Some(Some(first)), Some(Some(last))) if unchanged && first <= last => {
            if value
                .get("side")
                .is_some_and(|side| side.as_str() != Some("new"))
            {
                return Err(format!("{shown}: what's unchanged has no old side"));
            }
            Which::Unchanged {
                lines: first - 1..last,
                anchor: anchor(value.get("anchor")).unwrap_or_default(),
            }
        }
        (None, Some(Some(first)), Some(Some(last))) if first <= last => Which::Lines {
            side: match value.get("side").map(Value::as_str) {
                None | Some(Some("new")) => Side::New,
                Some(Some("old")) => Side::Old,
                Some(_) => return Err(format!("{shown}: `side` is `old` or `new`")),
            },
            lines: first - 1..last,
            anchor: anchor(value.get("anchor")).unwrap_or_default(),
        },
        _ => {
            return Err(format!(
                "{shown}: `start` and `end` are the first line and the last, from 1"
            ));
        }
    };
    let files = kept::list(value, "files", |of| {
        Some((kept::text(of, "path")?, was(of)))
    });
    Ok(Name {
        path,
        which,
        was: was(value),
        each: files.unwrap_or_default(),
    })
}

fn was(value: &Value) -> Was {
    let hash = |key: &str| {
        let hash = value.get(key).and_then(Value::as_str);
        hash.and_then(|hash| u64::from_str_radix(hash, 16).ok())
            .unwrap_or_default()
    };
    Was {
        text: hash("hash"),
        change: hash("change"),
    }
}

fn anchor(value: Option<&Value>) -> Option<Anchor> {
    let lines = |key| kept::list(value?, key, |line| line.as_str().map(str::to_owned));
    Some(Anchor {
        before: lines("before")?,
        lines: lines("lines")?,
        after: lines("after")?,
    })
}

/// The diagram `value` of the page at `at`, whose boxes are of `changes`. A
/// page that names all of a file, or a folder, names what's in it: a box of
/// that has it among the changes too, before the one it's part of.
fn diagram(
    value: &Value,
    changes: &mut Vec<Name>,
    at: usize,
    problems: &mut Problems,
) -> Option<Diagram> {
    let page = Some(at);
    known(value, &["boxes", "arrows"], page, problems);
    let given = value.get("boxes").and_then(Value::as_array);
    let given = given.unwrap_or_default();
    if given.is_empty() {
        problems.add(page, "the diagram has no `boxes`");
        return None;
    }
    if given.len() > MOST_BOXES {
        let words = format!("{} boxes, at most {MOST_BOXES}", given.len());
        problems.add(page, words);
    }
    let mut boxes: Vec<(String, usize)> = Vec::new();
    // Those of boxes with something wrong too, which an arrow may name.
    let mut labels: Vec<String> = Vec::new();
    for value in given {
        let before = problems.len();
        let label = text(value, "label", LABEL, page, problems);
        let twice = labels.contains(&label);
        labels.push(label.clone());
        if problems.len() > before {
            continue;
        }
        if twice {
            problems.add(page, format!("two boxes are called \"{label}\""));
        }
        let of = match name(value, &["label"]) {
            Ok(of) => of,
            Err(why) => {
                problems.add(page, why);
                continue;
            }
        };
        if let Some(change) = changes.iter().position(|change| change.names(&of)) {
            boxes.push((label, change));
            continue;
        }
        let around = |change: &Name| {
            !matches!(of.which, Which::Unchanged { .. })
                && match change.which {
                    Which::File => of.path == change.path,
                    Which::Folder => of.path.starts_with(&change.path),
                    _ => false,
                }
        };
        let Some(change) = changes.iter().position(around) else {
            let words = of.words();
            problems.add(
                page,
                format!(
                    "box \"{label}\" names {words}, which isn't in the page's `changes`: add it there"
                ),
            );
            continue;
        };
        for (_, at) in &mut boxes {
            *at += usize::from(*at >= change);
        }
        changes.insert(change, of);
        boxes.push((label, change));
    }
    let mut arrows = Vec::new();
    let given = value.get("arrows").map(Value::as_array);
    if given == Some(None) {
        problems.add(page, "`arrows` is to be a list of pairs of labels");
    }
    for arrow in given.flatten().unwrap_or_default() {
        let label = |at: usize| arrow.as_array()?.get(at)?.as_str();
        let (Some(from), Some(to), None) = (label(0), label(1), label(2)) else {
            problems.add(page, "an arrow is two labels: [\"from\",\"to\"]");
            continue;
        };
        let mut place = |label: &str| {
            let at = boxes.iter().position(|(of, _)| of == label);
            if !labels.iter().any(|of| of == label) {
                problems.add(page, format!("an arrow names \"{label}\", which is no box"));
            }
            at
        };
        if let (Some(from), Some(to)) = (place(from), place(to)) {
            arrows.push((from, to));
        }
    }
    Some(Diagram { boxes, arrows })
}

/// The text `key` of `value`, at most so many characters of it.
fn text(
    value: &Value,
    key: &str,
    most: usize,
    page: Option<usize>,
    problems: &mut Problems,
) -> String {
    let text = value.get(key).and_then(Value::as_str);
    let words: Vec<&str> = text.unwrap_or_default().split_whitespace().collect();
    let text = words.join(" ");
    let count = length(&text);
    if count == 0 {
        problems.add(page, format!("`{key}` is missing"));
    } else if count > most {
        let words = format!("`{key}` is {}, at most {most}", plural(count, "character"));
        problems.add(page, words);
    }
    text
}

/// Says which fields of `value` aren't any of `fields`: one misspelled
/// would go unseen.
fn known(value: &Value, fields: &[&str], page: Option<usize>, problems: &mut Problems) {
    let Value::Object(given) = value else {
        problems.add(page, "it isn't a JSON object");
        return;
    };
    for (key, _) in given {
        if !fields.contains(&key.as_str()) {
            let words = format!("`{key}` says nothing: the fields are {}", fields.join(", "));
            problems.add(page, words);
        }
    }
}

impl Walkthrough {
    /// The fields an agent gave, or with `kept`, those with what each change
    /// is found again by.
    pub(super) fn given(&self, kept: bool) -> Vec<(&'static str, Value)> {
        let pages = self.pages.iter().map(|page| {
            let changes = page.changes.iter().map(|name| of_name(name, None, kept));
            let mut fields = vec![
                ("title", kept::string(&page.title)),
                ("line", kept::string(&page.line)),
                ("text", kept::string(&page.text)),
                ("changes", Value::Array(changes.collect())),
            ];
            fields.extend(page.diagram.as_ref().map(|diagram| {
                let label = |at: usize| kept::string(&diagram.boxes[at].0);
                let boxes = (diagram.boxes.iter())
                    .map(|(label, change)| of_name(&page.changes[*change], Some(label), false));
                let arrows = diagram.arrows.iter();
                let arrows = arrows.map(|&(from, to)| Value::Array(vec![label(from), label(to)]));
                let fields = vec![
                    ("boxes", Value::Array(boxes.collect())),
                    ("arrows", Value::Array(arrows.collect())),
                ];
                ("diagram", kept::object(fields))
            }));
            kept::object(fields)
        });
        let mut out = vec![("what", kept::string(&self.what))];
        if !self.asked.is_empty() {
            let asked = self.asked.iter().map(|of| kept::string(of));
            out.push(("asked", Value::Array(asked.collect())));
        }
        out.push(("pages", Value::Array(pages.collect())));
        out
    }
}

fn of_name(name: &Name, label: Option<&str>, kept: bool) -> Value {
    let mut fields: Vec<(&str, Value)> = Vec::new();
    fields.extend(label.map(|label| ("label", kept::string(label))));
    fields.push(("path", kept::string(&name.path)));
    let hashes = |was: &Was| {
        [
            ("hash", kept::hash(was.text)),
            ("change", kept::hash(was.change)),
        ]
    };
    let place = |fields: &mut Vec<(&str, Value)>, lines: &Range<usize>, anchor: &Anchor| {
        fields.extend([
            ("start", number(lines.start + 1)),
            ("end", number(lines.end)),
        ]);
        if kept {
            let lines =
                |lines: &[String]| Value::Array(lines.iter().map(|l| kept::string(l)).collect());
            let anchor = vec![
                ("before", lines(&anchor.before)),
                ("lines", lines(&anchor.lines)),
                ("after", lines(&anchor.after)),
            ];
            fields.push(("anchor", kept::object(anchor)));
        }
    };
    match &name.which {
        Which::File if kept => fields.extend(hashes(&name.was)),
        Which::Folder if kept => {
            let files = name.each.iter().map(|(path, was)| {
                let path = [("path", kept::string(path))].into_iter();
                kept::object(path.chain(hashes(was)).collect())
            });
            fields.push(("files", Value::Array(files.collect())));
        }
        Which::File | Which::Folder => {}
        Which::Id(id) => {
            fields.push(("id", kept::string(id)));
            fields.extend(hashes(&name.was).into_iter().filter(|_| kept));
        }
        Which::Lines {
            side,
            lines,
            anchor,
        } => {
            let side = match side {
                Side::Old => "old",
                Side::New => "new",
            };
            fields.push(("side", kept::string(side)));
            place(&mut fields, lines, anchor);
        }
        Which::Unchanged { lines, anchor } => {
            place(&mut fields, lines, anchor);
            fields.push(("unchanged", Value::Bool(true)));
        }
    }
    kept::object(fields)
}
