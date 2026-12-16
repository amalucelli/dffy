//! A file's definitions with where their parts are: the comments and
//! attributes above each, its declaration and its body, and the definition
//! around it. What tells a changed declaration from a changed body.
//!
//! They're [`super::tags`]' definitions, with the members its queries leave
//! out because no lookup asks for them.

use std::hash::Hasher as _;
use std::ops::Range;
use std::time::{Duration, Instant};

use rustc_hash::{FxHashMap, FxHasher};
use tree_sitter::{Node, Tree};

use super::Language;
use super::tags::{self, DefinitionKind, Found, Parts, Skipped, TagsError};
use super::tested;

/// The definitions of one source.
#[derive(Debug, Default)]
pub(crate) struct Shapes {
    /// In the file's order, each after those around it.
    pub(crate) definitions: Vec<Shape>,
    /// The lines of what the grammar couldn't all parse, in order, where
    /// some may be missing.
    pub(crate) errors: Vec<Range<usize>>,
    /// A test framework marks tests in it ([`tested::has_tests`]), where
    /// the definitions read may not all be.
    pub(crate) tests: bool,
}

/// A definition and its parts. Lines are 0-based, bytes the source's.
#[derive(Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "what the syntax says of it, each its own field"
)]
pub(crate) struct Shape {
    pub(crate) name: String,
    pub(crate) container: Option<String>,
    /// For a re-export that renames what it exports, the name it had.
    pub(crate) original: Option<String>,
    pub(crate) kind: DefinitionKind,
    pub(crate) lines: Range<usize>,
    /// The line its name is on.
    pub(crate) named: usize,
    /// The first line of what belongs to it above: the comments and the
    /// attributes directly over it, its decorators, a `template <…>`.
    pub(crate) first_line: usize,
    /// Where that starts, and the definition after the comments and the
    /// attributes, with what's written before it on its line.
    pub(crate) leading: usize,
    pub(crate) bytes: Range<usize>,
    pub(crate) body: Body,
    /// A hash of its declaration, the attributes included, whitespace and
    /// comments left out: what's before the body of code to call, a type or
    /// a module, and all but the value of what [`holds_value`]. The same
    /// for any two values macros make, whose arguments the grammar doesn't
    /// tell apart.
    pub(crate) declaration: u64,
    /// For one of several a statement defines (`const a = 1, b = 2`).
    pub(crate) shared: bool,
    /// Of what may be shared, a hash of its text and what's above it, less
    /// the other names'.
    pub(crate) own: Option<u64>,
    /// It's judged by what the definitions in it don't explain: a type, a
    /// module, a function that makes a type.
    pub(crate) holds: bool,
    /// The innermost definition around it, by index.
    pub(crate) around: Option<usize>,
    /// It's a test in a file of other code: by its attributes, or in a
    /// module named for tests. Or a test framework marks it a test, or one
    /// that holds tests, or it's in one ([`super::tested`]).
    pub(crate) test: bool,
    /// It's what a trait asks for, in an `impl` of the trait, or the trait's
    /// own.
    pub(crate) implements: bool,
    /// Of a function that's asked about, long enough to be told from
    /// others.
    pub(crate) twin: Option<Twin>,
}

/// What a function that's copied has in common with its copy: hashes of
/// the words of all of it past its name, comments left out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Twin {
    /// Of the words as they are.
    pub(crate) exact: u64,
    /// With each name told only by where it's first used; of a longer one.
    pub(crate) alike: Option<u64>,
}

/// How many lines and words a function has at least for its copies to be
/// told.
const LEAST_EXACT: (usize, usize) = (6, 40);

/// The same where they may name things otherwise.
const LEAST_ALIKE: (usize, usize) = (10, 100);

/// The body of code to call, a type or a module, as far as the grammar
/// tells; [`Body::Unmarked`] for any other definition, and one of several a
/// statement defines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Body {
    /// Its bytes.
    At(Range<usize>),
    /// It has none: an interface's method, a type alias.
    None,
    /// The grammar doesn't mark one, so there may be one.
    Unmarked,
}

/// The definitions of `source` in `lang` that `keep` takes, of their kind,
/// their name and whether they only declare (a C prototype); or why there
/// are none, a parse or the rest taking longer than `budget` among it.
/// `None` when the language has no tags query. The functions on lines that
/// `twins` takes have their [`Shape::twin`].
///
/// # Errors
///
/// When the language's query doesn't compile.
pub(crate) fn shapes(
    lang: &Language,
    source: &[u8],
    keep: impl Fn(DefinitionKind, &str, bool) -> bool,
    twins: &dyn Fn(&Range<usize>) -> bool,
    budget: Duration,
) -> Result<Option<Result<Shapes, Skipped>>, TagsError> {
    let Some(query) = lang.outline_query().transpose().map_err(Clone::clone)? else {
        return Ok(None);
    };
    let until = Instant::now().checked_add(budget);
    let read = tags::read(query, lang, source, budget, |tree, source| {
        let mut found = tags::find(query, tree, source, until, |parts| parts)?;
        found.retain(|f| {
            let declares = f.parts.node.kind() == "declaration"
                && f.container.is_none()
                && (is_function(f.kind) || f.kind == DefinitionKind::Variable);
            keep(f.kind, &f.name, declares)
                && !(declares && is_misread(f.parts.node, &f.name, f.kind))
        });
        Some(Shapes {
            definitions: Walk::new(tree, source, lang.name(), &found, twins, until).run()?,
            errors: errors(tree),
            tests: tested::has_tests(tree, source, lang.name()),
        })
    });
    Ok(Some(
        read.and_then(|shapes| shapes.ok_or(Skipped::TimedOut)),
    ))
}

/// Whether the C declaration `node` likely declares no `name`, but uses a
/// macro the grammar doesn't know: an attribute after a variable's name, or
/// a call on the lines above.
fn is_misread(node: Node, name: &str, kind: DefinitionKind) -> bool {
    let variable = kind == DefinitionKind::Variable;
    // `long a __attribute`: the type reads as `long a`.
    let odd = |ty: Node| match ty.kind() {
        "macro_type_specifier" => true,
        "sized_type_specifier" => {
            let last = ty.child(ty.child_count().saturating_sub(1));
            variable && last.is_some_and(|last| last.kind() == "type_identifier")
        }
        _ => false,
    };
    (variable && node.has_error())
        || node.child_by_field_name("type").is_some_and(odd)
        || !name.bytes().any(|b| b.is_ascii_lowercase())
}

/// The lines of the outermost nodes of `tree` with code the grammar can't
/// parse.
fn errors(tree: &Tree) -> Vec<Range<usize>> {
    let root = tree.root_node();
    let mut out: Vec<_> = (root.children(&mut root.walk()))
        .filter(Node::has_error)
        .map(|node| node.start_position().row..node.end_position().row + 1)
        .collect();
    if root.is_error() || (root.has_error() && out.is_empty()) {
        out = std::iter::once(0..usize::MAX).collect();
    }
    out
}

/// Comments and attributes one after another, with no blank line between.
#[derive(Clone)]
struct Run {
    bytes: Range<usize>,
    first_line: usize,
    last_line: usize,
    /// Of the attributes in it.
    hash: FxHasher,
    test: bool,
}

/// A node the walk is in.
struct Frame<'t> {
    start: usize,
    line: usize,
    kind: &'t str,
    /// What's directly above it.
    run: Option<Run>,
    /// It's a trait, or the `impl` of one.
    implements: bool,
}

struct Walk<'a, 't> {
    tree: &'t Tree,
    source: &'a [u8],
    language: &'a str,
    found: &'a [Found<Parts<'t>>],
    /// The definitions' nodes, by id, each with its index.
    nodes: Vec<(usize, usize)>,
    /// Where definitions start, sorted.
    starts: Vec<usize>,
    /// The grammar marks bodies at all.
    marks_bodies: bool,
    /// The lines of the functions to tell the copies of.
    twins: &'a dyn Fn(&Range<usize>) -> bool,
    /// When it's abandoned, if ever.
    until: Option<Instant>,
}

impl<'a, 't> Walk<'a, 't> {
    fn new(
        tree: &'t Tree,
        source: &'a [u8],
        language: &'a str,
        found: &'a [Found<Parts<'t>>],
        twins: &'a dyn Fn(&Range<usize>) -> bool,
        until: Option<Instant>,
    ) -> Self {
        let mut nodes: Vec<_> = (found.iter().enumerate())
            .map(|(i, f)| (f.parts.node.id(), i))
            .collect();
        nodes.sort_unstable();
        let mut starts: Vec<_> = found.iter().map(|f| f.parts.node.start_byte()).collect();
        starts.sort_unstable();
        Self {
            tree,
            source,
            language,
            found,
            nodes,
            starts,
            marks_bodies: tree.language().field_id_for_name("body").is_some(),
            twins,
            until,
        }
    }

    /// Goes down to each definition's node by its ancestors alone, past
    /// their children in order: a node's own parent, previous sibling and
    /// depth are searched for from the root. `None` once out of time.
    fn run(&self) -> Option<Vec<Shape>> {
        let mut out = Vec::with_capacity(self.found.len());
        // The nodes down to this one, and per node the comments last passed
        // among its children.
        let mut frames: Vec<Frame> = Vec::new();
        let mut runs: Vec<Option<Run>> = Vec::new();
        // The definitions around this node, by depth.
        let mut around: Vec<(usize, usize)> = Vec::new();
        let mut depth = 0;
        let mut walk = self.tree.walk();
        'walk: loop {
            let node = walk.node();
            frames.truncate(depth);
            runs.truncate(depth);
            while around.pop_if(|(d, _)| *d >= depth).is_some() {}
            if let Some(run) = runs.last_mut()
                && self.leads(node)
            {
                self.extend(run, node);
            } else {
                let line = node.start_position().row;
                frames.push(Frame {
                    start: node.start_byte(),
                    line,
                    kind: node.kind(),
                    run: (runs.last_mut().and_then(Option::take))
                        .filter(|run| run.last_line + 1 >= line),
                    implements: match node.kind() {
                        "impl_item" => node.child_by_field_name("trait").is_some(),
                        "trait_item" => true,
                        _ => false,
                    },
                });
                let first = self.nodes.partition_point(|&(id, _)| id < node.id());
                let here = self.nodes[first..].partition_point(|&(id, _)| id == node.id());
                if here > 0 {
                    if self.until.is_some_and(|until| Instant::now() >= until) {
                        return None;
                    }
                    let outer = around.last().map(|&(_, i)| i);
                    around.extend((out.len()..out.len() + here).map(|i| (depth, i)));
                    self.shapes(&self.nodes[first..first + here], &frames, outer, &mut out);
                }
                let next = self.starts.partition_point(|&s| s < node.start_byte());
                if self.starts.get(next).is_some_and(|&s| s < node.end_byte())
                    && walk.goto_first_child()
                {
                    depth += 1;
                    runs.push(None);
                    continue;
                }
            }
            while !walk.goto_next_sibling() {
                if !walk.goto_parent() {
                    break 'walk;
                }
                depth -= 1;
            }
        }
        Some(out)
    }

    /// Whether `node` belongs to the definition after it: a comment on lines
    /// of its own, or an attribute.
    fn leads(&self, node: Node) -> bool {
        if matches!(node.kind(), "attribute_item" | "decorator") {
            return true;
        }
        let start = node.start_byte();
        is_comment(node)
            && self.source[start - node.start_position().column..start]
                .iter()
                .all(u8::is_ascii_whitespace)
    }

    fn extend(&self, run: &mut Option<Run>, node: Node) {
        let line = node.start_position().row;
        if run.as_ref().is_some_and(|run| run.last_line + 1 < line) {
            *run = None;
        }
        let run = run.get_or_insert_with(|| Run {
            bytes: node.byte_range(),
            first_line: line,
            last_line: line,
            hash: FxHasher::default(),
            test: false,
        });
        run.bytes.end = node.end_byte();
        run.last_line = tags::last_line(node) as usize;
        if !is_comment(node) {
            let text = &self.source[node.byte_range()];
            hash_text(&mut run.hash, text);
            run.test |= is_test(text);
        }
    }

    /// Adds the definitions `here`, whose node is the last of `frames`, to
    /// those before it, `out`, which the one `around` it is of.
    fn shapes(
        &self,
        here: &[(usize, usize)],
        frames: &[Frame],
        around: Option<usize>,
        out: &mut Vec<Shape>,
    ) {
        // Past the nodes that only wrap it, such as an `export` or a
        // decorated definition: what's above them is above it.
        let mut top = frames.len() - 1;
        while top > 1 && wraps(&frames[top - 1], &frames[top]) {
            top -= 1;
        }
        let Frame {
            start, line, run, ..
        } = &frames[top];
        let start = self.written_before(*start, run.as_ref().map_or(0, |r| r.bytes.end));
        let leading = run.as_ref().map_or(start, |r| r.bytes.start);
        let node = self.found[here[0].1].parts.node;
        let marked = tested::marked(node, self.source, self.language).is_some();
        let above = run.as_ref().map(|r| r.hash.clone()).unwrap_or_default();
        let shared = here.len() > 1;
        let mut names: Vec<(usize, usize)> = (here.iter().enumerate())
            .map(|(at, &(_, i))| (at, &self.found[i]))
            .filter(|(_, f)| !f.parts.made && (shared || holds_value(f.kind)))
            .map(|(at, f)| (f.parts.named_at, at))
            .collect();
        names.sort_unstable();
        let mut owns: Vec<Option<(u64, u64)>> = vec![None; here.len()];
        if !names.is_empty() {
            let mut part = Part {
                declaration: above.clone(),
                own: TextHash::new(),
            };
            part.own.add(&self.source[leading..start]);
            part.add(&self.source[start..node.start_byte()]);
            self.parts(node, &names, part, &mut owns);
        }
        for (&(_, i), own) in here.iter().zip(owns) {
            let found = &self.found[i];
            let end = found.bytes.1 as usize;
            let mut body = Body::Unmarked;
            let mut declaration =
                own.map_or_else(|| above.finish(), |(declaration, _)| declaration);
            let holds = is_type(found.kind)
                || found.kind == DefinitionKind::Module
                || (is_function(found.kind) && tags::makes_type(node, self.source));
            if !shared && (holds || is_function(found.kind)) {
                body = self.body_of(found);
                let until = match &body {
                    Body::At(body) => Some(body.start),
                    Body::None => Some(end),
                    Body::Unmarked => None,
                };
                if let Some(until) = until {
                    let mut comments = Vec::new();
                    add_comments(node, until, &mut comments);
                    let mut hash = above.clone();
                    for range in without(start..until, &comments) {
                        hash_text(&mut hash, &self.source[range]);
                    }
                    declaration = hash.finish();
                }
            }
            let module =
                found.kind == DefinitionKind::Module && matches!(&*found.name, "tests" | "test");
            let test = module
                || marked
                || run.as_ref().is_some_and(|r| r.test)
                || around.is_some_and(|i| out[i].test);
            let lines = found.lines.0 as usize..found.lines.1 as usize + 1;
            let twin = (is_function(found.kind) && !shared && !found.parts.made)
                .then(|| self.twin(node, found.parts.named_at, &lines))
                .flatten();
            out.push(Shape {
                twin,
                name: found.name.clone(),
                container: found.container.clone(),
                original: found.original.clone(),
                kind: found.kind,
                lines,
                named: found.parts.named,
                first_line: run.as_ref().map_or(*line, |r| r.first_line),
                leading,
                bytes: start..end,
                body,
                declaration,
                shared,
                own: own.map(|(_, own)| own),
                holds,
                around,
                test,
                implements: frames.iter().rev().take(3).any(|frame| frame.implements),
            });
        }
    }

    /// [`Shape::twin`] of the function `node`, on `lines`, whose name is at
    /// byte `named`.
    fn twin(&self, node: Node, named: usize, lines: &Range<usize>) -> Option<Twin> {
        if lines.len() < LEAST_EXACT.0 || node.has_error() || !(self.twins)(lines) {
            return None;
        }
        let (mut exact, mut alike) = (FxHasher::default(), FxHasher::default());
        let mut seen: FxHashMap<&[u8], usize> = FxHashMap::default();
        let mut words = 0;
        each_leaf(node, &mut |leaf| {
            if leaf.start_byte() <= named {
                return;
            }
            words += 1;
            let text = &self.source[leaf.byte_range()];
            exact.write(text);
            exact.write_u8(0);
            // Keywords aren't nodes of their own.
            let is_name = leaf.is_named()
                && text
                    .first()
                    .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_');
            if is_name {
                let next = seen.len();
                alike.write_usize(*seen.entry(text).or_insert(next));
            } else {
                alike.write(text);
            }
            alike.write_u8(0);
        });
        let long = |least: (usize, usize)| lines.len() >= least.0 && words >= least.1;
        long(LEAST_EXACT).then(|| Twin {
            exact: exact.finish(),
            alike: long(LEAST_ALIKE).then(|| alike.finish()),
        })
    }

    /// Sets, for each of the `names` that the statement `node` defines, by
    /// where they are in it and their index in `out`, the hashes of its
    /// declaration and of all that's its own. `part` is of what's before
    /// the statement.
    ///
    /// Each node down to a name is read once, whatever the names under it:
    /// those share what's beside them.
    fn parts(
        &self,
        node: Node,
        names: &[(usize, usize)],
        part: Part,
        out: &mut [Option<(u64, u64)>],
    ) {
        let mut left = vec![(node, names, part)];
        while let Some((node, names, mut part)) = left.pop() {
            let mut walk = node.walk();
            let mut children: Vec<(Node, Option<&str>)> = Vec::new();
            if walk.goto_first_child() {
                children.push((walk.node(), walk.field_name()));
                while walk.goto_next_sibling() {
                    children.push((walk.node(), walk.field_name()));
                }
            }
            // The children with names in them, each with its names.
            let mut down: Vec<(usize, &[(usize, usize)])> = Vec::new();
            let mut roles: Vec<(&str, Option<&str>)> = Vec::new();
            let mut rest = names;
            for (i, &(child, field)) in children.iter().enumerate() {
                let n = rest.partition_point(|&(at, _)| at < child.end_byte());
                let (of_child, after) = rest.split_at(n);
                if of_child
                    .first()
                    .is_some_and(|&(at, _)| at >= child.start_byte())
                {
                    down.push((i, of_child));
                    if !roles.contains(&(child.kind(), field)) {
                        roles.push((child.kind(), field));
                    }
                }
                rest = after;
            }
            if down.is_empty() {
                part.add(&self.source[node.byte_range()]);
                for &(_, at) in names {
                    out[at] = Some(part.finish());
                }
                continue;
            }
            // A list of names, however each is written.
            let list = matches!(
                node.kind(),
                "argument_list" | "keywords" | "list" | "pattern_list" | "variable_list"
            );
            // What's none of the declaration's, and of those what's none of
            // the names' at all.
            let (mut values, mut others) = (Vec::new(), Vec::new());
            let mut assigned = false;
            let mut downs = down.iter().peekable();
            for (i, &(child, field)) in children.iter().enumerate() {
                let range = child.byte_range();
                if downs.next_if(|&&(d, _)| d == i).is_some() {
                    values.push(range.clone());
                    others.push(range);
                    continue;
                }
                assigned |= child.kind() == "=";
                let beside = list
                    || (roles.iter()).any(|&(kind, f)| {
                        f == field && (kind == child.kind() || f == Some("declarator"))
                    });
                if beside || is_comment(child) || matches!(child.kind(), "," | ";") {
                    values.push(range.clone());
                    others.push(range);
                } else if assigned || is_value(child.kind(), field) {
                    values.push(range);
                } else {
                    add_comments(child, usize::MAX, &mut values);
                }
            }
            for range in without(node.byte_range(), &values) {
                hash_text(&mut part.declaration, &self.source[range]);
            }
            for range in without(node.byte_range(), &others) {
                part.own.add(&self.source[range]);
            }
            for (i, names) in down {
                let mut part = part.clone();
                part.part();
                left.push((children[i].0, names, part));
            }
        }
    }

    /// Where what's written before `start` on its line begins, past `from`
    /// and whatever ends something else: the `private` before a Ruby
    /// method, an `extern "C"`.
    fn written_before(&self, start: usize, from: usize) -> usize {
        const MARK: &[u8] = "\u{feff}".as_bytes();
        let mark = if self.source.starts_with(MARK) {
            MARK.len()
        } else {
            0
        };
        let from = from.max(mark).min(start);
        let text = &self.source[from..start];
        let after = (text.iter())
            .rposition(|b| matches!(b, b'\n' | b'{' | b'}' | b'(' | b')' | b';' | b',' | b':'))
            .map_or(0, |i| i + 1);
        let blank = (text[after..].iter())
            .take_while(|b| b.is_ascii_whitespace())
            .count();
        from + after + blank
    }

    fn body_of(&self, found: &Found<Parts>) -> Body {
        if !self.marks_bodies {
            return Body::Unmarked;
        }
        let Parts { node, made, .. } = found.parts;
        if made {
            return found.parts.body.clone().map_or(Body::Unmarked, Body::At);
        }
        match body(node) {
            Body::None if is_type(found.kind) => {
                brace(node, 3).map_or(Body::None, |at| Body::At(at..node.end_byte()))
            }
            body => body,
        }
    }
}

/// Whether `kind` is code to call.
pub(crate) fn is_function(kind: DefinitionKind) -> bool {
    matches!(kind, DefinitionKind::Function | DefinitionKind::Method)
}

/// Whether `kind` is a type, which may have members.
pub(crate) fn is_type(kind: DefinitionKind) -> bool {
    use DefinitionKind::{Class, Enum, Interface, Struct, Trait, Type, Union};
    matches!(
        kind,
        Type | Struct | Union | Enum | Trait | Class | Interface
    )
}

/// Whether `kind` is something that may hold a value.
pub(crate) fn holds_value(kind: DefinitionKind) -> bool {
    use DefinitionKind::{Constant, Enumerator, Field, Static, Variable};
    matches!(kind, Constant | Static | Variable | Field | Enumerator)
}

fn is_comment(node: Node) -> bool {
    node.kind().contains("comment")
}

/// Hands each leaf of `node` to `each`, a string as one and no comments.
pub(crate) fn each_leaf<'t>(node: Node<'t>, each: &mut impl FnMut(Node<'t>)) {
    let mut walk = node.walk();
    loop {
        let at = walk.node();
        let whole = at.kind().contains("string") && at.kind() != "concatenated_string";
        if !is_comment(at) {
            if !whole && walk.goto_first_child() {
                continue;
            }
            each(at);
        }
        while !walk.goto_next_sibling() {
            if !walk.goto_parent() {
                return;
            }
        }
    }
}

/// Adds where the comments in `node` before byte `until` are to `out`, in
/// order.
fn add_comments(node: Node, until: usize, out: &mut Vec<Range<usize>>) {
    let mut walk = node.walk();
    loop {
        let node = walk.node();
        if node.start_byte() >= until {
            return;
        }
        let comment = is_comment(node);
        if comment {
            out.push(node.byte_range());
        }
        if comment || !walk.goto_first_child() {
            while !walk.goto_next_sibling() {
                if !walk.goto_parent() {
                    return;
                }
            }
        }
    }
}

/// What's left of `range` without what's `but`, which is in order.
fn without(range: Range<usize>, but: &[Range<usize>]) -> impl Iterator<Item = Range<usize>> {
    let starts = std::iter::once(range.start).chain(but.iter().map(|b| b.end));
    let ends = (but.iter().map(|b| b.start)).chain(std::iter::once(range.end));
    let end = range.end;
    (starts.zip(ends)).map(move |(start, next)| start.min(end)..next.clamp(start.min(end), end))
}

/// Hashes of a name's part of a statement: see [`Shape::declaration`] and
/// [`Shape::own`].
#[derive(Clone)]
struct Part {
    declaration: FxHasher,
    own: TextHash,
}

impl Part {
    fn add(&mut self, text: &[u8]) {
        hash_text(&mut self.declaration, text);
        self.own.add(text);
    }

    /// Parts what's added from what's added after.
    fn part(&mut self) {
        self.declaration.write_u8(0);
        self.own.part();
    }

    fn finish(&self) -> (u64, u64) {
        (self.declaration.finish(), self.own.0)
    }
}

/// A hash of text as it's made, its whitespace left out: FNV-1a's, which no
/// build or machine changes.
#[derive(Clone)]
pub(crate) struct TextHash(pub(crate) u64);

impl TextHash {
    pub(crate) fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    fn byte(&mut self, b: u8) {
        self.0 = (self.0 ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
    }

    pub(crate) fn add(&mut self, text: &[u8]) {
        for &b in text.iter().filter(|b| !b.is_ascii_whitespace()) {
            self.byte(b);
        }
    }

    pub(crate) fn add_hash(&mut self, hash: u64) {
        for b in hash.to_le_bytes() {
            self.byte(b);
        }
    }

    /// Parts what's added from what's added after.
    pub(crate) fn part(&mut self) {
        self.byte(b'\n');
    }
}

/// Whether a part of a definition, of `kind` and in `field`, is its value.
fn is_value(kind: &str, field: Option<&str>) -> bool {
    matches!(
        kind,
        "argument_list"
            | "arguments"
            | "class_body"
            | "property_delegate"
            | "value_arguments"
            | "willset_didset_block"
    ) || matches!(
        field,
        Some("accessors" | "computed_value" | "default_value" | "right" | "value")
    )
}

/// Whether `outer` only wraps `inner`, its child: it starts with it, or
/// it's one of the nodes grammars put around a definition. A Go group
/// (`type (…)`) starts on a line before.
fn wraps(outer: &Frame, inner: &Frame) -> bool {
    outer.start == inner.start
        || matches!(
            outer.kind,
            "export_statement"
                | "ambient_declaration"
                | "decorated_definition"
                | "template_declaration"
        )
        || (outer.line == inner.line
            && matches!(
                outer.kind,
                "declaration"
                    | "type_definition"
                    | "type_declaration"
                    | "const_declaration"
                    | "var_declaration"
            ))
}

/// The body of the definition `node`: its own, or the one function's or
/// type's it holds (`const f = () => {}`, `typedef struct {…} t`). A C++ or
/// C# constructor's initializers are part of its body.
fn body(node: Node) -> Body {
    let mut walk = node.walk();
    if let Some(body) = node.child_by_field_name("body") {
        let start = (node.children(&mut walk))
            .find(|c| {
                matches!(
                    c.kind(),
                    "field_initializer_list" | "constructor_initializer"
                )
            })
            .unwrap_or(body)
            .start_byte();
        return Body::At(start..body.end_byte());
    }
    let mut held = node.named_children(&mut walk).filter(|c| {
        matches!(
            c.kind(),
            "variable_declarator"
                | "assignment_expression"
                | "expression_list"
                | "arrow_function"
                | "function_expression"
                | "function_definition"
                | "struct_specifier"
                | "union_specifier"
                | "enum_specifier"
        )
    });
    match (held.next(), held.next()) {
        (None, _) => Body::None,
        (Some(one), None) => body(one),
        (Some(_), Some(_)) => Body::Unmarked,
    }
}

/// Where the first `{` in `node` is, at most `depth` nodes down.
fn brace(node: Node, depth: usize) -> Option<usize> {
    if node.kind() == "{" {
        return Some(node.start_byte());
    }
    if depth == 0 {
        return None;
    }
    (node.children(&mut node.walk())).find_map(|c| brace(c, depth - 1))
}

/// Adds `text` to `hasher`, its whitespace left out.
fn hash_text(hasher: &mut FxHasher, text: &[u8]) {
    for &b in text.iter().filter(|b| !b.is_ascii_whitespace()) {
        hasher.write_u8(b);
    }
}

/// Whether the Rust attribute `text` makes what it's on a test:
/// `#[cfg(test)]`, `#[test]` or another crate's, such as `#[tokio::test]`.
fn is_test(text: &[u8]) -> bool {
    let text: Vec<u8> = (text.iter().copied())
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    let Some(text) = text.strip_prefix(b"#[") else {
        return false;
    };
    let end = text
        .iter()
        .position(|b| matches!(b, b'(' | b'=' | b']'))
        .unwrap_or(text.len());
    let (path, args) = text.split_at(end);
    match path {
        b"cfg" => args.starts_with(b"(test)") || args.starts_with(b"(all(test,"),
        _ => path == b"test" || path.ends_with(b"::test"),
    }
}
