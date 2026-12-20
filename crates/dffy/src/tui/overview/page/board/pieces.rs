//! What the page opens on for a change too large to read at once: its
//! pieces in the order to read them, each with its lines and whether it's
//! ready, for `enter` to open one's decisions.

use super::super::{Page, Piece, Row, bold, piece, row};
use super::{Headline, Step, cap, cut, mark, put};
use crate::columns::Columns as _;
use crate::render::thousands;
use crate::term::Grid;
use crate::theme::{Role, Theme};
use crate::tui::tree::fit_right;

/// The columns left of a piece, for the mark of the one selected.
const MARKED: usize = 3;

/// The pieces as the page lists them, their words escaped.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(in crate::tui) struct Listed {
    pub headline: Headline,
    pub pieces: Vec<Listing>,
    /// What else changes, which is read with the code it's by.
    pub rest: Option<String>,
    /// What the keys do.
    pub next: Vec<Step>,
}

/// A piece, as the list has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::tui) struct Listing {
    pub name: String,
    /// Of code.
    pub lines: usize,
    /// `HOLD`, and what follows it: `3 decisions`.
    pub state: (String, Role),
    pub more: String,
    /// Said under it: what matters most of what's sure of it, and what a
    /// read of it would take. Empty for nothing.
    pub under: String,
}

impl Listed {
    /// The rows of each piece in `width` columns, and those under them:
    /// what else changes, and what the keys do.
    pub(super) fn rows(&self, width: usize) -> (Vec<Vec<Row>>, Vec<Row>) {
        let number = self.pieces.len().to_string().len();
        let lines = |of: &Listing| format!("{} lines", thousands(of.lines));
        let wide = self.pieces.iter().map(|of| lines(of).width()).max();
        let wide = wide.unwrap_or(0);
        let states = (self.pieces.iter()).map(|of| of.state.0.width() + of.more.width() + 2);
        let room = width.saturating_sub(MARKED + number + 2 + wide + 3);
        let longest = self.pieces.iter().map(|of| of.name.width()).max();
        let named = (room.saturating_sub(states.max().unwrap_or(0) + 3))
            .min(longest.unwrap_or(0))
            .max(8);
        let pieces = self.pieces.iter().enumerate().map(|(i, of)| {
            let name = fit_right(&of.name, named);
            let pad = |text: &str, to: usize| " ".repeat(to.saturating_sub(text.width()));
            let (word, role) = &of.state;
            let mut pieces: Vec<Piece> = vec![
                piece(format!("{:>number$}  ", i + 1), Role::Dim),
                piece(format!("{name}{}  ", pad(&name, named)), Role::Plain),
                piece(
                    format!("{}{}   ", pad(&lines(of), wide), lines(of)),
                    Role::Plain,
                ),
                bold(word.clone()),
            ];
            pieces[3].role = *role;
            if !of.more.is_empty() {
                pieces.push(piece(format!("  {}", of.more), Role::Dim));
            }
            let mut rows = vec![row(MARKED, pieces)];
            if !of.under.is_empty() {
                let inside = MARKED + number + 2;
                let under = fit_right(&of.under, width.saturating_sub(inside));
                rows.push(row(inside, vec![piece(under, Role::Dim)]));
            }
            rows
        });
        let pieces = pieces.collect();
        let mut rows: Vec<Row> = Vec::new();
        if let Some(rest) = &self.rest {
            rows.push(Row::new());
            let lines = cut(rest, width.saturating_sub(MARKED), 2).into_iter();
            rows.extend(lines.map(|line| row(MARKED, vec![piece(line, Role::Dim)])));
        }
        if !self.next.is_empty() {
            rows.push(Row::new());
            let mut keys = Vec::new();
            for (i, step) in self.next.iter().enumerate() {
                if i > 0 {
                    keys.push(piece(" · ", Role::Dim));
                }
                keys.extend([
                    cap(&step.key),
                    piece(format!(" {}", step.says), Role::Plain),
                ]);
            }
            rows.push(row(MARKED, keys));
        }
        (pieces, rows)
    }
}

impl Page {
    /// Lists the pieces, or with `None`, what there's to decide.
    /// Whether it lists a change's pieces.
    pub(in crate::tui) fn lists_pieces(&self) -> bool {
        self.board.pieces.is_some()
    }

    pub(in crate::tui) fn set_pieces(&mut self, listed: Option<Listed>) {
        let board = &mut self.board;
        if let Some(listed) = &listed {
            let last = listed.pieces.len().saturating_sub(1);
            board.piece = board.piece.min(last);
        }
        board.pieces = listed;
    }

    /// The piece selected, by its place in the list, if one is.
    pub(in crate::tui) fn piece(&self) -> Option<usize> {
        if self.board.pieced() {
            return Some(self.board.piece);
        }
        match self.board.item() {
            Some(super::Item::Piece(at)) => Some(at),
            _ => None,
        }
    }

    /// Selects the piece `by` further, as far as there are any.
    pub(super) fn pieces_step(&mut self, by: isize) {
        let board = &mut self.board;
        let last = board
            .pieces
            .as_ref()
            .map_or(0, |of| of.pieces.len().saturating_sub(1));
        board.piece = board.piece.saturating_add_signed(by).min(last);
    }

    /// Selects the piece on the page's row `y`. Returns whether it was
    /// selected already.
    pub(super) fn click_pieces(&mut self, y: usize) -> bool {
        let rows = &self.board.at.rows;
        let at = rows.iter().position(|(rows, _)| rows.contains(&y));
        let again = at == Some(self.board.piece);
        if let Some(at) = at {
            self.board.piece = at;
        }
        again
    }

    /// Draws the list on `grid` from column `x` of row `y` on, so wide and so
    /// high.
    pub(super) fn draw_pieces(
        &mut self,
        grid: &mut Grid,
        (x, y): (usize, usize),
        (width, height): (usize, usize),
        theme: &Theme,
    ) {
        let Some(listed) = &self.board.pieces else {
            return;
        };
        let end = x + width;
        let bottom = y + height;
        let high = height >= super::HIGH;
        let headline = (&listed.headline, None);
        let mut at = Self::headline(grid, headline, (x, y, end), high, theme).0 + 1;
        let (mut asks, does) = self.asks_for_walk(width.saturating_sub(MARKED));
        asks.extend(does);
        if !asks.is_empty() {
            asks.push(Row::new());
        }
        for line in &asks {
            if at < bottom {
                put(grid, (x + MARKED, at, end), line, theme);
                at += 1;
            }
        }
        let (pieces, keys) = listed.rows(width);
        let mut placed = Vec::new();
        for (i, rows) in pieces.iter().enumerate() {
            if at >= bottom {
                break;
            }
            let top = at;
            for line in rows {
                if at < bottom {
                    put(grid, (x, at, end), line, theme);
                    at += 1;
                }
            }
            if i == self.board.piece {
                mark(grid, (x + 1, top, end), at, theme);
            }
            placed.push((top - y..at - y, super::Item::Piece(i)));
        }
        for line in &keys {
            if at < bottom {
                put(grid, (x, at, end), line, theme);
                at += 1;
            }
        }
        self.board.at = super::Areas {
            rows: placed,
            ..super::Areas::default()
        };
    }
}
