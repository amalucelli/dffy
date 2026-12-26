//! What there is to say of a change whoever read it, under the decisions an
//! agent raised or alone: what dffy is sure of, a line each with the places
//! it counts, and what isn't known. To add one, add a [`Fact`] to
//! [`Page::find_facts`].

use std::sync::Arc;

use dffy_core::bstr::BString;
use dffy_core::document::Side;
use dffy_core::overview::{self, Kind, Lines, Seen, Touch};

use super::{MARKED, Page, Said, cut};
use crate::columns::Columns as _;
use crate::render::{escape, thousands};
use crate::review::session::plural;
use crate::theme::Role;
use crate::tui::overview::page::{Goes, Piece, Row, bold, piece, row, strong};
use crate::tui::overview::proof::Place;
use crate::tui::tree::{fit_left, fit_right};

/// What isn't known of a change that no agent read.
const UNKNOWN: &str = "whether it works, or is what you asked for";

/// What the review's CI says, escaped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::tui) struct Ran {
    /// `CI`.
    pub what: &'static str,
    pub says: String,
    pub role: Role,
}

#[derive(Debug, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is so or not on its own"
)]
pub(in crate::tui::overview::page) struct Fact {
    pub what: String,
    pub says: Vec<Piece>,
    /// The one file it's of, escaped.
    pub path: Option<String>,
    /// All it counts, and what there's to say of each, escaped.
    pub places: Vec<Place>,
    pub about: Vec<String>,
    /// The thread that each of the places is of, by its first comment: that's
    /// where `enter` goes.
    pub threads: Vec<String>,
    /// Where `enter` goes, when that isn't one of the places.
    pub goes: Option<Goes>,
    /// It's plain from the change's lines.
    pub plain: bool,
    pub under: Under,
    /// What of it is bad news, whoever read the change.
    pub bad: Option<String>,
    /// Its places are named by [`Fact::about`], the first of them to look
    /// at first, and the details list the first few.
    pub named: bool,
    /// It's what could break, which the details list apart.
    pub breaks: bool,
    /// It's what the review's CI says, which the headline may say instead.
    pub ran: bool,
}

/// What a fact is listed under.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub(in crate::tui) enum Under {
    #[default]
    Sure,
    /// What the code can do that it couldn't, which dffy is sure of too.
    Powers,
    /// What may be nothing.
    Look,
}

impl Under {
    pub(in crate::tui::overview::page) fn title(self) -> &'static str {
        match self {
            Self::Sure => "SURE",
            Self::Powers => "NEW POWERS",
            Self::Look => "WORTH A LOOK",
        }
    }
}

impl Page {
    pub(super) fn find_facts(&mut self) {
        let mut facts: Vec<Fact> = self.stands().collect();
        let told = self.model.told.as_ref();
        let unread = told.map_or(0, |told| told.unread.max(told.sure.unread.len()));
        let sure = told.map(|told| &told.sure);
        if let Some(sure) = sure {
            plain(&sure.facts, Under::Sure, &mut facts);
        }
        facts.extend(self.board.said.checks.iter().map(|ran| Fact {
            what: ran.what.to_owned(),
            says: vec![piece(&*ran.says, ran.role)],
            ran: true,
            ..Fact::default()
        }));
        let contracts = sure.map(|sure| {
            [
                contract(&sure.facts, Under::Sure),
                contract(&sure.look, Under::Look),
            ]
        });
        let [sure_contract, look_contract] = contracts.unwrap_or_default();
        for (what, paths) in &self.model.sure.touches {
            let touched = touched(*what, paths);
            // What changes in them says more.
            if facts.iter().all(|fact| fact.what != touched.what) {
                facts.push(touched);
            }
        }
        facts.extend(sure_contract);
        facts.extend(self.size_fact());
        if let Some(sure) = sure {
            plain(&sure.facts, Under::Powers, &mut facts);
            plain(&sure.look, Under::Look, &mut facts);
            facts.extend(look_contract);
            facts.extend((!sure.apart.is_empty()).then(|| {
                let changes = plural(sure.apart.len(), "separate change");
                let says = format!("could have been {changes}");
                Fact {
                    what: "Apart".to_owned(),
                    says: vec![piece(says, Role::Plain)],
                    plain: true,
                    under: Under::Look,
                    ..Fact::default()
                }
            }));
        }
        (self.board.facts, self.board.unread) = (facts, unread);
        self.board.fact_rows.clear();
    }

    fn size_fact(&self) -> Option<Fact> {
        let size = &self.model.sure.size;
        let all = [size.code, size.tests, size.docs, size.other];
        let sum = |of: fn(&Lines) -> usize| all.iter().map(of).sum::<usize>();
        let files = Some(sum(|lines| lines.files)).filter(|files| *files > 0)?;
        let mut says = Vec::new();
        if self.counted {
            let signed = [
                ('+', sum(|lines| lines.added), Role::Added),
                ('-', sum(|lines| lines.removed), Role::Removed),
            ];
            let signed = signed.into_iter().filter(|(_, n, _)| *n > 0);
            says.extend(
                signed.map(|(sign, n, role)| piece(format!("{sign}{} ", thousands(n)), role)),
            );
            says.push(piece("in ", Role::Plain));
        }
        says.push(piece(plural(files, "file"), Role::Plain));
        Some(Fact {
            what: "Size".to_owned(),
            says,
            ..Fact::default()
        })
    }
}

/// What some facts are of: they share a line, and that's what each counts,
/// one or more.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Of(&'static str, [&'static str; 2]);

const TESTS: Of = Of("Tests", ["test", "tests"]);
const CHECKS: Of = Of("Checks off", ["check", "checks"]);
const RULES: Of = Of("Checks off", ["rule", "rules"]);
const TABLES: Of = Of(DATABASE, ["table", "tables"]);
const PACKAGES: Of = Of(DEPENDENCIES, ["dependency", "dependencies"]);
const COPIES: Of = Of("Copies", ["function", "functions"]);
const WARNINGS: Of = Of("Warnings", ["warning", "warnings"]);

/// What the files of these kinds are listed under too.
const DATABASE: &str = "Database";
const DEPENDENCIES: &str = "Dependencies";
const CONTRACT: &str = "Contract";

fn is_contract(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::ContractDescribed | Kind::ContractPinned | Kind::ContractExported
    )
}

/// How a fact is said.
#[derive(Clone, Copy)]
enum Words {
    /// What it counts, what's said of so many of it, and whether that's bad
    /// news.
    Counts(Of, &'static str, bool),
    Can(Power),
}

/// What code can do, said as what it does.
#[derive(Clone, Copy)]
struct Power {
    /// Those of the same share a line, but for the firsts.
    what: &'static str,
    does: &'static str,
    /// Its places each name what it does that to.
    names: bool,
    /// No other code in the repository does that.
    first: bool,
    bad: bool,
}

impl Power {
    const fn does(what: &'static str, does: &'static str) -> Self {
        Self {
            what,
            does,
            names: false,
            first: false,
            bad: false,
        }
    }

    const fn names(what: &'static str, does: &'static str) -> Self {
        Self {
            names: true,
            ..Self::does(what, does)
        }
    }

    /// It, done at `places`, in pieces that each stay on one line.
    fn says(self, places: &[&Seen]) -> Vec<String> {
        const NAMED: usize = 2;
        let mut names: Vec<String> = Vec::new();
        for about in places.iter().filter_map(|seen| seen.about.as_deref()) {
            let name = escape(about.as_bytes());
            if self.names && !names.contains(&name) {
                names.push(name);
            }
        }
        let mut out = match names.first() {
            Some(name) => vec![format!("{} {name}", self.does)],
            None if places.len() > 1 => {
                let n = thousands(places.len());
                vec![format!("{} in {n} places", self.does)]
            }
            None => vec![self.does.to_owned()],
        };
        for name in names.iter().take(NAMED).skip(1) {
            out.extend([", ".to_owned(), name.clone()]);
        }
        if names.len() > NAMED {
            let more = thousands(names.len() - NAMED);
            out.extend([" ".to_owned(), format!("and {more} more")]);
        }
        if self.first {
            let many = names.len() > 1;
            let first = if many {
                "all firsts here"
            } else {
                "a first here"
            };
            out.extend([", ", first].map(str::to_owned));
        }
        out
    }
}

/// What Rust and Go call unsafe is no check that's turned off.
fn is_unsafe_code(kind: Kind, seen: &Seen) -> bool {
    let named = seen.about.as_deref().unwrap_or_default();
    matches!(kind, Kind::SafetyOff | Kind::SafetyOffFirst) && named.starts_with("unsafe")
}

/// A declaration that's gone is none that changed.
fn is_removed(kind: Kind, seen: &Seen) -> bool {
    kind == Kind::DeclarationChanged && seen.side == Side::Old
}

/// How `kind`, seen at `places`, is said: at no place that
/// [`is_unsafe_code`], or [`is_removed`], or only at those.
#[expect(clippy::too_many_lines, reason = "a table: a row per kind")]
fn words(kind: Kind, places: &[&Seen]) -> Words {
    let each = |one, many| if places.len() == 1 { one } else { many };
    let counts = |of, says| Words::Counts(of, says, false);
    let bad = |of, says| Words::Counts(of, says, true);
    let does = |what, does| Words::Can(Power::does(what, does));
    let names = |what, does| Words::Can(Power::names(what, does));
    let first = |of: Power| {
        Words::Can(Power {
            first: matches!(
                kind,
                Kind::HostFirst | Kind::SettingFirst | Kind::ProgramFirst | Kind::SafetyOffFirst
            ),
            ..of
        })
    };
    match kind {
        Kind::TestRemoved => bad(TESTS, "removed"),
        Kind::TestReplaced => counts(TESTS, "replaced"),
        Kind::TestSkipped => bad(TESTS, "skipped"),
        Kind::TestFocused => bad(TESTS, "run alone"),
        Kind::AnswerChanged => {
            let says = each("now expects another answer", "now expect another answer");
            counts(TESTS, says)
        }
        Kind::AssertionRemoved => counts(TESTS, each("checks less", "check less")),
        Kind::TestAdded => counts(TESTS, "added"),
        Kind::StepRemoved => bad(CHECKS, "removed"),
        Kind::CheckOff => bad(CHECKS, each("stops nothing now", "stop nothing now")),
        Kind::RuleLoosened => bad(RULES, "loosened"),
        Kind::Dropped => {
            let column = |seen: &&Seen| seen.text.to_ascii_lowercase().contains("column");
            let of = if places.iter().all(column) {
                Of(DATABASE, ["column", "columns"])
            } else if places.iter().any(column) {
                Of(DATABASE, ["table or column", "tables and columns"])
            } else {
                TABLES
            };
            counts(of, "dropped")
        }
        Kind::RowsDeleted => {
            let of = ["statement deletes rows", "statements delete rows"];
            counts(Of(DATABASE, of), "")
        }
        Kind::TableChanged => counts(TABLES, "changed"),
        Kind::TableAdded => counts(TABLES, "added"),
        Kind::Secret => {
            let one = "a key or password is written out";
            Words::Can(Power {
                bad: true,
                ..Power::does("Secrets", each(one, "keys or passwords are written out"))
            })
        }
        Kind::HostFirst | Kind::Host => first(Power::names("Hosts", "talks to")),
        Kind::SettingFirst | Kind::Setting => {
            let reads = each("reads the setting", "reads the settings");
            first(Power::names("Settings", reads))
        }
        Kind::ProgramFirst | Kind::Program => first(Power::names("Programs", "runs")),
        Kind::ProgramBuilt => does("Programs", "runs a program it doesn't name"),
        Kind::Shell => {
            let runs = each("runs a shell command", "runs shell commands");
            does("Programs", runs)
        }
        Kind::FileWritten => does("Files", "writes files"),
        Kind::FileDeleted => does("Files", "deletes files"),
        Kind::PermissionChanged => does("Files", "changes who may use a file"),
        Kind::TextRun => does("Text run", "runs text as code"),
        Kind::HtmlUnescaped => does("HTML", "puts text in a page as HTML"),
        Kind::SafetyOffFirst | Kind::SafetyOff => {
            if places.iter().any(|seen| is_unsafe_code(kind, seen)) {
                first(Power::does("Unsafe", "has unsafe code"))
            } else {
                let off = each("turns off a safety check:", "turns off safety checks:");
                first(Power::names("Safety", off))
            }
        }
        Kind::WeakSecret => does("Weak secrets", "makes a secret others could guess"),
        Kind::SqlJoined => does("SQL", "joins SQL from pieces of text"),
        Kind::RouteAdded => names("Open to", "takes requests at"),
        Kind::Listens => does("Open to", "takes connections"),
        Kind::CookieSet => does("Open to", each("sets a cookie", "sets cookies")),
        Kind::Background => does("Background", "works in the background"),
        Kind::Timed => does("Background", "runs on a timer"),
        Kind::PublicRemoved => {
            let of = ["public name", "public names"];
            counts(Of("Public names", of), "removed")
        }
        // Said in a row of their own, by [`contract`].
        Kind::ContractDescribed | Kind::ContractPinned | Kind::ContractExported => {
            counts(Of(CONTRACT, ["file", "files"]), "changed")
        }
        Kind::DependencyAdded => counts(PACKAGES, "added"),
        Kind::DependencyRemoved => counts(PACKAGES, "removed"),
        Kind::DependencyMoved => counts(PACKAGES, "at a new version"),
        Kind::Copied => counts(COPIES, "copied word for word"),
        Kind::CopiedRenamed => counts(COPIES, "copied with new names"),
        Kind::Unused => {
            let of = ["piece of new code", "pieces of new code"];
            counts(Of("Unused", of), "that nothing uses")
        }
        Kind::Untested => {
            let of = ["new function", "new functions"];
            counts(Of("Untested", of), "no test calls directly")
        }
        Kind::ErrorDropped => counts(Of("Errors", ["error", "errors"]), "thrown away"),
        Kind::Crash => counts(Of("Crashes", ["place", "places"]), "that can crash"),
        Kind::Silenced => counts(WARNINGS, "silenced"),
        Kind::SilencedInTests => counts(WARNINGS, "silenced in tests"),
        Kind::Todo => counts(Of("Leftovers", ["TODO", "TODOs"]), ""),
        Kind::DebugPrint => counts(Of("Leftovers", ["debug print", "debug prints"]), ""),
        Kind::CommentedOut => {
            let of = ["piece of code", "pieces of code"];
            counts(Of("Leftovers", of), "commented out")
        }
        Kind::ChangedSilently => {
            let of = ["function others use", "functions others use"];
            counts(Of("Used", of), each("now differs", "now differ"))
        }
        Kind::DeclarationChanged => {
            let of = ["declaration", "declarations"];
            let removed = places.iter().any(|seen| is_removed(kind, seen));
            let says = if removed { "removed" } else { "changed" };
            counts(Of("Declarations", of), says)
        }
        Kind::Moved => {
            let of = ["piece of code", "pieces of code"];
            counts(Of("Moved", of), "moved between files")
        }
    }
}

/// Adds what of `sure` is listed `under` that, what's of the same thing in a
/// line.
fn plain(sure: &[overview::Fact], under: Under, out: &mut Vec<Fact>) {
    let facts = sure.iter().filter(|fact| !is_contract(fact.kind));
    let parts = facts.flat_map(|fact| {
        let all = fact.places.iter();
        let (apart, rest): (Vec<&Seen>, Vec<&Seen>) =
            all.partition(|seen| is_unsafe_code(fact.kind, seen) || is_removed(fact.kind, seen));
        let parts = [rest, apart].into_iter().filter(|part| !part.is_empty());
        parts.map(|places| (words(fact.kind, &places), places, fact.kind))
    });
    let mut told: Vec<(Words, Vec<&Seen>, Kind)> = parts
        .filter(|(words, ..)| match under {
            Under::Sure => matches!(words, Words::Counts(..)),
            Under::Powers => matches!(words, Words::Can(_)),
            Under::Look => true,
        })
        .collect();
    if under == Under::Powers {
        let first = |words: &Words| matches!(words, Words::Can(Power { first: true, .. }));
        told.sort_by_key(|(words, ..)| !first(words));
    }
    let mut last: Option<String> = None;
    let mut counted = None;
    for (words, places, kind) in told {
        let (what, bad) = match words {
            Words::Counts(Of(what, _), _, bad) => (what.to_owned(), bad),
            Words::Can(power) if power.first => (format!("{} first", power.what), power.bad),
            Words::Can(power) => (power.what.to_owned(), power.bad),
        };
        if last.as_ref() != Some(&what) {
            out.push(Fact {
                what: what.clone(),
                plain: true,
                under,
                ..Fact::default()
            });
            last = Some(what);
        }
        let Some(to) = out.last_mut() else { continue };
        to.named |= kind == Kind::Untested;
        to.breaks |= matches!(kind, Kind::ChangedSilently | Kind::DeclarationChanged);
        if !to.says.is_empty() {
            to.says.push(piece(", ", Role::Plain));
        }
        let (full, says) = match words {
            Words::Counts(of, says, _) => {
                let n = places.len();
                let Of(_, [one, many]) = of;
                let what = if n == 1 { one } else { many };
                let full = format!("{} {what} {says}", thousands(n));
                // What it counts is said once.
                let says = if counted.replace(of) == Some(of) {
                    format!("{} {says}", thousands(n))
                } else {
                    full.trim_end().to_owned()
                };
                (full, vec![says])
            }
            Words::Can(power) => {
                let says = power.says(&places);
                (says.concat(), says)
            }
        };
        if bad {
            to.bad = Some(match to.bad.take() {
                Some(before) => format!("{before}, {}", says.concat()),
                None => full,
            });
        }
        let role = if bad { Role::Warn } else { Role::Plain };
        to.says
            .extend(says.into_iter().map(|says| piece(says, role)));
        for seen in places {
            to.places.push(Place {
                path: seen.path.clone(),
                side: seen.side,
                lines: Some(seen.lines.clone()),
                note: None,
                was: None,
                gone: None,
            });
            let about = seen.about.as_deref().unwrap_or_default();
            to.about.push(escape(about.as_bytes()));
        }
    }
}

/// That files of a kind change, the ones at `paths`.
fn touched(what: Touch, paths: &[BString]) -> Fact {
    let (what, one) = match what {
        Touch::Dependencies => (DEPENDENCIES, "file"),
    };
    let goes = Goes::Part {
        name: what.to_owned(),
        paths: Arc::new(paths.iter().cloned().collect()),
    };
    Fact {
        what: what.to_owned(),
        says: vec![piece(plural(paths.len(), one), Role::Plain)],
        path: match paths {
            [path] => Some(escape(path)),
            _ => None,
        },
        places: (paths.iter())
            .map(|path| Place {
                path: path.clone(),
                side: Side::New,
                lines: None,
                note: None,
                was: None,
                gone: None,
            })
            .collect(),
        goes: Some(goes),
        ..Fact::default()
    }
}

/// The files of `sure` that pin a contract, in a row listed `under` that,
/// each at the line where it first changes.
fn contract(sure: &[overview::Fact], under: Under) -> Option<Fact> {
    let mut places: Vec<&Seen> = Vec::new();
    let all = sure.iter().filter(|fact| is_contract(fact.kind));
    for seen in all.flat_map(|fact| &fact.places) {
        if places.iter().all(|place| place.path != seen.path) {
            places.push(seen);
        }
    }
    let paths: Vec<BString> = places.iter().map(|seen| seen.path.clone()).collect();
    // Two are said by their folder and name.
    let short = |path: &BString| {
        let parts: Vec<&[u8]> = path.split(|&b| b == b'/').collect();
        match parts.len() {
            0..=2 => escape(path),
            n => format!("…/{}", escape(&parts[n - 2..].join(&b'/'))),
        }
    };
    let path = match &paths[..] {
        [] => return None,
        [one] => escape(one),
        [one, two] => format!("{}, {}", short(one), short(two)),
        _ => String::new(),
    };
    Some(Fact {
        what: CONTRACT.to_owned(),
        says: vec![piece(plural(paths.len(), "file"), Role::Plain)],
        path: Some(path).filter(|path| !path.is_empty()),
        places: (places.iter())
            .map(|seen| Place {
                path: seen.path.clone(),
                side: seen.side,
                lines: Some(seen.lines.clone()),
                note: None,
                was: None,
                gone: None,
            })
            .collect(),
        about: places.iter().map(|_| String::new()).collect(),
        goes: Some(Goes::Part {
            name: CONTRACT.to_owned(),
            paths: Arc::new(paths.into_iter().collect()),
        }),
        under,
        ..Fact::default()
    })
}

/// Each of `facts` in `width` columns, in a row where it fits.
pub(in crate::tui::overview::page) fn lines<'a>(
    facts: impl Iterator<Item = &'a Fact> + Clone,
    width: usize,
) -> impl Iterator<Item = Vec<Row>> {
    // What's plain is said in full.
    let named = facts.clone().filter(|fact| !fact.plain);
    let whats = named.map(|fact| fact.what.width()).max();
    let named = MARKED + whats.unwrap_or(0) + 2;
    facts.map(move |fact| {
        let at = if fact.plain { MARKED } else { named };
        let room = width.saturating_sub(at);
        let mut lines: Vec<Vec<Piece>> = vec![Vec::new()];
        let mut used = 0;
        for piece in &fact.says {
            let wide = piece.text.trim_end().width();
            if used > 0 && used + wide > room {
                lines.push(Vec::new());
                used = 0;
            }
            let text = fit_right(&piece.text, room - used);
            used += text.width();
            if let Some(line) = lines.last_mut() {
                line.push(Piece {
                    text,
                    ..piece.clone()
                });
            }
        }
        if let (Some(path), Some(line)) = (&fact.path, lines.last_mut()) {
            let path = fit_left(path, room.saturating_sub(used + 2));
            line.push(piece(format!("  {path}"), Role::Dim));
        }
        let mut rows: Vec<Row> = lines.into_iter().map(|line| row(at, line)).collect();
        if !fact.plain {
            rows[0].insert(0, (MARKED, bold(&*fact.what)));
        }
        rows
    })
}

/// [`lines`] under what they are, each with which fact it is, and then what
/// isn't known, what's in the files that are `unread` too. Over them is
/// what's said of a read that raised nothing.
pub(super) fn rows<'a>(
    (facts, unread): (impl Iterator<Item = (usize, &'a Fact)> + Clone, usize),
    said: &Said,
    width: usize,
) -> Vec<(Option<usize>, Vec<Row>)> {
    let one = |pieces: Vec<Piece>| (None, vec![row(MARKED, pieces)]);
    let mut out = Vec::new();
    for (text, role) in &said.raised_none {
        let lines = cut(text, width.saturating_sub(MARKED), 2).into_iter();
        out.extend(lines.map(|line| one(vec![piece(line, *role)])));
    }
    out.extend((!said.raised_none.is_empty()).then(|| one(Vec::new())));
    let lines = lines(facts.clone().map(|(_, fact)| fact), width);
    let mut last = None;
    for (lines, (i, fact)) in lines.zip(facts) {
        if last != Some(fact.under) {
            out.extend(last.map(|_| one(Vec::new())));
            out.push(one(vec![strong(fact.under.title(), Role::Dim)]));
            last = Some(fact.under);
        }
        out.push((Some(i), lines));
    }
    out.extend(last.map(|_| one(Vec::new())));
    out.push(one(vec![strong("NOT KNOWN", Role::Dim)]));
    let files = format!("what's in {} dffy couldn't read", plural(unread, "file"));
    let asked = said.asked.0.is_empty();
    let asked = asked.then(|| "whether it's what you asked for".to_owned());
    let unknown = match (&said.works, asked) {
        (None, Some(_)) => vec![UNKNOWN.to_owned()],
        (None, None) => vec!["whether it works".to_owned()],
        (Some(how), asked) => {
            let works = format!("whether it works: {how}");
            std::iter::once(works).chain(asked).collect()
        }
    };
    let unknown = unknown.into_iter().chain((unread > 0).then_some(files));
    let lines = unknown.flat_map(|text| cut(&text, width.saturating_sub(MARKED), 2));
    out.extend(lines.map(|line| one(vec![piece(line, Role::Plain)])));
    out
}
