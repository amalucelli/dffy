//! A text whole, in place of the overview's page: what a check printed, or
//! what's said of the change.

use dffy_core::patch::strip_ansi;

use super::page::PROSE;
use crate::columns::Columns as _;
use crate::render::escape;
use crate::term::Grid;
use crate::theme::{Role, Theme};

#[derive(Debug)]
pub(in crate::tui) struct Output {
    /// What it is: the check, and what it came to.
    pub title: String,
    /// Escaped, as it was printed.
    lines: Vec<String>,
    /// They're broken at words, and so that they're easy to read.
    prose: bool,
    /// Those in a width, where they're broken.
    rows: (usize, Vec<String>),
    /// The first row on screen; past the last one, it's the screen's worth
    /// before that.
    top: usize,
    /// How many rows the screen had.
    height: usize,
}

impl Output {
    /// Of a check that printed `text`, the start of it not kept when it's
    /// `cut`. It opens at its end, where what failed mostly is.
    pub(in crate::tui) fn new(title: String, text: &str, cut: bool) -> Self {
        let mut lines: Vec<String> = text.lines().map(clean).collect();
        if cut {
            lines.insert(0, "… what came before isn't kept".to_owned());
        }
        if lines.iter().all(|line| line.trim().is_empty()) {
            lines = vec!["It printed nothing.".to_owned()];
        }
        Self {
            title,
            lines,
            prose: false,
            rows: (0, Vec::new()),
            top: usize::MAX,
            height: 1,
        }
    }

    /// Of `lines` of prose, escaped, that opens at its start: those indented
    /// by four spaces are code, broken only where they don't fit.
    pub(in crate::tui) fn of(title: String, lines: Vec<String>) -> Self {
        Self {
            lines,
            prose: true,
            top: 0,
            ..Self::new(title, "", false)
        }
    }

    /// How many rows a screen of it is.
    pub(in crate::tui) fn height(&self) -> usize {
        self.height
    }

    pub(in crate::tui) fn scroll(&mut self, rows: isize) {
        let last = self.rows.1.len().saturating_sub(self.height);
        self.top = self.top.min(last).saturating_add_signed(rows).min(last);
    }

    pub(in crate::tui) fn draw(
        &mut self,
        grid: &mut Grid,
        (x, y): (usize, usize),
        (width, height): (usize, usize),
        theme: &Theme,
    ) {
        if self.rows.0 != width {
            let rows = self.lines.iter().flat_map(|line| {
                // Prose's code is indented, and kept as it's written.
                if self.prose && !line.starts_with("    ") {
                    dffy_graph::wrap(line, width.min(PROSE))
                } else {
                    broken(line, width)
                }
            });
            self.rows = (width, rows.collect());
        }
        self.height = height.max(1);
        self.scroll(0);
        let shown = self.rows.1.iter().skip(self.top).take(height);
        for (line, text) in shown.enumerate() {
            grid.put_str(x, y + line, x + width, text, theme.style(Role::Plain));
        }
    }
}

/// `line` as text: without colors, what it was last written over with, and
/// the rest of its controls named.
pub(in crate::tui) fn clean(line: &str) -> String {
    let last = line.trim_end_matches('\r').rsplit('\r').next();
    let mut out = Vec::new();
    strip_ansi(last.unwrap_or_default().as_bytes(), &mut out);
    escape(&out).replace('\t', "    ")
}

/// `line` in rows of `width` columns.
fn broken(line: &str, width: usize) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut used = 0;
    for (_, piece, columns) in line.clusters() {
        if used + columns > width && used > 0 {
            out.push(String::new());
            used = 0;
        }
        if let Some(row) = out.last_mut() {
            row.push_str(piece);
        }
        used += columns;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(output: &mut Output, (width, height): (usize, usize)) -> Vec<String> {
        let mut grid = Grid::new(width, height);
        output.draw(&mut grid, (0, 0), (width, height), &Theme::default_theme());
        (0..height)
            .map(|y| grid.row_text(y).trim_end().to_owned())
            .collect()
    }

    #[test]
    fn it_opens_at_its_end_and_scrolls() {
        let text = [1, 2, 3, 4, 5, 6, 7, 8, 9].map(|i| format!("line {i}"));
        let mut output = Output::new("test".to_owned(), &text.join("\n"), true);
        assert_eq!(shown(&mut output, (20, 2)), ["line 8", "line 9"]);
        output.scroll(5);
        assert_eq!(shown(&mut output, (20, 2)), ["line 8", "line 9"]);
        output.scroll(isize::MIN);
        assert_eq!(
            shown(&mut output, (40, 2)),
            ["… what came before isn't kept", "line 1"]
        );
        output.scroll(1);
        assert_eq!(shown(&mut output, (40, 2)), ["line 1", "line 2"]);
    }

    /// Prose wraps at words, and its code, indented, stays as it's written.
    #[test]
    fn prose_wraps_and_its_code_does_not() {
        let lines = ["one two three four", "    a  -->  b"].map(str::to_owned);
        let mut output = Output::of("test".to_owned(), lines.to_vec());
        assert_eq!(
            shown(&mut output, (14, 3)),
            ["one two three", "four", "    a  -->  b"]
        );
    }

    /// What it printed is text, however it colors or redraws it, and none of
    /// it is off the screen.
    #[test]
    fn what_it_prints_is_text() {
        let text = "\u{1b}[31merror\u{1b}[0m: no\n  50%\r 100%\r\n\u{7}abcdef\n";
        let mut output = Output::new("test".to_owned(), text, false);
        assert_eq!(
            shown(&mut output, (9, 4)),
            ["error: no", " 100%", "^Gabcdef", ""]
        );
        assert_eq!(shown(&mut output, (5, 6))[..2], ["error", ": no"]);
        let mut none = Output::new("test".to_owned(), "\n", false);
        assert_eq!(shown(&mut none, (30, 1)), ["It printed nothing."]);
    }
}
