use super::*;

fn node(label: &str) -> Node {
    Node {
        label: label.to_owned(),
        shape: Shape::Rect,
        group: None,
        role: Role::Plain,
    }
}

fn edge(from: usize, to: usize) -> Edge {
    Edge {
        from,
        to,
        stroke: Some(Stroke::Light),
        heads: [Head::None, Head::Arrow],
        label: None,
        role: Role::Plain,
    }
}

fn graph(nodes: Vec<Node>, edges: Vec<Edge>) -> Graph {
    Graph {
        direction: Direction::Down,
        nodes,
        edges,
        groups: Vec::new(),
    }
}

fn plain(drawing: &Drawing) -> Vec<String> {
    (drawing.lines.iter())
        .map(|line| line.iter().map(|span| &*span.text).collect())
        .collect()
}

#[test]
fn text_wraps_at_spaces_and_lines() {
    assert_eq!(wrap("one two three", 7), ["one two", "three"]);
    assert_eq!(wrap("a\nbb", 9), ["a", "bb"]);
}

/// Each box's cells are where it's drawn, and no others'.
#[test]
fn a_drawing_says_where_its_boxes_are() {
    let drawing = graph(
        vec![node("top"), node("left\nand more"), node("right")],
        vec![edge(0, 1), edge(0, 2)],
    )
    .draw(80)
    .expect("draws");
    let lines = plain(&drawing);
    let cell = |x: usize, y: usize| lines[y].chars().nth(x);
    for (rect, label) in drawing.boxes.iter().zip(["top", "left", "right"]) {
        let (right, bottom) = (rect.x + rect.width - 1, rect.y + rect.height - 1);
        assert_eq!(cell(rect.x, rect.y), Some('┌'), "{label}: {lines:#?}");
        assert_eq!(cell(right, bottom), Some('┘'), "{label}: {lines:#?}");
        let inside: String = lines[rect.y + 1]
            .chars()
            .skip(rect.x)
            .take(rect.width)
            .collect();
        assert!(inside.contains(label), "{inside}");
    }
}

/// A span's role is its box's or its edge's, the changed one's where edges
/// share a cell.
#[test]
fn spans_have_the_role_of_what_they_are_of() {
    let mut graph = graph(
        vec![node("a"), node("b"), node("c")],
        vec![edge(0, 2), edge(1, 2)],
    );
    graph.nodes[0].role = Role::New;
    graph.edges[0].role = Role::Removed;
    graph.edges[0].label = Some("gone".to_owned());
    let drawing = graph.draw(80).expect("draws");
    let of = |part, role| {
        let found = drawing.lines.iter().flatten();
        let found = found.filter(|span| span.style == Style { part, role });
        found.map(|span| &*span.text).collect::<String>()
    };
    assert_eq!(of(Part::Text, Role::New), "a");
    assert_eq!(of(Part::EdgeLabel, Role::Removed).trim(), "gone");
    assert!(of(Part::Border, Role::New).contains('┌'));
    assert!(of(Part::Edge, Role::Removed).contains('▼'));
    assert!(of(Part::Edge, Role::Plain).contains('▼'));
    assert_eq!(of(Part::Text, Role::Plain).replace(' ', ""), "bc");
}

/// A box that nothing points to goes above where its layer is full, where
/// there's room, rather than under it, and a drawing is as low as it can be.
#[test]
fn a_folded_drawing_uses_the_room_there_is() {
    // `a` and `b` point to `mid`, which points to `end`, as do five more.
    let names = ["a", "b", "mid", "end", "one", "two", "six", "ten", "three"];
    let nodes = names
        .iter()
        .map(|name| node(&format!("a box called {name}")))
        .collect();
    let mut edges = vec![edge(0, 2), edge(1, 2), edge(2, 3)];
    edges.extend((4..9).map(|from| edge(from, 3)));
    let drawing = graph(nodes, edges).draw_folded(120).expect("draws");
    let lines = plain(&drawing);
    assert!(lines.iter().all(|line| columns::width(line) <= 120));
    let mut layers: Vec<usize> = drawing.boxes.iter().map(|rect| rect.y).collect();
    layers.sort_unstable();
    layers.dedup();
    assert_eq!(layers.len(), 3, "{lines:#?}");
}

/// Boxes that no edge joins would be a row as wide as all of them, and so
/// would those one points to.
#[test]
fn a_folded_drawing_fits_the_width() {
    let nodes = || {
        (0..10)
            .map(|i| node(&format!("a box called {i}")))
            .collect()
    };
    let fan = (1..10).map(|to| edge(0, to)).collect();
    for edges in [Vec::new(), fan] {
        let graph = graph(nodes(), edges);
        for width in [60, 80, 110] {
            let drawing = graph.draw_folded(width).expect("draws");
            let widest = (plain(&drawing).iter().map(|l| columns::width(l))).max();
            assert!(widest <= Some(width), "{:#?}", plain(&drawing));
            let boxes = &drawing.boxes;
            for (i, a) in boxes.iter().enumerate() {
                for b in &boxes[i + 1..] {
                    let apart = a.x + a.width <= b.x
                        || b.x + b.width <= a.x
                        || a.y + a.height <= b.y
                        || b.y + b.height <= a.y;
                    assert!(apart, "{a:?} {b:?}");
                }
            }
        }
    }
}
