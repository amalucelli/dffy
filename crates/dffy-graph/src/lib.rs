//! Graphs drawn as text: boxes in layers, the edges between them as lines,
//! frames around groups. The Mermaid plugin draws flowcharts with it and
//! dffy a map of a change, so it knows neither's format or colors: a
//! drawing is lines of text in spans, each with what it's of, for the
//! caller to style, and the cells each box takes, to select or click it by.
//!
//! [`canvas`] is the grid under it, for drawing what isn't a graph, and
//! [`columns`] how wide text is.

pub mod canvas;
pub mod columns;
mod layout;

use canvas::{Line, Stroke};

/// Past this many cells (columns times rows) nothing is drawn: it takes too
/// long to draw and to send.
pub const MAX_CELLS: usize = 1_000_000;

/// Node label wrap widths and gaps between nodes to try, widest first,
/// until the drawing fits the width it's given.
const ATTEMPTS: [(usize, i64); 4] = [(usize::MAX, 2), (24, 2), (16, 1), (10, 1)];

/// [`ATTEMPTS`] where nodes can move to other layers instead.
const FOLDED: [(usize, i64); 4] = [(usize::MAX, 2), (usize::MAX, 1), (16, 1), (10, 1)];

/// Where a graph's edges run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Down,
    Up,
    Right,
    Left,
}

/// The outline of a node's box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Rect,
    Round,
    Stadium,
    Circle,
    Subroutine,
    Cylinder,
    Diamond,
    Hexagon,
    Flag,
    Lean,
}

/// What an edge ends in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Head {
    None,
    Arrow,
    Circle,
    Cross,
}

/// What a change did to a node or an edge, for a drawing of one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Role {
    /// Nothing, or the graph isn't of a change.
    #[default]
    Plain,
    New,
    Changed,
    Removed,
}

/// What of a graph a span of its drawing is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Part {
    /// A node's label.
    #[default]
    Text,
    /// A node's or a group's outline.
    Border,
    Edge,
    EdgeLabel,
    /// A group's title.
    Title,
}

/// A span's part, and the role of the node or the edge it's of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Style {
    pub part: Part,
    pub role: Role,
}

#[derive(Debug)]
pub struct Node {
    /// Lines of it are parted by `\n`.
    pub label: String,
    pub shape: Shape,
    /// The innermost group it's in, by index.
    pub group: Option<usize>,
    pub role: Role,
}

#[derive(Debug)]
pub struct Edge {
    /// Nodes, by index.
    pub from: usize,
    pub to: usize,
    /// `None` for an invisible one, which only spaces nodes.
    pub stroke: Option<Stroke>,
    /// At `from` and at `to`.
    pub heads: [Head; 2],
    pub label: Option<String>,
    pub role: Role,
}

/// Nodes framed together.
#[derive(Debug)]
pub struct Group {
    pub title: String,
    /// The group it's in, by index.
    pub parent: Option<usize>,
}

#[derive(Debug)]
pub struct Graph {
    pub direction: Direction,
    pub nodes: Vec<Node>,
    pub edges: Vec<Edge>,
    pub groups: Vec<Group>,
}

/// The cells from `(x, y)` on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
}

/// A graph, drawn.
#[derive(Debug)]
pub struct Drawing {
    pub lines: Vec<Line<Style>>,
    /// The cells of each of [`Graph::nodes`]' boxes, outline included.
    pub boxes: Vec<Rect>,
}

impl Graph {
    /// Draws the graph to fit `width` columns by wrapping its nodes'
    /// labels, or as narrow as that makes it. `None` without nodes, or when
    /// it's too large to draw.
    #[must_use]
    pub fn draw(&self, width: usize) -> Option<Drawing> {
        self.fit(width, &ATTEMPTS, &[None])
    }

    /// [`Graph::draw`], moving nodes to layers of their own where a layer of
    /// a top-down graph is wider than `width`, in as few rows as that takes.
    #[must_use]
    pub fn draw_folded(&self, width: usize) -> Option<Drawing> {
        // Boxes end up further apart than their layer needs, by how much
        // only the layout knows: less to a layer until it fits.
        let limits = [10, 9, 8, 6, 4].map(|tenths| Some(width * tenths / 10));
        self.fit(width, &FOLDED, &limits)
    }

    /// Draws a layout that fits `width`, of each of `attempts` with each of
    /// `limits` on a layer's width: the lowest of those that wrap labels
    /// alike, the first to fit, else the narrowest.
    fn fit(
        &self,
        width: usize,
        attempts: &[(usize, i64)],
        limits: &[Option<usize>],
    ) -> Option<Drawing> {
        if self.nodes.is_empty() {
            return None;
        }
        let mut chosen: Option<(layout::Layout<'_>, usize, usize)> = None;
        let mut wrapped = None;
        for &(wrap_at, gap) in attempts {
            let fits = chosen.as_ref().is_some_and(|(_, w, _)| *w <= width);
            if wrapped.replace(wrap_at) != Some(wrap_at) && fits {
                break;
            }
            for &limit in limits {
                let layout = layout::Layout::new(self, wrap_at, gap, limit)?;
                let (w, h) = layout.size();
                // One that fits before any that doesn't.
                let rank = |w: usize, h: usize| if w <= width { (0, h) } else { (w, 0) };
                if chosen
                    .as_ref()
                    .is_none_or(|(_, cw, ch)| rank(w, h) < rank(*cw, *ch))
                {
                    chosen = Some((layout, w, h));
                }
            }
        }
        let (layout, w, h) = chosen?;
        (w.saturating_mul(h) <= MAX_CELLS).then(|| layout.draw())
    }

    /// The groups `group` is in, outermost first, ending with it.
    fn ancestry(&self, group: Option<usize>) -> Vec<usize> {
        let mut chain = Vec::new();
        let mut at = group;
        while let Some(g) = at {
            chain.push(g);
            at = self.groups[g].parent;
        }
        chain.reverse();
        chain
    }

    fn depth(&self, group: Option<usize>) -> usize {
        self.ancestry(group).len()
    }

    /// The innermost group holding both `a` and `b`.
    fn common(&self, a: Option<usize>, b: Option<usize>) -> Option<usize> {
        let (a, b) = (self.ancestry(a), self.ancestry(b));
        a.iter()
            .zip(&b)
            .take_while(|(x, y)| x == y)
            .last()
            .map(|(x, _)| *x)
    }

    /// Whether `inner` is `group` or inside it.
    fn contains(&self, group: usize, inner: Option<usize>) -> bool {
        let mut at = inner;
        while let Some(g) = at {
            if g == group {
                return true;
            }
            at = self.groups[g].parent;
        }
        false
    }
}

/// `text`'s lines, each broken into lines of at most `width` columns, at
/// spaces where it can and inside words where it must.
#[must_use]
pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut lines = Vec::new();
    for paragraph in text.split('\n') {
        let mut line = String::new();
        let mut used = 0;
        for word in paragraph.split_whitespace() {
            let w = columns::width(word);
            if used > 0 && used + 1 + w > width {
                lines.push(std::mem::take(&mut line));
                used = 0;
            } else if used > 0 {
                line.push(' ');
                used += 1;
            }
            for (piece, w) in columns::clusters(word) {
                if used > 0 && used + w > width {
                    lines.push(std::mem::take(&mut line));
                    used = 0;
                }
                line.push_str(piece);
                used += w;
            }
        }
        lines.push(line);
    }
    lines
}

#[cfg(test)]
mod tests;
