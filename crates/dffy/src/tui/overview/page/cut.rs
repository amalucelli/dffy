//! Declarations cut to the columns there are, around what differs between
//! the old one and the new one.

use std::ops::Range;

use crate::columns::Columns as _;
use crate::tui::overview::Marked;

/// A text cut into more pieces than this reads as none of them: it's cut at
/// its end alone, whatever differs past that.
const MOST_PIECES: usize = 2;

/// Spans of a text, and whether each is emphasized.
pub(super) type Spans = Vec<(String, bool)>;

/// Each of `texts` in `room` columns, cut alike so what they have in common
/// stays one above the other.
pub(super) fn cut<const N: usize>(texts: [&Marked; N], room: usize) -> [Spans; N] {
    let texts = texts.map(|marked| (marked, columns(&marked.text)));
    if let Some(shown) = cut_once(&texts, room) {
        return std::array::from_fn(|i| {
            let (marked, columns) = &texts[i];
            spans(marked, columns, &shown[i..=i], room)
        });
    }
    let context = (texts.iter())
        .map(|(marked, columns)| context(marked, columns, room))
        .min();
    let shown = texts
        .each_ref()
        .map(|(marked, columns)| shown(marked, columns, context.unwrap_or(0)));
    let scattered = shown.iter().any(|shown| shown.len() > MOST_PIECES);
    std::array::from_fn(|i| {
        let (marked, columns) = &texts[i];
        let all = 0..columns.len() - 1;
        let shown = if scattered {
            std::slice::from_ref(&all)
        } else {
            &shown[i]
        };
        spans(marked, columns, shown, room)
    })
}

/// The columns shown of each of `texts` when cutting them all at their end,
/// or else all at their start, leaves what's always shown.
fn cut_once(texts: &[(&Marked, Vec<usize>)], room: usize) -> Option<Vec<Range<usize>>> {
    let last = |columns: &[usize]| columns.len() - 1;
    let column = |columns: &[usize], at: usize| columns.partition_point(|&start| start < at);
    // Besides the mark of the cut.
    let most = room.saturating_sub(1);
    let head = texts.iter().all(|(marked, columns)| {
        let end = marked.shown.last().map_or(0, |range| range.end);
        last(columns) <= room || column(columns, end) <= most
    });
    if head {
        return Some(texts.iter().map(|(_, c)| 0..last(c)).collect());
    }
    let start = texts.iter().map(|(_, c)| last(c).saturating_sub(most));
    let start = start.max().unwrap_or(0);
    let tail = texts.iter().all(|(marked, columns)| {
        (marked.shown.first()).is_none_or(|range| column(columns, range.start) >= start)
    });
    tail.then(|| {
        let from = |c: &[usize]| {
            let start = start.min(last(c));
            // Not within a wide character.
            start + usize::from(start > 0 && c[start] == c[start - 1])
        };
        texts.iter().map(|(_, c)| from(c)..last(c)).collect()
    })
}

/// Where each column of `text` starts, and where it ends.
fn columns(text: &str) -> Vec<usize> {
    let mut out = Vec::with_capacity(text.len() + 1);
    for (at, _, width) in text.clusters() {
        out.extend(std::iter::repeat_n(at, width));
    }
    out.push(text.len());
    out
}

/// The columns of `marked` shown with `context` around what's always shown:
/// ranges of them, with more between them than the mark of a cut takes.
fn shown(marked: &Marked, columns: &[usize], context: usize) -> Vec<Range<usize>> {
    let last = columns.len() - 1;
    let column = |at: usize| columns.partition_point(|&start| start < at).min(last);
    let mut out: Vec<Range<usize>> = Vec::new();
    for of in &marked.shown {
        let start = column(of.start).saturating_sub(context);
        let end = (column(of.end) + context).min(last);
        match out.last_mut() {
            Some(before) if start <= before.end + 1 => before.end = before.end.max(end),
            _ => out.push(start..end),
        }
    }
    if out.is_empty() {
        out.push(0..context.min(last));
    }
    if let Some(first) = out.first_mut().filter(|first| first.start <= 1) {
        first.start = 0;
    }
    if let Some(end) = out.last_mut().filter(|range| range.end + 1 >= last) {
        end.end = last;
    }
    out
}

/// How much around what differs in `marked` fits in `room` columns.
fn context(marked: &Marked, columns: &[usize], room: usize) -> usize {
    let last = columns.len() - 1;
    let taken = |context| {
        let shown = shown(marked, columns, context);
        let cuts = shown.len() - 1
            + usize::from(shown[0].start > 0)
            + usize::from(shown[shown.len() - 1].end < last);
        shown.iter().map(Range::len).sum::<usize>() + cuts
    };
    (0..=last)
        .rev()
        .find(|&context| taken(context) <= room)
        .unwrap_or(0)
}

/// The columns `shown` of `marked`, in `room`.
fn spans(marked: &Marked, columns: &[usize], shown: &[Range<usize>], room: usize) -> Spans {
    let last = columns.len() - 1;
    let gap = || ("…".to_owned(), false);
    let mut out = Spans::new();
    let (mut left, mut end) = (room, 0);
    for range in shown {
        if range.start > end {
            out.push(gap());
            left = left.saturating_sub(1);
        }
        end = range.end;
        // What's too long even so is cut at its end.
        let whole = range.len() + usize::from(end < last) <= left;
        let most = if whole { left } else { left.saturating_sub(1) };
        let fits = range.start..range.end.min(range.start + most);
        left = left.saturating_sub(fits.len());
        let bytes = columns[fits.start]..columns[fits.end];
        out.extend(
            (parted(&marked.emphasis, bytes).into_iter())
                .map(|(bytes, emphasized)| (marked.text[bytes].to_owned(), emphasized)),
        );
        if fits.end < range.end {
            end = fits.end;
            break;
        }
    }
    if end < last {
        out.push(gap());
    }
    out
}

/// `of` parted where `emphasis` starts and ends.
fn parted(emphasis: &[Range<usize>], of: Range<usize>) -> Vec<(Range<usize>, bool)> {
    let mut out = Vec::new();
    let mut at = of.start;
    for range in emphasis {
        let range = range.start.clamp(at, of.end)..range.end.clamp(at, of.end);
        if range.is_empty() {
            continue;
        }
        if range.start > at {
            out.push((at..range.start, false));
        }
        at = range.end;
        out.push((range, true));
    }
    if at < of.end {
        out.push((at..of.end, false));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `text` with what's in brackets marked.
    fn marked(text: &str) -> Marked {
        let mut out = Marked::default();
        for (i, part) in text.split(['[', ']']).enumerate() {
            let start = out.text.len();
            out.text.push_str(part);
            if i % 2 == 1 {
                out.emphasis.push(start..out.text.len());
            }
        }
        out.shown.clone_from(&out.emphasis);
        out
    }

    /// `texts` cut to `room`, what's emphasized in brackets.
    fn cut_to<const N: usize>(texts: [&str; N], room: usize) -> [String; N] {
        let texts = texts.map(marked);
        cut(texts.each_ref(), room).map(|spans| {
            let width: usize = spans.iter().map(|(text, _)| text.width()).sum();
            assert!(width <= room, "{width} of {room}: {spans:?}");
            (spans.into_iter())
                .map(|(text, emphasized)| {
                    if emphasized {
                        format!("[{text}]")
                    } else {
                        text
                    }
                })
                .collect()
        })
    }

    #[test]
    fn what_fits_is_whole() {
        assert_eq!(cut_to(["a[b]c"], 3), ["a[b]c"]);
    }

    #[test]
    fn what_is_cut_shows_what_differs() {
        let end = "(alpha: A, beta: B, gamma: G, delta: [One])";
        assert_eq!(cut_to([end], 20), ["…mma: G, delta: [One])"]);
        let start = "([One], alpha: A, beta: B, gamma: G)";
        assert_eq!(cut_to([start], 20), ["([One], alpha: A, bet…"]);
        let middle = "(alpha: A, beta: B, [One], gamma: G, delta: D)";
        assert_eq!(cut_to([middle], 20), ["…ta: B, [One], gamma…"]);
    }

    /// Two things that differ show with what's between them left out.
    #[test]
    fn several_differences_all_show() {
        let both = "([One], alpha: A, beta: B, gamma: G, [Two])";
        assert_eq!(cut_to([both], 20), ["([One], alp…: G, [Two])"]);
    }

    /// In more pieces than that it reads as none.
    #[test]
    fn scattered_differences_are_not_picked_out() {
        let many = "([One], alpha: A, beta: B, [Two], gamma: G, delta: D, [Three])";
        assert_eq!(cut_to([many], 25), ["([One], alpha: A, beta: B,…"]);
    }

    /// The old text isn't long, but what it says is above the new one's.
    #[test]
    fn texts_are_cut_alike() {
        let old = "(alpha: A, beta: B, gamma: G[)]";
        let new = "(alpha: A, beta: B, gamma: G[, delta: D)]";
        assert_eq!(
            cut_to([old, new], 24),
            ["… B, gamma: G[)]", "… B, gamma: G[, delta: D)]"]
        );
    }

    /// Cut at both ends only where that's the one way to show what differs.
    #[test]
    fn what_is_cut_is_cut_once() {
        let old = "(alpha: A, beta: B, gamma: G, delta: D, epsilon: E)";
        let new = "(alpha: A, beta: B, [new: N, ]gamma: G, delta: D, epsilon: E)";
        assert_eq!(
            cut_to([old, new], 40),
            [
                "(alpha: A, beta: B, gamma: G, delta: D,…",
                "(alpha: A, beta: B, [new: N, ]gamma: G, d…"
            ]
        );
        let new = "(alpha: A, beta: B, gamma: G, delta: D, [new: N, ]epsilon: E)";
        assert_eq!(
            cut_to([old, new], 40),
            [
                "…gamma: G, delta: D, epsilon: E)",
                "…gamma: G, delta: D, [new: N, ]epsilon: E)"
            ]
        );
    }

    #[test]
    fn what_differs_is_cut_where_it_alone_is_too_long() {
        let long = "(alpha: A, [a much longer type than fits])";
        assert_eq!(cut_to([long], 12), ["…[a much lon]…"]);
        let start = "([a much longer type than fits])";
        assert_eq!(cut_to([start], 12), ["([a much lon]…"]);
    }

    #[test]
    fn wide_text_is_cut_by_its_columns() {
        assert_eq!(cut_to(["日本語日本語[x]"], 6), ["…本語[x]"]);
    }
}
