//! Asking for a walkthrough of the change shown: the key that has the
//! session that made the change write it, what there is to say until it
//! comes, and where nobody can.
//!
//! The session listens for threads already ([`super::listeners`]), and says
//! as it connects whether it takes this too. It's told in a line with the
//! command to run, whose key dffyd knows the session by, so that what the
//! command keeps says who wrote it. The walkthrough comes by its file, as
//! any does ([`super::walk`]). Until then nothing is drawn but the seconds
//! that pass, once a second.

use std::io::Read as _;
use std::sync::Arc;
use std::time::Instant;

use super::deciding::text_of;
use super::listeners::NOTHING_SENT;
use super::walk::Walking;
use super::{App, Confirmed, Errand};
use crate::control::{object, text};
use crate::keys::Action as Act;
use crate::plugin::agent;
use crate::render::escape;
use crate::review::groups::State;
use crate::review::groups::walkthrough::Walkthrough;
use crate::review::model::text::one_line;
use crate::review::prompt;
use crate::review::session::plural;
use crate::tui::overview::page::board::walk::{Asks, Going};

/// What's known of asking for a walkthrough.
#[derive(Default)]
pub(super) struct Explaining {
    /// The session asked for one that hasn't come yet.
    waiting: Option<Waiting>,
    /// What came of the last try that gave none.
    ended: Option<String>,
}

struct Waiting {
    /// [`super::listeners`]' number of the session, and its name, escaped.
    session: u64,
    name: String,
    since: Instant,
    /// The line it's told, until it's asking for one, and the line's key.
    unsent: Option<(String, String)>,
    /// The change it's of, and what was kept for that, also one about
    /// nothing in the diff shown.
    of: Walking,
    was: Option<Arc<Walkthrough>>,
}

/// A session to ask.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Session {
    pub number: u64,
    /// Escaped, and with when it edited where others did too.
    pub name: String,
    pub told_apart: String,
}

/// Who can be asked to explain the change.
pub(super) enum Explains {
    /// No session that edited files here listens.
    Nobody,
    /// One does, called this, but doesn't take it, as said.
    Outdated(String),
    One(Session),
    /// Which one isn't clear.
    Several,
}

impl App {
    /// `` ` ``: in the outline, or over the diff, shows the walkthrough's
    /// pages or the files. Without one, and on the overview's page, has the
    /// session that made the change write one.
    pub(super) fn explain_change(&mut self) {
        if !self.overview_shown() && (self.piped || self.grouping.walkthrough().is_some()) {
            self.turn_pages();
            return;
        }
        if let Some(waiting) = &self.explaining.waiting {
            let words = format!("still waiting for {}'s walkthrough", waiting.name);
            let stops = self.stops_it();
            let stops = stops.map_or_else(String::new, |stops| format!(" · {stops}"));
            self.message(format!("{words}{stops}"));
            return;
        }
        // What's said of who can't names who can, looked up until it's found.
        self.agent_found = self.agent_found || (self.find_agent)();
        if let Some(why) = self.cant_explain() {
            self.message(why);
            return;
        }
        match self.explains() {
            Explains::Nobody => {
                let words = self.nobody_explains();
                self.message(words);
            }
            Explains::Outdated(why) => self.message(why),
            Explains::One(session) => self.ask_to_explain(session),
            Explains::Several => self.pick_explainer(),
        }
    }

    /// The pages in place of the files, or the files again, in the outline,
    /// which shows first.
    fn turn_pages(&mut self) {
        let on = self.tree.outlined();
        let opened = self.show_outline();
        if self.piped {
            return;
        }
        self.by_page = !on || opened || !self.by_page;
        self.show_pages();
        let (now, other) = if self.by_page {
            ("the walkthrough", "the files")
        } else {
            ("the files", "the walkthrough")
        };
        self.message(match self.key_for(true, Act::ExplainChange) {
            Some(key) => format!("{now} · {key} shows {other}"),
            None => now.to_owned(),
        });
    }

    /// Why no session can be asked about what's shown, whichever listens.
    fn cant_explain(&self) -> Option<String> {
        if self.listing_diff() {
            return Some("still listing the changes".to_owned());
        }
        if self.unlisted || self.versions.is_some() {
            return Some("there's no change here to explain".to_owned());
        }
        if self.reverse {
            return Some("this is shown the other way round: -R explains nothing".to_owned());
        }
        let here = (self.review_shown()).is_none_or(|of| of.is_checked_out(self.head.as_deref()));
        (!here).then(|| {
            let words = "nobody here made this change: it isn't checked out";
            match self.read_explains() {
                Some(reads) => format!("{reads} · {words}"),
                None => words.to_owned(),
            }
        })
    }

    /// That no session can be asked, after what can be done instead: a
    /// narrow status bar cuts the end.
    fn nobody_explains(&self) -> String {
        let words = "no session that edited here listens";
        if self.grouping.is_asking() {
            return words.to_owned();
        }
        match self.read_explains() {
            Some(reads) => format!("{reads} · {words}"),
            None if !self.grouping.writes_pages() => words.to_owned(),
            None => format!("{} (see docs/agents.md) · {words}", agent::missing()),
        }
    }

    /// The key that has an agent read the change and explain it, from where
    /// the keys are: `: then R has claude explain it`. `None` where that
    /// can't run, or writes no pages.
    fn read_explains(&self) -> Option<String> {
        if !self.grouping.writes_pages() || !self.agent_found {
            return None;
        }
        let key = self.read_key()?;
        let agent = self.agent_name();
        let agent = escape(agent.as_bytes());
        let first = self.shows_overview().filter(|_| !self.overview_shown());
        let first = first.map_or_else(String::new, |over| format!("{over} then "));
        Some(format!("{first}{key} has {agent} explain it"))
    }

    /// Asks before `session` is asked: it starts a turn there.
    fn ask_to_explain(&mut self, session: Session) {
        let again = if self.grouping.walkthrough().is_some() {
            " again"
        } else {
            ""
        };
        let Session {
            name, told_apart, ..
        } = &session;
        let prompt =
            format!("ask {name}{told_apart} to explain this change{again}? enter asks · esc: no");
        self.ask_user(prompt, Confirmed::Explain(session), NOTHING_SENT);
    }

    /// Asks `session` to write a walkthrough of the change shown, and waits
    /// for that.
    pub(super) fn ask_session(&mut self, session: Session) {
        let Some(of) = self.walking().filter(|_| self.cant_explain().is_none()) else {
            self.message("the change shown is another now: nothing sent");
            return;
        };
        let key = match key() {
            Ok(key) => key,
            Err(e) => {
                self.failed(format!("couldn't ask {}: {e}", session.name));
                return;
            }
        };
        let client = self.client_of(session.number);
        let line = prompt::walkthrough(&client, &of.to_compare(), &key);
        self.explaining = Explaining {
            waiting: Some(Waiting {
                session: session.number,
                name: session.name,
                since: Instant::now(),
                unsent: Some((line, key)),
                of,
                was: self.grouping.kept_walkthrough().cloned(),
            }),
            ended: None,
        };
        self.dirty = true;
        self.explain_settle();
    }

    /// After each event: the line goes to its session once that asks for
    /// one, and the wait ends once the session is gone.
    pub(super) fn explain_settle(&mut self) {
        let Some(waiting) = &mut self.explaining.waiting else {
            return;
        };
        let (number, name) = (waiting.session, waiting.name.clone());
        if !self.listeners.listens(number) {
            let before = if waiting.unsent.is_some() {
                "before it was asked"
            } else {
                "before it wrote one"
            };
            self.end_waiting(format!("{name} stopped listening {before}"));
            return;
        }
        if let Some((line, key)) = waiting.unsent.take() {
            match self.listeners.take_reply(number) {
                Some(reply) => {
                    let answer = object(vec![("prompt", text(line)), ("asked", text(key))]);
                    reply.send(Ok(answer));
                    self.message(format!("asked {name} to explain this change"));
                }
                None => waiting.unsent = Some((line, key)),
            }
        }
    }

    /// Whether a session was asked for a walkthrough that hasn't come.
    pub(super) fn awaits_walkthrough(&self) -> bool {
        self.explaining.waiting.is_some()
    }

    /// The user gives up on the walkthrough waited for, which shows still
    /// if it comes.
    pub(super) fn stop_waiting(&mut self) {
        if let Some(waiting) = &self.explaining.waiting {
            let name = &waiting.name;
            let words = if waiting.unsent.is_some() {
                format!("{name} wasn't asked")
            } else {
                format!("stopped waiting for {name}, which may still write one")
            };
            self.waited(words.clone());
            self.message(words);
        }
    }

    fn end_waiting(&mut self, words: String) {
        self.waited(words.clone());
        self.failed(words);
    }

    /// The wait ended with `words`, which the page has while the change that
    /// was waited for is the one shown.
    fn waited(&mut self, words: String) {
        let shown = self.walking().is_some_and(|now| self.awaits_of(&now));
        self.explaining = Explaining {
            waiting: None,
            ended: shown.then_some(words),
        };
    }

    /// A run that explains the change started, or the one of what's shown
    /// stopped with nothing.
    pub(super) fn explain_started(&mut self) {
        self.explaining.ended = None;
    }

    pub(super) fn explain_stopped(&mut self) {
        if self.grouping.walkthrough().is_none() {
            self.explaining.ended = Some("stopped before it was explained".to_owned());
        }
    }

    /// Whether the run that goes reads what's shown, all of the change or a
    /// piece of it.
    pub(super) fn run_is_shown(&self) -> bool {
        self.reads_shown() && self.knows_kept()
    }

    /// Whether what's kept of what's shown was read: until then, after another
    /// piece was opened, [`Grouping`] has the one before.
    ///
    /// [`Grouping`]: crate::review::groups::Grouping
    pub(super) fn knows_kept(&self) -> bool {
        self.overview.as_ref().is_none_or(|of| of.kept)
    }

    /// That run ended, and what it said has no pages of use.
    pub(super) fn explained_nothing(&mut self) {
        let asked = self.grouping.writes_pages() && self.grouping.walkthrough().is_none();
        if asked && self.explaining.ended.is_none() {
            let agent = escape(self.agent_name().as_bytes());
            self.explaining.ended = Some(format!("{agent} wrote no parts to read it by"));
        }
    }

    /// `kept` is the walkthrough there is of the change `of`, as read now:
    /// the wait for one is over if that's it. Returns who wrote it then.
    pub(super) fn explained(&mut self, of: u64, kept: Option<&Walkthrough>) -> Option<String> {
        let shown = of == self.diffs() && self.walking().is_some_and(|now| self.awaits_of(&now));
        let waiting = self.explaining.waiting.as_ref()?;
        let kept = kept.filter(|kept| {
            let new = waiting.was.as_deref().is_none_or(|was| was.at != kept.at);
            (shown || of == waiting.of.diff) && new && !kept.run
        })?;
        let agent = escape(kept.agent.as_bytes());
        self.explaining = Explaining::default();
        Some(agent)
    }

    /// Whether the walkthrough waited for is of `change`.
    fn awaits_of(&self, change: &Walking) -> bool {
        (self.explaining.waiting.as_ref()).is_some_and(|waiting| waiting.of.is(change))
    }

    /// The walkthroughs' file changed: the one waited for may be of another
    /// change than the one shown.
    pub(super) fn read_awaited(&mut self) {
        let Some(waiting) = &self.explaining.waiting else {
            return;
        };
        let of = waiting.of.clone();
        if !self.walking().is_some_and(|now| now.is(&of)) {
            self.errands.push(Errand::Walk(of));
        }
    }

    /// The change shown is another, or another piece of it: what came of
    /// asking about the one before says nothing of it.
    pub(super) fn forget_explained(&mut self) {
        self.explaining.ended = None;
    }

    /// What the page says where there's no walkthrough of the change shown
    /// yet: who writes one, or what came of that and who can.
    pub(super) fn asks_for_walk(&self) -> Asks {
        let stops = self.stops_it().map(|stops| {
            let (key, does) = stops.split_once(' ').unwrap_or((&stops, ""));
            (key.to_owned(), does.to_owned())
        });
        if let Some(waiting) = &self.explaining.waiting {
            let shown = self.walking().is_some_and(|now| waiting.of.is(&now));
            let of = if shown { "" } else { " of another change" };
            let words = if waiting.unsent.is_some() {
                format!("{} is about to be asked to explain it{of}", waiting.name)
            } else {
                format!("waiting for {}'s walkthrough{of}", waiting.name)
            };
            let words = with_time(&words, waiting.since);
            return Asks {
                going: Some(Going {
                    short: words.clone(),
                    words,
                    stops,
                }),
                ..Asks::default()
            };
        }
        if let Some([words, short]) = self.reading_to_explain() {
            return Asks {
                going: Some(Going {
                    words,
                    short,
                    stops,
                }),
                ..Asks::default()
            };
        }
        if self.grouping.walkthrough().is_some() {
            return Asks::default();
        }
        // Whether one was read isn't known until what's kept is.
        if !self.overview.as_ref().is_some_and(|o| o.kept) {
            return Asks::default();
        }
        let ended = self.explaining.ended.clone();
        // What an agent said of a change it read stands in for pages, and
        // the page says why a later run failed beside that.
        if self.grouping.summary().is_some() {
            let cut_short = self.lacks_parts();
            let ended = if cut_short {
                Some("stopped before the parts were written".to_owned())
            } else {
                ended
            };
            let does = if cut_short {
                "reads it again"
            } else {
                "asks again"
            };
            let again = self.read_key().filter(|_| self.can_read());
            // Nothing says where the parts went: they may have been removed.
            let none = || {
                let listing = self.overview.as_ref().is_some_and(|o| o.lists_pieces());
                let key = again.as_ref().filter(|_| !listing)?;
                Some(format!("it has no walkthrough · {key} asks for one"))
            };
            let none = none();
            let again = again.map_or_else(String::new, |key| format!(" · {key} {does}"));
            return Asks {
                other: self.other_walk().or(none),
                failed: ended.map(|words| format!("{words}{again}")),
                does: self.session_row(),
                ..Asks::default()
            };
        }
        Asks {
            going: None,
            failed: ended.or_else(|| self.run_why()),
            other: self.other_walk(),
            does: self.session_row().or_else(|| self.read_row()),
        }
    }

    /// That the change has a walkthrough with nothing of the diff shown,
    /// which a run leaves alone, if somebody's agent wrote one.
    fn other_walk(&self) -> Option<String> {
        let walk = self.grouping.other_walkthrough()?;
        let agent = escape(one_line(&walk.agent).as_bytes());
        let of = match self.review_shown() {
            Some(_) => "this review",
            None => "this branch",
        };
        let reads = self.read_key().unwrap_or_else(|| "a run".to_owned());
        Some(format!(
            "{agent}'s walkthrough of {of} isn't about this diff · {reads} keeps it and writes none"
        ))
    }

    /// Whether the page says why the last run failed where it says how the
    /// change gets explained.
    pub(super) fn says_why_unexplained(&self) -> bool {
        self.grouping.walkthrough().is_none() && self.grouping.summary().is_none()
    }

    /// Whether the last run that read the change shown was cut short before
    /// it wrote the parts to read it by, and nothing else says why.
    pub(super) fn lacks_parts(&self) -> bool {
        let sheet = self.overview.as_ref().and_then(|o| o.sheet.as_ref());
        sheet.is_some_and(|sheet| sheet.partial)
            && !self.is_reading()
            && self.grouping.summary().is_some()
            && self.grouping.walkthrough().is_none()
            && self.grouping.writes_pages()
            && !matches!(self.grouping.summary_state(), State::Failed(_))
    }

    /// What the run that explains the change shown is doing, in full and
    /// short: `claude is still reading · 2 decisions so far, then the parts ·
    /// 1m 20s of about 4m`.
    pub(super) fn reading_to_explain(&self) -> Option<[String; 2]> {
        if !self.reads_shown() || !self.grouping.writes_pages() {
            return None;
        }
        let clock = self.read_for?;
        let agent = escape(self.agent_name().as_bytes());
        let quiet = self.quiet();
        let after = std::iter::once(clock.says()).chain(quiet);
        let after = after.collect::<Vec<_>>().join(" · ");
        if let Some(ends) = self.grouping.ends() {
            let ends = escape(ends.trim_end_matches('…').as_bytes());
            let words = format!("{ends} · {after}");
            return Some([words.clone(), words]);
        }
        // Until it said some, what's there is of the read before.
        let sheet = self.overview.as_ref().and_then(|o| o.sheet.as_ref());
        let sheet = sheet.filter(|sheet| sheet.partial);
        let does = match sheet {
            _ if !self.grouping.is_asking() => "reading the changes".to_owned(),
            Some(_) => format!("{agent} is still reading"),
            None => format!("{agent} is reading it"),
        };
        let raised = sheet.map_or(0, |sheet| sheet.decisions.len());
        let (comes, short) = if raised > 0 {
            let raised = plural(raised, "decision");
            (format!("{raised} so far"), raised)
        } else {
            ("decisions first".to_owned(), "decisions".to_owned())
        };
        Some([
            format!("{does} · {comes}, then the parts · {after}"),
            format!("{short}, then parts · {after}"),
        ])
    }

    /// How many files that run opened, or else what its agent last said it
    /// does, unless that's long ago.
    pub(super) fn reading_step(&self) -> Option<String> {
        let says = || Some(escape(self.grouping.step()?.as_bytes()));
        let heard = self.quiet().is_none() && self.grouping.ends().is_none();
        self.read_so_far().or_else(says).filter(|_| heard)
    }

    /// Why the last run failed, where it left no walkthrough.
    fn run_why(&self) -> Option<String> {
        match self.grouping.summary_state() {
            State::Failed(why) => Some(escape(why.as_bytes())),
            _ => None,
        }
    }

    /// The key that has the session that made the change explain it, where
    /// one can be asked, and what it does.
    fn session_row(&self) -> Option<(String, String)> {
        if self.cant_explain().is_some() {
            return None;
        }
        let (name, made) = match self.explains() {
            // That it edited a file here isn't that it made this change.
            Explains::One(session) => (session.name, ", who edited here,"),
            Explains::Several => ("a session that edited here".to_owned(), ""),
            Explains::Nobody | Explains::Outdated(_) => return None,
        };
        let key = self.key_for(false, Act::ExplainChange)?;
        Some((key, format!("has {name}{made} explain it")))
    }

    /// The key that has an agent read the change and explain it, and what it
    /// does.
    fn read_row(&self) -> Option<(String, String)> {
        // The list of pieces says that of the next one.
        let pieces = self.overview.as_ref().is_some_and(|o| o.lists_pieces());
        if pieces || !self.can_read() {
            return None;
        }
        let key = self.read_key()?;
        let agent = escape(self.agent_name().as_bytes());
        let does = format!("has {agent} explain it and list what to decide");
        Some((key, does))
    }

    /// `enter` on the row that gets the change explained: what its key does.
    pub(super) fn explain_or_read(&mut self) {
        let session = self.cant_explain().is_none()
            && matches!(self.explains(), Explains::One(_) | Explains::Several);
        if session {
            self.explain_change();
        } else {
            self.read_change();
        }
    }

    /// What the status bar says of a walkthrough on its way, away from the
    /// overview.
    pub(super) fn explaining_status(&self) -> Option<String> {
        let waiting = self.explaining.waiting.as_ref()?;
        (!self.overview_shown()).then(|| format!("waiting for {}'s walkthrough", waiting.name))
    }

    /// Whether the page says how long that takes.
    pub(super) fn explaining_shown(&self) -> bool {
        self.overview_shown() && self.awaits_walkthrough()
    }
}

/// `words · 1m 20s`.
fn with_time(words: &str, since: Instant) -> String {
    format!("{words} · {}", text_of(since.elapsed()))
}

/// A key that nobody guesses, for the line a session is told.
fn key() -> std::io::Result<String> {
    let mut bytes = [0; 16];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(format!("{:032x}", u128::from_be_bytes(bytes)))
}
