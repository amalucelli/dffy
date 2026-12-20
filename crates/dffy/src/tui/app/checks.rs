//! Having the change shown checked: the key, the list to pick what to check
//! it for, the run that does and what the overview's page says of it. A
//! check costs, so only `enter` in the list starts one. It's read only: the
//! agent reads the change and dffy its answer. One that has to run things is
//! the user's own agent's, in a session or a new tab, where they picked that
//! in the list and the change is checked out.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use dffy_core::bstr::ByteSlice as _;
use dffy_core::overview;

use super::deciding::text_of;
use super::groups::RunWork;
use super::listeners::NOTHING_SENT;
use super::{Action, App, Handed, Handoff, To};
use crate::columns::Columns as _;
use crate::config;
use crate::keys::{Action as Act, Chord};
use crate::plugin::agent::{self, Heard, Place, Said};
use crate::render::escape;
use crate::review::finding::Check;
use crate::review::groups::Subject;
use crate::review::groups::decisions::{Kind, State as Decided};
use crate::review::groups::findings::checks::{
    Checked, Checking, EVERYTHING, From, Part, Ran, Taken, Wanted, choices,
};
use crate::review::groups::findings::{Since, request};
use crate::review::groups::request::Prepared;
use crate::review::model::text::{age, now, one_line};
use crate::review::session::{Effect, plural};
use crate::term::{Grid, Input, Key, Mods};
use crate::theme::{Role, Style, Theme};
use crate::tui::help;
use crate::tui::overview::Asked;
use crate::tui::overview::page::board::CheckRow;
use crate::tui::overview::page::board::walk::Going;
use crate::tui::textbox::TextBox;
use crate::tui::tree::{LensOf, fit_right};

/// What's known of checking changes.
#[derive(Default)]
pub(super) struct Checks {
    running: Checking,
    /// What was checked of the diff it's kept by.
    kept: Option<(Subject, Arc<Checked>)>,
    /// The check handed to a session or a new agent, whose findings haven't
    /// come yet.
    handed: Option<HandedOver>,
    /// `review-with`, with what the user kept from the list since.
    review_with: Vec<String>,
    /// What the list had selected last.
    last: Option<String>,
    pub(super) picker: Option<Picker>,
}

struct HandedOver {
    subject: Subject,
    what: String,
    /// Whom it reached, once it did.
    to: Option<String>,
    since: Instant,
    /// When the last check kept then was made.
    before: Option<String>,
}

/// The list to pick what to check from.
pub(super) struct Picker {
    rows: Vec<Wanted>,
    cursor: usize,
    scroll: usize,
    /// What to check this once, as the user types it, after the rows.
    typed: TextBox,
    /// The part selected on the page, and whether only that is checked: one
    /// is selected as the page opens, so it's for the user to say.
    part: Option<Part>,
    only_part: bool,
    /// What's left to read of each that was checked before.
    again: Vec<Since>,
    /// What each of those took.
    took: Vec<(String, Duration)>,
    /// Who checks it here, if anyone can.
    by: Option<String>,
    files: usize,
    /// The session, or a new tab, that can do it instead: whose that is, or
    /// why none can.
    session: Result<String, String>,
    /// The first cell and the size of the rows as last drawn, for taps.
    shown: Option<[(usize, usize); 2]>,
}

impl Checks {
    pub(super) fn new(review_with: Vec<String>) -> Self {
        Self {
            review_with,
            ..Self::default()
        }
    }
}

impl App {
    /// What was checked of the diff shown, once that's known.
    pub(super) fn checked(&self) -> Option<&Arc<Checked>> {
        let (subject, checked) = self.checks.kept.as_ref()?;
        self.grouping.shows(subject).then_some(checked)
    }

    /// `C` on the overview's page: the list to pick what to check from.
    pub(super) fn check_change(&mut self) {
        self.dirty = true;
        if !self.overview_shown() {
            return self.message("that's on the overview");
        }
        if let Some(words) = self.check_going().map(|going| going.words) {
            let stops = self.stops_it();
            let stops = stops.map_or_else(String::new, |stops| format!(" · {stops}"));
            return self.message(format!("{words}{stops}"));
        }
        if self.overview.as_ref().is_some_and(|o| o.lists_pieces()) {
            return self.message("that's on a piece's page: enter opens the one selected");
        }
        if self.listing_diff() {
            return self.message("still listing the changes");
        }
        if self.unlisted || self.versions.is_some() || self.diff_shown().changes.is_empty() {
            return self.message("there's no change here to check");
        }
        if self.comments.is_none() {
            return self.message("there's no comments file to put what's found in");
        }
        self.agent_found = self.agent_found || (self.find_agent)();
        if !self.agent_found && !self.listeners.any {
            let missing = agent::missing();
            return self.message(format!("no agent can check it: {missing}"));
        }
        self.list_agents();
        let part = self.part_to_check();
        let checked = self.checked().cloned().unwrap_or_default();
        let again = self.since().iter().filter(|of| of.part.is_none());
        let again = again.cloned().collect();
        let took = checked.runs.iter();
        let took = took.filter_map(|ran| Some((ran.what.clone(), ran.took?.time)));
        let last = checked.telling().last().map(|ran| ran.what.clone());
        let rows = choices(&self.checks.review_with);
        let suggests = self.suggested().map(|(what, _)| what);
        let picked = suggests.or_else(|| self.checks.last.clone()).or(last);
        let cursor = picked.and_then(|name| rows.iter().position(|of| of.name == name));
        let by = escape(self.agent_name().as_bytes());
        self.checks.picker = Some(Picker {
            rows,
            cursor: cursor.unwrap_or(0),
            scroll: 0,
            typed: TextBox::new(""),
            files: self.diff_shown().changes.len(),
            part,
            only_part: false,
            again,
            took: took.collect(),
            by: self.agent_found.then_some(by),
            session: match self.cant_fix() {
                Some(why) => Err(why),
                None => Ok(self.hands_to().unwrap_or_else(|| {
                    let agent = escape(self.agent_name().as_bytes());
                    format!("{agent} in a new tab")
                })),
            },
            shown: None,
        });
        self.comes_up();
    }

    /// The part of the walkthrough selected on the page, or what none
    /// covers, with its files.
    fn part_to_check(&mut self) -> Option<Part> {
        let part = self.overview.as_mut()?.page().part_selected()?;
        let files = self.tree.files_of(&part);
        let listed = self.doc.document.files();
        let paths = files.into_iter().filter_map(|file| listed.get(file));
        let paths: Vec<String> = paths
            .map(|entry| entry.change().path.to_str_lossy().into_owned())
            .collect();
        (!paths.is_empty()).then(|| Part {
            title: Some(match part {
                LensOf::Page(title) => title,
                LensOf::Rest => "what no part covers".to_owned(),
            }),
            paths,
        })
    }

    /// What the checks of the change shown don't tell of.
    fn since(&self) -> &[Since] {
        let settled = self.overview.as_ref().and_then(|o| o.settled.as_ref());
        settled.map_or(&[], |settled| &settled.since)
    }

    /// How many files changed since the checks that the page tells of, and
    /// how many those didn't read.
    fn unchecked(&self, checked: &Checked) -> [usize; 2] {
        let telling = checked.telling();
        let is = |of: &&Since| {
            let mut telling = telling.iter();
            telling.any(|ran| ran.what == of.what && ran.part == of.part)
        };
        let since: Vec<&Since> = self.since().iter().filter(is).collect();
        let changed = since.iter().flat_map(|of| &of.changed);
        let unread = since.iter().flat_map(|of| &of.unread);
        [
            changed.collect::<HashSet<_>>().len(),
            unread.collect::<HashSet<_>>().len(),
        ]
    }

    /// Input while the list is open.
    pub(super) fn checks_input(&mut self, input: &Input) -> Option<Action> {
        self.dirty = true;
        let picker = self.checks.picker.as_mut()?;
        let last = picker.rows.len();
        let types = picker.cursor == last;
        match *input {
            Input::Key(Key::Char('c'), mods) if mods.contains(Mods::CTRL) => {
                return Some(Action::Quit);
            }
            Input::Key(Key::Esc, _) => {
                self.checks.picker = None;
                self.message(NOTHING_SENT);
            }
            Input::Key(Key::Enter, _) => self.pick_check(false),
            Input::Key(Key::Tab, _) if types => self.keep_check(),
            Input::Key(Key::Up, _) => picker.cursor = picker.cursor.saturating_sub(1),
            Input::Key(Key::Down, _) => picker.cursor = (picker.cursor + 1).min(last),
            Input::Key(Key::Char('s'), Mods::CTRL) => self.pick_check(true),
            Input::Key(Key::Char('p'), Mods::CTRL) => picker.only_part ^= picker.part.is_some(),
            Input::Key(key, mods) if types => picker.typed.key(key, mods),
            Input::Paste(ref text) if types => picker.typed.paste(text),
            Input::Key(Key::Char('q'), _) => {
                self.checks.picker = None;
                self.message(NOTHING_SENT);
            }
            Input::Key(Key::Char('s'), _) => self.pick_check(true),
            Input::Key(Key::Char('p'), _) => picker.only_part ^= picker.part.is_some(),
            Input::Key(Key::Char('k'), _) => picker.cursor = picker.cursor.saturating_sub(1),
            Input::Key(Key::Char('j'), _) => picker.cursor = (picker.cursor + 1).min(last),
            Input::Scroll { delta, .. } => {
                let to = picker.cursor.saturating_add_signed(isize::from(delta));
                picker.cursor = to.min(last);
            }
            Input::Click { x, y } => {
                let row = picker.row_at((usize::from(x), usize::from(y)))?;
                if std::mem::replace(&mut picker.cursor, row) == row && row != last {
                    self.pick_check(false);
                }
            }
            _ => {}
        }
        None
    }

    /// Keeps what's typed as a line of `review-with`, in the list and in the
    /// config file.
    fn keep_check(&mut self) {
        let Some(picker) = &mut self.checks.picker else {
            return;
        };
        let line = one_line(picker.typed.text().trim());
        let Some(wanted) = Wanted::said(&line) else {
            return self.message("type what to check first");
        };
        if let Err(why) = config::append("review-with", &line) {
            return self.message(format!("not kept: {why}"));
        }
        picker.typed = TextBox::new("");
        self.checks.review_with.push(line);
        picker.rows = choices(&self.checks.review_with);
        let at = picker.rows.iter().position(|of| of.name == wanted.name);
        picker.cursor = at.unwrap_or(0);
        self.message("kept in your config as review-with · enter checks it");
    }

    /// Has what's selected checked: here, read only, or `handed` over to
    /// where it can run things.
    fn pick_check(&mut self, handed: bool) {
        let Some(picker) = &self.checks.picker else {
            return;
        };
        let wanted = match picker.rows.get(picker.cursor) {
            Some(row) => Some(row.clone()),
            None => Wanted::said(picker.typed.text()),
        };
        let Some(wanted) = wanted else {
            return self.message("type what to check it for");
        };
        if let (true, Err(why)) = (handed, &picker.session) {
            let why = why.clone();
            return self.message(why);
        }
        if !handed && !self.agent_on_path() {
            return;
        }
        let Some(picker) = self.checks.picker.take() else {
            return;
        };
        // Once it was checked, what hasn't changed since is as it was then.
        let mut again = picker.again.into_iter();
        let again = again.find(|of| of.what == wanted.name).map(|of| {
            let mut paths = [of.changed, of.unread].concat();
            paths.sort();
            Part { title: None, paths }
        });
        let wanted = Wanted {
            part: if picker.only_part { picker.part } else { again },
            piece: self.piece_files().is_some(),
            ..wanted
        };
        self.checks.last = Some(wanted.name.clone());
        if handed {
            self.hand_check(&wanted);
        } else {
            self.run_work.push(RunWork::Check(Box::new(wanted)));
        }
    }

    /// Starts the run that checks `wanted` of `subject`, the diff shown.
    pub(crate) fn start_check(&mut self, subject: Subject, wanted: Wanted) {
        let Some(comments) = &self.comments else {
            return;
        };
        let (mut asked, from) = self.asked_for_review();
        let left = self.left_to_do(&wanted);
        if !left.is_empty() {
            let after = asked.unwrap_or_default();
            let says = "What an earlier review of the change found still to do of it:";
            asked = Some(format!("{says}\n- {}\n\n{after}", left.join("\n- ")));
        }
        let at = (
            comments.file().to_owned(),
            comments.others_branch().map(str::to_owned),
        );
        let description = comments.description().map(str::to_owned);
        let mut diff = self.diff_shown();
        if let Some(part) = &wanted.part {
            let is = |path: &str| part.paths.iter().any(|of| of == path);
            (diff.changes).retain(|change| is(&change.path.to_str_lossy()));
        }
        if diff.changes.is_empty() {
            return self.message("the files to check aren't in the change any more");
        }
        let id = self.asking.next_id();
        let (checks, _) = self.evidence();
        let running = &mut self.checks.running;
        let reading = running.start(id, (subject, wanted), at, (description, from));
        let reading = Box::new(reading.with(checks, asked, None));
        let diff = Box::new(diff);
        self.run_work.push(RunWork::Read { id, reading, diff });
        self.dirty = true;
    }

    /// What the check before `wanted`, where that's of what changed since,
    /// found still to do of what was asked for, a line each.
    fn left_to_do(&self, wanted: &Wanted) -> Vec<String> {
        let earlier = self.checked().filter(|_| wanted.is_again());
        let asked = earlier.and_then(|checked| checked.asked.as_ref());
        asked.map_or_else(Vec::new, |asked| asked.left().map(one_line).collect())
    }

    /// What the change was asked to do, for a reviewer: what whoever wrote
    /// the walkthrough says was asked, then what the user wrote and asked.
    /// And where most of that is from, or what stands in for it.
    fn asked_for_review(&self) -> (Option<String>, From) {
        let walk = self.grouping.walkthrough();
        let listed = walk.filter(|walk| !walk.asked.is_empty()).map(|walk| {
            let each = walk.asked.iter().map(|of| format!("- {of}\n"));
            let agent = one_line(&walk.agent);
            format!(
                "As {agent}, who explained the change, says they were asked:\n{}",
                each.collect::<String>()
            )
        });
        let (_, prompts) = self.evidence();
        let from = if listed.is_some() && prompts.is_none() {
            From::Walkthrough
        } else if prompts.is_some() {
            From::Prompts
        } else if self
            .comments
            .as_ref()
            .is_some_and(|c| c.description().is_some())
        {
            From::Description
        } else {
            From::Commits
        };
        let all: Vec<String> = listed.into_iter().chain(prompts).collect();
        ((!all.is_empty()).then(|| all.join("\n")), from)
    }

    /// Hands a check of `wanted` to the session that listens, or a new
    /// agent.
    fn hand_check(&mut self, wanted: &Wanted) {
        let (Some(comments), Some(of)) = (&self.comments, self.walking()) else {
            return self.message("there's no change here to check");
        };
        let Some(subject) = self
            .checks
            .kept
            .as_ref()
            .map(|(subject, _)| subject.clone())
        else {
            return self.message("still reading what was checked before: press it again");
        };
        let file = comments.file().to_owned();
        let mut words = vec!["dffy".to_owned()];
        if comments.others_branch().is_none() {
            let file = std::path::absolute(&file).unwrap_or_else(|_| file.clone());
            words.extend(["--comments".to_owned(), file.display().to_string()]);
        }
        words.extend(["findings", "apply", "--checked"].map(str::to_owned));
        words.push(wanted.name.clone());
        let title = wanted.part.as_ref().and_then(|part| part.title.clone());
        words.extend(
            title
                .into_iter()
                .flat_map(|title| ["--part".to_owned(), title]),
        );
        words.extend(["--change".to_owned(), subject.name().to_owned()]);
        words.extend(["--as".to_owned(), "<your name>".to_owned()]);
        words.extend(of.flags(self.checkpoint.map(|last| last.number)));
        words.extend(of.to_compare());
        // The command compares the whole change, so a piece is told by its
        // files too, and so is what a viewer shows that was given paths.
        let files = if let Some(part) = &wanted.part {
            part.paths.clone()
        } else if let Some(files) = self.piece_files() {
            let mut files: Vec<String> = files.iter().map(ToString::to_string).collect();
            files.sort();
            files
        } else if subject.is_of_paths() {
            let changes = self.diff_shown().changes;
            let paths = changes.iter().map(|change| change.path.to_string());
            paths.collect()
        } else {
            Vec::new()
        };
        let some = !files.is_empty();
        if some {
            words.push("--".to_owned());
            words.extend(files);
        }
        let quoted = words.iter().map(|word| match word.as_str() {
            "<your name>" => word.clone(),
            word => {
                let quoted = crate::terminal::quote(word.as_bytes());
                String::from_utf8_lossy(&quoted).into_owned()
            }
        });
        let command = quoted.collect::<Vec<_>>().join(" ");
        let line = request::handed(wanted, (some, &self.left_to_do(wanted)), &command);
        let before = self.checked().and_then(|checked| checked.last());
        self.checks.handed = Some(HandedOver {
            subject,
            what: wanted.name.clone(),
            to: None,
            since: Instant::now(),
            before: before.map(|last| last.at.clone()),
        });
        self.handoff = Some(Handoff {
            what: Handed::Check(line),
            file,
            checkout: self.checkout(),
            to: To::Anyone,
            // It changes nothing, and one taken now would be what a diff
            // since the last compares with.
            checkpointed: true,
        });
        self.dirty = true;
    }

    /// The check handed over reached this one, or with `None` nobody.
    pub(super) fn check_reached(&mut self, to: Option<&str>) {
        match (to, &mut self.checks.handed) {
            (Some(to), Some(handed)) => {
                handed.to.get_or_insert_with(|| escape(to.as_bytes()));
            }
            (None, handed) => {
                handed.take_if(|handed| handed.to.is_none());
            }
            (Some(_), None) => {}
        }
        self.dirty |= self.overview_shown();
    }

    /// Whether ask `id` is a check's.
    pub(super) fn checks_ask(&self, id: u64) -> bool {
        self.checks.running.runs(id)
    }

    /// Run `id` read the diff to check, or couldn't.
    pub(super) fn check_prepared(&mut self, id: u64, prepared: Result<Prepared, String>) {
        let effects = self.checks.running.ask(id, prepared);
        self.ask_checkers();
        self.review_effects(effects);
    }

    fn ask_checkers(&mut self) {
        for ask in self.checks.running.take_asks() {
            self.agent_asks.push((ask.id, ask.request, ask.cwd));
            let place = (ask.copy.map(Place::from)).or_else(|| ask.beside.map(Place::Beside));
            self.agent_places.extend(place.map(|place| (ask.id, place)));
        }
    }

    pub(super) fn checker_heard(&mut self, id: u64, heard: &Heard) {
        let used = match heard {
            Heard::Used(used) => Some(*used),
            Heard::OutOfTurns => return self.checks.running.out_of_turns(id),
            Heard::Said(_) | Heard::Read(_) => None,
        };
        self.checks.running.heard(id, used);
    }

    pub(super) fn checker_said(&mut self, id: u64, said: Said) {
        let (taking, effects) = self.checks.running.said(id, said);
        self.ask_checkers();
        if let Some(taking) = taking {
            let taking = Box::new(taking);
            self.run_work.push(RunWork::TakeCheck { id, taking });
        }
        self.review_effects(effects);
    }

    /// What run `id` found was written, or couldn't be: the page has it from
    /// the files.
    pub(super) fn check_taken(&mut self, id: u64, taken: Result<Taken, String>) {
        let effects = self.checks.running.taken(id, taken);
        self.reload_comments(crate::review::model::reload::Check::Stat);
        self.read_checked();
        self.review_effects(effects);
    }

    /// Has the loop read what's kept of which checks were made.
    pub(super) fn read_checked(&mut self) {
        if self.overview.is_some() {
            self.run_work.push(RunWork::Checked);
        }
    }

    /// What's kept of the checks of `subject`.
    pub(super) fn checked_read(&mut self, subject: Subject, kept: Result<Checked, String>) {
        let kept = match kept {
            Ok(kept) => kept,
            Err(why) => return self.message(why),
        };
        let last = kept.last();
        let came = self.checks.handed.take_if(|handed| {
            let new = last.is_some_and(|last| handed.before.as_ref() != Some(&last.at));
            handed.subject == subject && new
        });
        if let (Some(_), Some(last)) = (came, last) {
            let by = one_line(&last.by);
            self.message(format!("{by} checked for {}", one_line(&last.what)));
        }
        self.checks.kept = Some((subject, Arc::new(kept)));
        self.dirty |= self.overview_shown();
    }

    /// Whether a check is being made here, or of what shows where it was
    /// handed to.
    pub(super) fn is_checking(&self) -> bool {
        self.checks.running.busy() || self.handed_here().is_some()
    }

    /// The check that was handed over, while its change shows, or the list
    /// with that.
    fn handed_here(&self) -> Option<&HandedOver> {
        let list = self.overview.as_ref().filter(|of| of.lists_pieces());
        let mut listed = list.iter().filter_map(|of| of.pieces.as_deref()).flatten();
        (self.checks.handed.as_ref()).filter(|handed| {
            self.grouping.shows(&handed.subject)
                || listed.any(|made| made.subject == handed.subject)
        })
    }

    /// Whether an agent checks the change here, whose words are paid for.
    pub(super) fn check_asks(&self) -> bool {
        self.checks.running.is_asking()
    }

    /// Stops the check, or the wait for one that was handed over.
    pub(super) fn stop_check(&mut self) -> Vec<Effect> {
        if self.checks.running.busy() {
            return self.checks.running.stop();
        }
        let Some(handed) = self.checks.handed.take() else {
            return Vec::new();
        };
        let words = match handed.to {
            Some(to) => format!("stopped waiting for {to}, which may still find something"),
            None => NOTHING_SENT.to_owned(),
        };
        vec![Effect::Say(words), Effect::Redraw]
    }

    /// How far the check is that goes, in full and short.
    fn check_going(&self) -> Option<Going> {
        let stops = self.stops_it().map(|stops| {
            let (key, does) = stops.split_once(' ').unwrap_or((&stops, ""));
            (key.to_owned(), does.to_owned())
        });
        let (words, since, step) = if let Some(going) = self.checks.running.going() {
            let agent = going.agent.or_else(|| self.asking.default_agent());
            let agent = escape(agent.unwrap_or("an agent").as_bytes());
            let what = what_for(&going.wanted.name, going.wanted.part.as_ref());
            let of = if self.grouping.shows(going.subject) {
                ""
            } else {
                " of another change"
            };
            let quiet = going.heard.elapsed().as_secs();
            let step = match quiet {
                60.. => Some(format!("nothing heard for {}m", quiet / 60)),
                _ => going.step.map(|step| escape(step.as_bytes())),
            };
            (
                format!("{agent} is checking it{of} for {what}"),
                going.started,
                step,
            )
        } else {
            let handed = self.handed_here()?;
            let what = one_line(&handed.what);
            let words = match &handed.to {
                Some(to) => format!("{to} is checking it for {what}"),
                None => format!("about to be checked for {what}"),
            };
            (words, handed.since, None)
        };
        let time = text_of(since.elapsed());
        let step = step.map_or_else(String::new, |step| format!("{step} · "));
        Some(Going {
            short: format!("{words} · {time}"),
            words: format!("{words} · {step}{time}"),
            stops,
        })
    }

    /// Who checks `subject`, shown or not, and for how long: `claude is
    /// checking it` and `2m 17s`.
    pub(super) fn checks_of(&self, subject: &Subject) -> Option<(String, String)> {
        let going = self.checks.running.going();
        let (who, since) = if let Some(going) = going.filter(|going| going.subject == subject) {
            let agent = going.agent.or_else(|| self.asking.default_agent());
            (
                escape(agent.unwrap_or("an agent").as_bytes()),
                going.started,
            )
        } else {
            let handed = self.checks.handed.as_ref()?;
            let handed = Some(handed).filter(|handed| handed.subject == *subject)?;
            (handed.to.clone()?, handed.since)
        };
        Some((format!("{who} is checking it"), text_of(since.elapsed())))
    }

    /// What the page says of checking the change shown.
    pub(super) fn check_row(&self) -> Option<CheckRow> {
        let overview = self.overview.as_ref()?;
        if overview.lists_pieces() || !overview.kept {
            return None;
        }
        if let Some(going) = self.check_going() {
            return Some(CheckRow {
                going: Some(going),
                ..CheckRow::default()
            });
        }
        let checked = self.checked()?;
        let key = self.keys.overview_chords(Act::CheckChange).next();
        let key = key.map(Chord::name);
        let able = self.agent_found || self.listeners.any;
        let mut notes = Vec::new();
        let failed =
            (self.grouping.shown_subject()).and_then(|subject| self.checks.running.failed(subject));
        if let Some(why) = failed {
            notes.push((escape(why.as_bytes()), Role::Warn));
        }
        let agent = escape(self.agent_name().as_bytes());
        let mut does = format!("has {agent} check it for problems");
        let mut key = key.filter(|_| able);
        if let Some(words) = self.checked_for(checked) {
            notes.push((words, Role::Dim));
            let left_out = checked.left_out();
            notes.extend(left_out.map(|what| (format!("{what} left out"), Role::Dim)));
            if let (None, Some(Asked::Nothing(why))) = (&checked.asked, self.page_asked()) {
                notes.push((why, Role::Dim));
            }
            let [changed, unread] = self.unchecked(checked);
            let since = [(changed, "changed since"), (unread, "not checked")];
            let since = since.into_iter().filter(|(n, _)| *n > 0);
            let since: Vec<String> = since
                .map(|(n, what)| format!("{} {what}", plural(n, "file")))
                .collect();
            if since.is_empty() {
                key = key.filter(|_| failed.is_some());
            } else {
                notes.push((since.join(" · "), Role::Warn));
                let all = if unread > 0 {
                    "checks the rest"
                } else {
                    "checks what changed"
                };
                all.clone_into(&mut does);
            }
        }
        let suggested = self.suggested().filter(|_| key.is_some());
        let leaves = suggested.as_ref().and_then(|_| {
            let mut leaves = self.keys.overview_chords(Act::AcceptDecision);
            leaves.next().map(Chord::name)
        });
        if let Some((what, why)) = suggested {
            // With room for the key that turns it down.
            if checked.last().is_none() {
                does = format!("has {agent} check it");
            }
            notes.push((format!("{why} · check: {what}"), Role::Hint));
        }
        (key.is_some() || !notes.is_empty()).then_some(CheckRow {
            going: None,
            key,
            does,
            notes,
            leaves,
        })
    }

    /// `checked for everything by claude, 5m ago · 3 open`, when it was.
    fn checked_for(&self, checked: &Checked) -> Option<String> {
        let telling = checked.telling();
        let last = telling.last()?;
        let each = telling.iter().map(|ran| {
            let part = ran.part.as_ref();
            let part = part.map(|title| format!(" in \"{}\"", one_line(title)));
            format!("{}{}", one_line(&ran.what), part.unwrap_or_default())
        });
        let each: Vec<String> = each.collect();
        let rest = if checked.whole(EVERYTHING).is_some() {
            ""
        } else {
            ", not for the rest"
        };
        let what = format!("{}{rest}", each.join(", "));
        let sheet = self.overview.as_ref()?.sheet.as_ref();
        let open = sheet.map_or(0, |sheet| {
            let open = sheet.decisions.iter().filter(|of| match of.kind {
                Kind::Decision => false,
                Kind::Found(_) => of.state == Decided::Open || of.is_left(),
                Kind::Asked(_) => of.is_left(),
            });
            open.count()
        });
        let open = match open {
            0 => "nothing open".to_owned(),
            n => format!("{n} open"),
        };
        let (by, when) = (one_line(&last.by), age(&last.at, now()));
        let words = format!("checked for {what} · {open} · by {by}, {when}");
        Some(escape(words.as_bytes()))
    }

    /// What dffy suggests to check the change for, and why, unless the user
    /// turned that down for all of these reasons or it was checked for that.
    pub(super) fn suggested(&self) -> Option<(String, String)> {
        let (check, why) = self.overview.as_ref()?.suggests()?;
        let checked = self.checked()?;
        let name = match check {
            overview::Check::Unsafe => Check::Unsafe.name(),
            overview::Check::Untested => Check::Untested.name(),
            overview::Check::Simpler => Check::Simpler.name(),
            overview::Check::Everything => EVERYTHING,
        };
        let had = |ran: &Ran| ran.part.is_none() && [name, EVERYTHING].contains(&&*ran.what);
        if checked.runs.iter().any(had) {
            return None;
        }
        let words: Vec<&str> = why.iter().map(|&why| because(why)).collect();
        let down = checked.turned_down.as_deref().unwrap_or_default();
        let down: Vec<&str> = down.split(", ").collect();
        let new = words.iter().any(|why| !down.contains(why));
        new.then(|| (name.to_owned(), words.join(", ")))
    }

    /// `a` on the row that suggests a check: not for this change, until
    /// there's another reason.
    pub(super) fn turn_down_check(&mut self) -> bool {
        let Some((_, why)) = self.suggested() else {
            return false;
        };
        let Some((subject, checked)) = &mut self.checks.kept else {
            return false;
        };
        Arc::make_mut(checked).turned_down = Some(why.clone());
        self.run_work.push(RunWork::TurnDown {
            subject: subject.clone(),
            why,
        });
        self.message("not suggested again for this change, unless something else comes up");
        true
    }
}

fn because(why: overview::Cause) -> &'static str {
    use overview::Cause;
    match why {
        Cause::Migration => "it changes the database",
        Cause::Permission => "it changes who may use a file",
        Cause::Host => "new host it talks to",
        Cause::Credentials => "a file with credentials",
        Cause::Dependency => "new dependency",
        Cause::Tests => "tests removed or weakened",
        Cause::Untested => "no test calls some of it",
        Cause::Copied => "code copied word for word",
        Cause::Unused => "new code that nothing uses",
        Cause::Large => "more than one agent reads at once",
    }
}

/// `unsafe in "Paying back"`, or `unsafe, in the 2 files left`.
fn what_for(name: &str, part: Option<&Part>) -> String {
    let name = one_line(name);
    let what = match part {
        None => name,
        Some(Part {
            title: Some(title), ..
        }) => format!("{name} in \"{}\"", one_line(title)),
        Some(Part { title: None, paths }) => {
            format!("{name}, in the {} left", plural(paths.len(), "file"))
        }
    };
    escape(what.as_bytes())
}

impl Picker {
    /// The row at screen cell `(x, y)`.
    fn row_at(&self, (x, y): (usize, usize)) -> Option<usize> {
        let [(x0, y0), (width, height)] = self.shown?;
        let row = y.checked_sub(y0).filter(|row| *row < height)?;
        (x0..x0 + width)
            .contains(&x)
            .then_some(self.scroll + row)
            .filter(|row| *row <= self.rows.len())
    }

    /// The part's name, escaped, where only that is checked.
    fn part_title(&self) -> Option<String> {
        let part = self.part.as_ref().filter(|_| self.only_part)?;
        Some(escape(one_line(part.title.as_deref()?).as_bytes()))
    }

    /// What `enter` has `by` check, in `room` columns: of how much and for
    /// what always, then what that does, and how long it takes last.
    fn enters(&self, by: &str, room: usize) -> String {
        let typed = || Wanted::said(self.typed.text()).map(|of| of.name);
        let name = self.rows.get(self.cursor).map(|of| of.name.clone());
        let name = name.or_else(typed).unwrap_or_default();
        let again = self.again.iter().find(|of| of.what == name);
        let (files, part) = match (&self.part, again) {
            (Some(part), _) if self.only_part => {
                (plural(part.paths.len(), "file"), self.part_title())
            }
            (_, Some(of)) => {
                let is = match (&of.changed[..], &of.unread[..]) {
                    (_, []) => "changed file",
                    ([], _) => "unchecked file",
                    _ => "changed or unchecked file",
                };
                (plural(of.changed.len() + of.unread.len(), is), None)
            }
            _ => (plural(self.files, "file"), None),
        };
        let name = match &*name {
            "" => "what you type".to_owned(),
            name => escape(name.as_bytes()),
        };
        let took = self.took.iter().rfind(|(what, _)| *what == name);
        let time = took.map_or_else(
            || "a few minutes".to_owned(),
            |(_, took)| format!("last time {}", text_of(*took)),
        );
        let head = format!("enter  checks {files}");
        let name = fit_right(&name, room.saturating_sub(head.width() + " for ".len()));
        let left = room.saturating_sub(head.width() + " for ".len() + name.width());
        // The box's title has all of it.
        let part = part.map(|title| fit_right(&title, left.saturating_sub(" of \"\"".len())));
        let part = part.filter(|title| title.width() > 4);
        let part = part.map_or_else(String::new, |title| format!(" of \"{title}\""));
        let says = format!("{head}{part} for {name}");
        [
            format!("{says}: {by} reads it, changes nothing · {time}"),
            format!("{says}: {by} reads it, changes nothing"),
            format!("{says}: {by} only reads it"),
        ]
        .into_iter()
        .find(|line| line.width() <= room)
        .unwrap_or(says)
    }

    /// What's said under the rows, in `room` columns: what `enter` does, and
    /// the other way.
    fn foot(&self, room: usize) -> Vec<(String, Role)> {
        let types = self.cursor == self.rows.len();
        let enters = self.by.as_ref().map(|by| self.enters(by, room));
        let mut out: Vec<(String, Role)> =
            enters.map(|says| (says, Role::Plain)).into_iter().collect();
        let key = |of: char| format!("{}{of}", if types { "ctrl+" } else { "" });
        if let Some(part) = &self.part {
            let title = part.title.as_deref().unwrap_or_default();
            let does = if self.only_part {
                "all of the change instead".to_owned()
            } else {
                format!("only \"{}\"", escape(one_line(title).as_bytes()))
            };
            out.push((format!("{}  {does}", key('p')), Role::Plain));
        }
        out.push(match &self.session {
            Ok(who) => (
                format!("{}  {who} does it instead, and can run things", key('s')),
                Role::Plain,
            ),
            Err(why) => (format!("to have it run things: {why}"), Role::Dim),
        });
        let keeps = if types {
            "tab keeps it in this list · "
        } else {
            ""
        };
        out.push((format!("{keeps}esc sends nothing"), Role::Dim));
        out
    }

    pub(super) fn draw(&mut self, grid: &mut Grid, theme: &Theme) {
        let (gw, gh) = (grid.width(), grid.height());
        if gw < 20 || gh < 8 {
            return;
        }
        let full = gw < help::FULL_SCREEN_BELOW;
        let width = if full { gw } else { 100.min(gw - 4) };
        let foot = self.foot(width - 5);
        let rows = self.rows.len() + 1;
        let most = if full { gh } else { gh - 2 };
        let height = (rows + foot.len() + 3).min(most);
        let (x0, y0) = ((gw - width) / 2, (gh - height) / 2);
        let title = self.part_title().map_or_else(
            || " check the change for ".to_owned(),
            |title| {
                let title = fit_right(&title, width.saturating_sub(16));
                format!(" check only \"{title}\" for ")
            },
        );
        help::frame(grid, (x0, y0, width, height), &title, theme);
        let shown = (height - 3).saturating_sub(foot.len()).max(1);
        self.shown = Some([(x0 + 1, y0 + 1), (width - 2, shown)]);
        self.scroll = self
            .scroll
            .clamp((self.cursor + 1).saturating_sub(shown), self.cursor);
        let (x, right) = (x0 + 2, x0 + width - 3);
        let dim = theme.style(Role::Dim);
        let names = self.rows.iter().map(|of| of.name.width()).max();
        let names = names.unwrap_or(0).min((right - x) / 3);
        for at in (self.scroll..rows).take(shown) {
            let y = y0 + 1 + at - self.scroll;
            let mut style = Style::PLAIN;
            if at == self.cursor {
                style = theme.selected(style, true);
                grid.fill(x - 1, y, right + 1, style);
            }
            let faint = if at == self.cursor { style } else { dim };
            let Some(row) = self.rows.get(at) else {
                let text = self.typed.text();
                if at == self.cursor {
                    // The end of it, where the cursor is mostly.
                    let room = (right - x).saturating_sub(1);
                    let shown = crate::tui::tree::fit_left(&one_line(text), room);
                    let end = grid.put_str(x, y, right, &shown, style);
                    let end = grid.put_str(end, y, right, "▏", style);
                    if text.is_empty() {
                        let says = "a skill, a command or a sentence, this once";
                        grid.put_str(end + 1, y, right, says, style);
                    }
                } else {
                    grid.put_str(x, y, right, "something else…", faint);
                }
                continue;
            };
            let looks = row.looks_for();
            let name = if looks.is_empty() {
                fit_right(&row.name, right - x)
            } else {
                fit_right(&row.name, names)
            };
            grid.put_str(x, y, right, &name, style);
            let after = x + names + 2;
            let looks = fit_right(&looks, right.saturating_sub(after));
            grid.put_str(after, y, right, &looks, faint);
        }
        help::scrollbar(
            grid,
            (x0 + width - 2, y0 + 1, shown),
            (rows, self.scroll),
            dim,
        );
        let top = y0 + height - 1 - foot.len();
        for (y, (words, role)) in (top..).zip(&foot) {
            let words = fit_right(words, right.saturating_sub(x));
            grid.put_str(x, y, right, &words, theme.style(*role));
        }
    }
}
