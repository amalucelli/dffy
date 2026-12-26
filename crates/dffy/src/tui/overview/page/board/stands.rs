//! Where the review stands: rows that count what became of it, under what
//! there's to decide. Each is a [`Fact`], so it's gone to and opened as one,
//! but they aren't folded with those: the headline counts what they do.

use std::sync::Arc;

use dffy_core::bstr::BString;

use super::facts::Fact;
use super::{Board, Item, ListRows, MARKED, Page, cut, walk};
use crate::theme::Role;
use crate::tui::overview::page::{Goes, Row, piece, row};
use crate::tui::overview::proof::Place;

/// Rows under a heading, all of it escaped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::tui) struct Stand {
    /// `YOUR 9 COMMENTS`.
    pub heading: String,
    /// Said at the right of that.
    pub note: String,
    pub rows: Vec<Counted>,
}

/// A row that says how many there are of something.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::tui) struct Counted {
    /// Which it is, whatever its number: no two rows have the same.
    pub what: &'static str,
    /// `2 replied, code unchanged`.
    pub says: String,
    pub role: Role,
    /// All it counts, what there's to say of each, and the thread that each
    /// is of, by its first comment, when they're threads.
    pub places: Vec<Place>,
    pub about: Vec<String>,
    pub threads: Vec<String>,
    /// Where `enter` goes, when it has no places.
    pub leads: Option<Leads>,
}

/// What a row without places opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::tui) enum Leads {
    /// The diff since the user's last review.
    Since,
    /// All of the diff shown.
    Outline,
    /// These files alone, called that.
    Files(&'static str, Vec<BString>),
}

impl Leads {
    fn goes(&self) -> Goes {
        match self {
            Self::Since => Goes::Since,
            Self::Outline => Goes::Outline,
            Self::Files(name, paths) => Goes::Part {
                name: (*name).to_owned(),
                paths: Arc::new(paths.iter().cloned().collect()),
            },
        }
    }
}

impl Page {
    /// The rows as facts, which come before the others.
    pub(super) fn stands(&self) -> impl Iterator<Item = Fact> {
        let rows = self.board.said.stands.iter().flat_map(|of| &of.rows);
        rows.map(|of| Fact {
            what: of.what.to_owned(),
            places: of.places.clone(),
            about: of.about.clone(),
            threads: of.threads.clone(),
            goes: of.leads.as_ref().map(Leads::goes),
            ..Fact::default()
        })
    }
}

impl Board {
    /// How many of the facts are [`Page::stands`].
    pub(super) fn standing(&self) -> usize {
        self.said.stands.iter().map(|of| of.rows.len()).sum()
    }

    /// The rows in a list `width` columns wide.
    pub(super) fn stand_rows(&self, width: usize) -> Vec<ListRows<'static>> {
        let mut out: Vec<ListRows<'static>> = Vec::new();
        let mut at = 0;
        for of in &self.said.stands {
            if !out.is_empty() {
                out.push((None, vec![Row::new()].into()));
            }
            out.push((None, vec![walk::noted(&of.heading, &of.note, width)].into()));
            for counted in &of.rows {
                let lines = cut(&counted.says, width.saturating_sub(MARKED), 2).into_iter();
                let lines = lines.map(|line| row(MARKED, vec![piece(line, counted.role)]));
                out.push((Some(Item::Fact(at)), lines.collect()));
                at += 1;
            }
        }
        out
    }
}
