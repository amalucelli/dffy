//! The grammar registry: the languages a host can highlight and syntax-diff,
//! how a file is matched to one, and each one's grammar and query. A host
//! builds one [`Registry`] (dffy's is [`Registry::builtin`]) and passes it
//! wherever a file's language is needed; nothing in the core holds one.

use std::borrow::Cow;
use std::ops::Range;
use std::sync::{Arc, OnceLock};

use gix::bstr::ByteSlice;

use super::Compiled;
use super::locals::LocalsQuery;
use super::scope::ScopeQuery;
use super::tags::{TagsError, TagsQuery};
use crate::git::ObjectId;

/// A list of words or query parts: borrowed for text compiled into the
/// host, owned for text it loads at run time.
pub type Words = Cow<'static, [Cow<'static, str>]>;

/// A language as a host describes it to a [`Registry`]: plain data. Text is
/// borrowed or owned (see [`Words`]); the registry keeps it as given and
/// matching files never copies it.
pub struct Grammar {
    /// Lowercase and stable: code fences name languages by it, and it's
    /// part of the language's [`Language::identity`].
    pub name: Cow<'static, str>,
    /// Whole file names that are this language (`Cargo.lock`, `.bashrc`).
    pub file_names: Words,
    /// Extensions after the last `.` of a file name, without the dot.
    pub extensions: Words,
    /// Programs a `#!` line may name, without a trailing version
    /// (`python` matches `python3.12`).
    pub interpreters: Words,
    /// The tree-sitter grammar.
    pub language: LanguageSource,
    /// The highlight query, as parts concatenated in order. When two
    /// patterns capture the same node the last one wins (as in
    /// tree-sitter's own highlighter), so a query extending another's goes
    /// after it.
    pub highlights: Words,
    /// The scope query, as parts concatenated in order: what counts as a
    /// definition, for where a line is (see [`super::Scopes`]). Empty
    /// for a language without one.
    pub scopes: Words,
    /// The definitions query, as parts concatenated in order: what a file
    /// defines, for go-to-definition (see [`super::definitions`]). Empty
    /// for a language without one.
    pub tags: Words,
    /// What a file's outline lists beyond [`Grammar::tags`], as parts
    /// concatenated after it: the definitions no lookup by name asks for,
    /// such as constructors, private members and prototypes. Empty for a
    /// language whose tags list them all.
    pub outline: Words,
    /// The locals query, as parts concatenated in order: the scopes of a
    /// function and the names they define, for what a name used there
    /// names. Empty for a language without one.
    pub locals: Words,
    /// A line's indentation is syntax: changing it can move code into or
    /// out of a block with the same tokens in the same order, so the
    /// syntax diff never calls such a change only reformatting.
    pub indentation_is_syntax: bool,
    /// For a language whose files hold code of another in one region of
    /// other text, as an Astro component holds TypeScript: that language
    /// and the region. The grammar and queries are then that language's.
    pub embeds: Option<Embedded>,
}

/// Code of one language that a file of another holds in one region.
pub struct Embedded {
    /// The [`Grammar::name`] of the language the code is in, which dffy's
    /// rules for a language read it by.
    pub language: Cow<'static, str>,
    /// Where the code is in a file's text, `None` for a file with none. The
    /// rest of the file is text: it isn't parsed, and the region's positions
    /// are those it has in the whole file.
    pub region: fn(&[u8]) -> Option<Range<usize>>,
}

/// Where a [`Grammar`]'s tree-sitter grammar comes from.
pub enum LanguageSource {
    /// A grammar compiled into the host, loaded on the language's first
    /// parse, query compile or [`Language::identity`]: matching files to
    /// languages never touches it, so a registry of many grammars costs
    /// only those a run uses. For a grammar crate, write
    /// `LanguageSource::Fn(|| tree_sitter_rust::LANGUAGE.into())`.
    Fn(fn() -> tree_sitter::Language),
    /// A grammar the host already holds, such as one loaded at run time.
    Loaded(tree_sitter::Language),
}

/// A language of a [`Registry`]: a shared handle to its [`Grammar`], whose
/// grammar is loaded and highlight query compiled on first use (or ahead of
/// it, by [`Language::prepare`]) and kept as long as any handle is. Cloning
/// is cheap; two handles are equal when they're the same registry entry.
#[derive(Clone)]
pub struct Language(Arc<Entry>);

struct Entry {
    grammar: Grammar,
    /// The grammar of a [`LanguageSource::Fn`], once loaded.
    loaded: OnceLock<tree_sitter::Language>,
    compiled: OnceLock<Option<Compiled>>,
    scopes: OnceLock<Option<ScopeQuery>>,
    /// This and `outline` are boxed: every language of the registry has the
    /// slots, and most runs fill few or none.
    tags: OnceLock<Option<Box<Result<TagsQuery, TagsError>>>>,
    outline: OnceLock<Box<Result<TagsQuery, TagsError>>>,
    locals: OnceLock<Option<LocalsQuery>>,
    identity: OnceLock<ObjectId>,
    tags_identity: OnceLock<ObjectId>,
    /// For C, C++: what a `.h` whose text reads as C++ is.
    header: OnceLock<Language>,
    #[cfg(test)]
    compiles: std::sync::atomic::AtomicUsize,
}

impl PartialEq for Language {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Language {}

impl std::fmt::Debug for Language {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Language").field(&self.name()).finish()
    }
}

impl Language {
    fn new(grammar: Grammar) -> Self {
        Self(Arc::new(Entry {
            grammar,
            loaded: OnceLock::new(),
            compiled: OnceLock::new(),
            scopes: OnceLock::new(),
            tags: OnceLock::new(),
            outline: OnceLock::new(),
            locals: OnceLock::new(),
            identity: OnceLock::new(),
            tags_identity: OnceLock::new(),
            header: OnceLock::new(),
            #[cfg(test)]
            compiles: std::sync::atomic::AtomicUsize::new(0),
        }))
    }

    /// The [`Grammar::name`].
    #[must_use]
    pub fn name(&self) -> &str {
        &self.0.grammar.name
    }

    /// The name of the language whose rules its code is read by: its own,
    /// or the one it embeds ([`Grammar::embeds`]).
    #[must_use]
    pub fn reads_as(&self) -> &str {
        match &self.0.grammar.embeds {
            Some(embedded) => &embedded.language,
            None => self.name(),
        }
    }

    /// Whether its files hold their code in a region of other text.
    #[must_use]
    pub fn embeds(&self) -> bool {
        self.0.grammar.embeds.is_some()
    }

    /// Where the code of `text`, a file of it, is: all of the text, or the
    /// region of a language that [`Language::embeds`], empty when the file
    /// has none.
    #[must_use]
    pub fn code(&self, text: &[u8]) -> Range<usize> {
        match &self.0.grammar.embeds {
            None => 0..text.len(),
            Some(embedded) => (embedded.region)(text).unwrap_or(0..0),
        }
    }

    /// This language, or for a `.h` file at `path` the name says is C but
    /// whose `text` reads as C++ ([`reads_as_cpp`]), C++. Every step that
    /// has a file's text decides by it, as a file's name alone can't.
    #[must_use]
    pub fn of_text(&self, path: &[u8], text: &[u8]) -> &Self {
        match self.0.header.get() {
            Some(cpp) if self.sniffs(path) && reads_as_cpp(text) => cpp,
            _ => self,
        }
    }

    /// Whether a file at `path` of this language has its language decided
    /// by its text: a `.h` the name says is C.
    pub(crate) fn sniffs(&self, path: &[u8]) -> bool {
        self.0.header.get().is_some() && path.ends_with(b".h")
    }

    /// What [`Language::of_text`] may give for a file it [`Language::sniffs`].
    pub(crate) fn header(&self) -> Option<&Self> {
        self.0.header.get()
    }

    /// The [`Grammar::indentation_is_syntax`].
    #[must_use]
    pub fn indentation_is_syntax(&self) -> bool {
        self.0.grammar.indentation_is_syntax
    }

    /// What results computed with this language depend on, for disk cache
    /// keys: a digest of its name, the grammar's ABI version, metadata
    /// version and table sizes, and its query text. Updating a grammar or
    /// its query changes it, which orphans the results cached under the old
    /// one. Computed on first use, which loads the grammar.
    #[must_use]
    pub fn identity(&self) -> &ObjectId {
        let g = &self.0.grammar;
        (self.0.identity).get_or_init(|| self.digest(g.highlights.iter().chain(g.scopes.iter())))
    }

    /// [`Language::identity`] for definitions: the grammar, its
    /// [`Grammar::tags`] and the rules extraction walks it with, so editing
    /// a highlight or scope query keeps the definitions cached under it,
    /// and editing the tags query or the rules keeps the highlights.
    pub(super) fn tags_identity(&self) -> &ObjectId {
        (self.0.tags_identity).get_or_init(|| {
            let rules = Cow::Owned(super::tags::rules_identity(self.reads_as()));
            self.digest(self.0.grammar.tags.iter().chain([&rules]))
        })
    }

    /// A digest of the grammar's name and tables, then of `queries`.
    fn digest<'q>(&self, queries: impl Iterator<Item = &'q Cow<'static, str>>) -> ObjectId {
        let g = &self.0.grammar;
        let mut hasher = gix::hash::hasher(gix::hash::Kind::Sha1);
        let number = |hasher: &mut gix::hash::Hasher, n: usize| {
            hasher.update(&(n as u64).to_le_bytes());
        };
        number(&mut hasher, g.name.len());
        hasher.update(g.name.as_bytes());
        if let Some(embedded) = &g.embeds {
            hasher.update(&[REGION_VERSION]);
            hasher.update(embedded.language.as_bytes());
        }
        let ts = self.grammar();
        number(&mut hasher, ts.abi_version());
        let version = ts.metadata().map_or([u8::MAX; 3], |m| {
            [m.major_version, m.minor_version, m.patch_version]
        });
        hasher.update(&version);
        number(&mut hasher, ts.node_kind_count());
        number(&mut hasher, ts.parse_state_count());
        number(&mut hasher, ts.field_count());
        for part in queries {
            number(&mut hasher, part.len());
            hasher.update(part.as_bytes());
        }
        hasher
            .try_finalize()
            .unwrap_or_else(|_| ObjectId::null(gix::hash::Kind::Sha1))
    }

    pub(crate) fn grammar(&self) -> &tree_sitter::Language {
        match &self.0.grammar.language {
            LanguageSource::Fn(load) => self.0.loaded.get_or_init(*load),
            LanguageSource::Loaded(language) => language,
        }
    }

    #[cfg(test)]
    pub(super) fn is_loaded(&self) -> bool {
        match self.0.grammar.language {
            LanguageSource::Fn(_) => self.0.loaded.get().is_some(),
            LanguageSource::Loaded(_) => true,
        }
    }

    /// Loads the grammar and compiles the highlight query now unless that's
    /// done, so the language's first parse doesn't wait for it: call it on a
    /// spare thread once a file of this language is known to be coming. Blocks
    /// while the query compiles (up to about 140ms, Swift's), including
    /// when another thread started it; the query is compiled once however
    /// many threads ask. Afterwards it returns at once.
    pub fn prepare(&self) {
        self.compiled();
    }

    /// [`Language::prepare`] for the scope query, which only
    /// [`super::FileSyntax`] and [`super::scopes`] use: up to about 20ms
    /// (C++'s).
    pub fn prepare_scopes(&self) {
        self.scope_query();
    }

    /// The compiled highlight query, compiling it on first use. `None` if
    /// the query doesn't compile against the grammar.
    pub(super) fn compiled(&self) -> Option<&Compiled> {
        self.0
            .compiled
            .get_or_init(|| {
                #[cfg(test)]
                self.0
                    .compiles
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                Compiled::new(self.grammar(), &self.0.grammar.highlights.concat())
            })
            .as_ref()
    }

    /// Whether [`Grammar::scopes`] has a query.
    pub(super) fn has_scopes(&self) -> bool {
        !self.0.grammar.scopes.is_empty()
    }

    /// The compiled scope query, compiling it on first use. `None` for a
    /// language without one, or if it doesn't compile.
    pub(super) fn scope_query(&self) -> Option<&ScopeQuery> {
        self.0
            .scopes
            .get_or_init(|| {
                self.has_scopes()
                    .then(|| ScopeQuery::new(self.grammar(), &self.0.grammar.scopes.concat()))
                    .flatten()
            })
            .as_ref()
    }

    /// The compiled definitions query, compiling it on first use. `None`
    /// for a language without one; an error, for the host to show, when it
    /// doesn't compile.
    pub(super) fn tags_query(&self) -> Option<Result<&TagsQuery, &TagsError>> {
        let g = &self.0.grammar;
        self.0
            .tags
            .get_or_init(|| {
                (!g.tags.is_empty()).then(|| {
                    Box::new(TagsQuery::new(
                        self.grammar(),
                        self.reads_as(),
                        &g.tags.concat(),
                    ))
                })
            })
            .as_deref()
            .map(Result::as_ref)
    }

    /// [`Language::tags_query`] for an outline, with [`Grammar::outline`]'s
    /// patterns and the definitions lookups leave out.
    pub(super) fn outline_query(&self) -> Option<Result<&TagsQuery, &TagsError>> {
        let g = &self.0.grammar;
        if g.tags.is_empty() {
            return None;
        }
        // Of two patterns that find one definition the earlier wins, and the
        // outline's says more of it.
        let query = self.0.outline.get_or_init(|| {
            let source = [g.outline.concat(), g.tags.concat()].concat();
            Box::new(TagsQuery::outline(self.grammar(), self.reads_as(), &source))
        });
        Some(Result::as_ref(query))
    }

    #[cfg(test)]
    pub(super) fn compiles(&self) -> usize {
        self.0.compiles.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Whether the query was compiled (or failed to) already.
    pub(super) fn is_compiled(&self) -> bool {
        self.0.compiled.get().is_some()
    }

    /// The compiled locals query, compiling it on first use. `None` for a
    /// language without one, or if it doesn't compile.
    pub(super) fn locals_query(&self) -> Option<&LocalsQuery> {
        let g = &self.0.grammar;
        self.0
            .locals
            .get_or_init(|| {
                (!g.locals.is_empty())
                    .then(|| LocalsQuery::new(self.grammar(), &g.locals.concat()))
                    .flatten()
            })
            .as_ref()
    }

    /// Whether [`Grammar::locals`] has a query, compiled or not.
    #[must_use]
    pub fn has_locals(&self) -> bool {
        !self.0.grammar.locals.is_empty()
    }

    /// Whether [`Grammar::tags`] has a query, compiled or not.
    #[must_use]
    pub fn has_tags(&self) -> bool {
        !self.0.grammar.tags.is_empty()
    }
}

/// The languages a host knows. Built once and shared; matching a file to a
/// language scans the entries, so look a file's language up once, not per
/// line.
#[derive(Debug)]
pub struct Registry {
    languages: Vec<Language>,
}

impl Registry {
    /// A registry of `grammars`. When two match the same file the earlier
    /// one wins. With both a `c` and a `cpp` grammar, a C `.h` that reads as
    /// C++ is C++.
    #[must_use]
    pub fn new(grammars: impl IntoIterator<Item = Grammar>) -> Self {
        let languages: Vec<Language> = grammars.into_iter().map(Language::new).collect();
        let named = |name| languages.iter().find(|l| l.name() == name);
        if let (Some(c), Some(cpp)) = (named("c"), named("cpp")) {
            c.0.header.get_or_init(|| cpp.clone());
        }
        Self { languages }
    }

    /// The 31 languages bundled with dffy-core. `.h` counts as C, the common
    /// case in C codebases, until its text says C++ ([`Language::of_text`]).
    /// An `.astro` file's component script is TypeScript, and the rest of it
    /// text.
    #[must_use]
    pub fn builtin() -> Self {
        Self::new(builtin())
    }

    /// Every language, in the order given.
    #[must_use]
    pub fn languages(&self) -> &[Language] {
        &self.languages
    }

    /// The language with [`Grammar::name`] `name`.
    #[must_use]
    pub fn named(&self, name: &str) -> Option<&Language> {
        self.languages.iter().find(|l| l.name() == name)
    }

    /// The language of the file at `path` (repository-relative), by file
    /// name, then extension, then a `#!` line at the start of `content`.
    /// Each step looks through every language before the next one starts.
    /// A `.h` is C unless `content` reads as C++ ([`Language::of_text`]):
    /// give it the file's first [`SNIFF_BYTES`] where they're at hand.
    #[must_use]
    pub fn detect(&self, path: &[u8], content: &[u8]) -> Option<&Language> {
        let name = path.rsplit(|&b| b == b'/').next().unwrap_or(path);
        let find = |words: fn(&Grammar) -> &[Cow<'static, str>], word: &[u8]| {
            self.languages
                .iter()
                .find(|l| words(&l.0.grammar).iter().any(|w| w.as_bytes() == word))
        };
        find(|g| &g.file_names, name)
            .or_else(|| find(|g| &g.extensions, name.rsplit_once_str(".")?.1))
            .or_else(|| find(|g| &g.interpreters, interpreter(content)?))
            .map(|l| l.of_text(path, content))
    }
}

/// What the [`Embedded::region`]s of [`Registry::builtin`] find: bump it
/// when one changes, which orphans what's cached of those languages' files.
const REGION_VERSION: u8 = 1;

/// The component script of an Astro file's `text`, which Astro defines as
/// what's between a `---` line at its very top and the next `---` line:
/// TypeScript. `None` for a file that opens with no such line, or never
/// closes it.
fn astro_script(text: &[u8]) -> Option<Range<usize>> {
    let fence = |line: &[u8]| line.trim_ascii() == b"---";
    let first = text.find_byte(b'\n')?;
    if !fence(&text[..first]) {
        return None;
    }
    let start = first + 1;
    let mut at = start;
    for line in text[start..].lines_with_terminator() {
        if fence(line) {
            return Some(start..at);
        }
        at += line.len();
    }
    None
}

/// What [`reads_as_cpp`] reads: bump it when that changes, which orphans
/// the definitions kept for headers read by the rules before.
pub(super) const SNIFF_VERSION: u8 = 2;

/// How much of a `.h` file's text decides whether it's C++.
pub const SNIFF_BYTES: usize = 16 * 1024;

/// Whether `text`, a header's, shows within its first [`SNIFF_BYTES`] what
/// only C++ has, outside comments: `namespace x {`, a `template <`, an access
/// specifier's line, `class X {` (or `:`, or `final`, past macros between),
/// `std::`, `extern "C++"`. A bare `class` isn't one (the kernel's `struct
/// class`), nor `extern "C" {`, which C headers write for C++ to read them,
/// nor what a C header keeps for C++ alone (`#ifdef __cplusplus`). Allocates
/// nothing.
#[must_use]
pub fn reads_as_cpp(text: &[u8]) -> bool {
    let text = &text[..text.len().min(SNIFF_BYTES)];
    // Looked for once rather than on each line, most headers having none.
    let std = memchr::memmem::find(text, b"std::").is_some();
    let mut guards = Guards::default();
    let mut comment = false;
    for line in text.lines() {
        let mut rest = line.trim_start();
        if !comment && rest.first() == Some(&b'#') {
            guards.directive(rest[1..].trim_start());
        } else if !comment
            && guards.cpp == 0
            && ((matches!(rest.first(), Some(b'n' | b't' | b'c' | b'p' | b'e')) && cpp_line(rest))
                || (std && names_std(before_comment(rest).0)))
        {
            return true;
        }
        let directive = !comment && rest.first() == Some(&b'#');
        if !comment && memchr::memchr(b'/', rest).is_none() {
            continue;
        }
        // The line's parts past its comments, and whether one stays open.
        loop {
            if comment {
                let Some(end) = memchr::memmem::find(rest, b"*/") else {
                    break;
                };
                (rest, comment) = (rest[end + 2..].trim_start(), false);
                if !directive
                    && guards.cpp == 0
                    && (cpp_line(rest) || (std && names_std(before_comment(rest).0)))
                {
                    return true;
                }
            }
            match before_comment(rest).1 {
                Some(after) => (rest, comment) = (after, true),
                None => break,
            }
        }
    }
    false
}

/// The code at the start of `line`, to its first comment, and what's past the
/// opening of it when it's a block's.
fn before_comment(line: &[u8]) -> (&[u8], Option<&[u8]>) {
    let mut i = 0;
    while let Some(at) = memchr::memchr2(b'/', b'"', &line[i..]) {
        let at = i + at;
        match (line[at], line.get(at + 1)) {
            (b'/', Some(b'/')) => return (&line[..at], None),
            (b'/', Some(b'*')) => return (&line[..at], Some(&line[at + 2..])),
            (b'"', _) => {
                i = at + 1;
                while line.get(i).is_some_and(|&b| b != b'"') {
                    i += if line[i] == b'\\' { 2 } else { 1 };
                }
                i = (i + 1).min(line.len());
            }
            _ => i = at + 1,
        }
    }
    (line, None)
}

/// Whether `code` names something of C++'s `std`, not in a string.
fn names_std(code: &[u8]) -> bool {
    memchr::memmem::find(code, b"std::").is_some_and(|at| {
        memchr::memchr_iter(b'"', &code[..at])
            .count()
            .is_multiple_of(2)
    })
}

/// The conditionals open at a place in a header, as deep as code has them:
/// past that they only count.
#[derive(Default)]
struct Guards {
    open: [Guard; 32],
    depth: usize,
    /// How many of them are in a branch only C++ reads.
    cpp: usize,
}

#[derive(Clone, Copy, Default)]
struct Guard {
    /// The branch it's in is one only C++ reads.
    cpp: bool,
    /// A branch before it was C's alone, so those past it are C++'s.
    c_taken: bool,
}

impl Guards {
    /// Goes on past a line's preprocessor `directive`, its `#` left off.
    fn directive(&mut self, directive: &[u8]) {
        let word = directive
            .iter()
            .position(|b| !b.is_ascii_alphabetic())
            .unwrap_or(directive.len());
        let (word, condition) = directive.split_at(word);
        match word {
            b"if" | b"ifdef" | b"ifndef" => {
                self.depth += 1;
                self.set(Self::branch(word == b"ifndef", condition));
            }
            b"elif" | b"elifdef" | b"elifndef" => {
                let branch = Self::branch(word == b"elifndef", condition);
                self.set(match self.current() {
                    Guard { c_taken: true, .. } => Guard {
                        cpp: true,
                        c_taken: true,
                    },
                    _ => branch,
                });
            }
            b"else" => {
                let c_taken = self.current().c_taken;
                self.set(Guard {
                    cpp: c_taken,
                    c_taken,
                });
            }
            b"endif" => {
                self.set(Guard::default());
                self.depth = self.depth.saturating_sub(1);
            }
            _ => {}
        }
    }

    /// A branch read on `condition`, or when it fails for an `ifndef`.
    fn branch(unless: bool, condition: &[u8]) -> Guard {
        let Some(at) = memchr::memmem::find(condition, b"__cplusplus") else {
            return Guard::default();
        };
        // `!defined(__cplusplus)`, `!__cplusplus`, `__cplusplus == 0`.
        let before = condition[..at].trim_end_with(|c| c == '(' || c == ' ' || c == '\t');
        let before = before.strip_suffix(b"defined").unwrap_or(before).trim_end();
        let after = condition[at + b"__cplusplus".len()..].trim_start();
        let not = unless || before.ends_with(b"!") || after.starts_with(b"== 0");
        Guard {
            cpp: !not,
            c_taken: not,
        }
    }

    fn current(&self) -> Guard {
        (self.depth.checked_sub(1))
            .and_then(|i| self.open.get(i))
            .copied()
            .unwrap_or_default()
    }

    fn set(&mut self, guard: Guard) {
        if let Some(open) = (self.depth.checked_sub(1)).and_then(|i| self.open.get_mut(i)) {
            self.cpp = self.cpp + usize::from(guard.cpp) - usize::from(open.cpp);
            *open = guard;
        }
    }
}

/// Past a run of names (`a::b`, `EXPORT Name`): whether there was
/// one, and what follows, trimmed.
fn past_names(rest: &[u8], colons: bool) -> (bool, &[u8]) {
    let is_word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let end = (rest.iter())
        .position(|&b| !(is_word(b) || b.is_ascii_whitespace() || (colons && b == b':')))
        .unwrap_or(rest.len());
    (rest[..end].iter().any(|&b| is_word(b)), &rest[end..])
}

/// Whether `line`, trimmed at the start, opens with what only C++ writes.
fn cpp_line(line: &[u8]) -> bool {
    let is_word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    if let Some(rest) = line.strip_prefix(b"namespace") {
        let (_, rest) = past_names(rest, true);
        return rest.first() == Some(&b'{') && !line[9..].first().is_some_and(|&b| is_word(b));
    }
    if let Some(rest) = line.strip_prefix(b"template") {
        return rest.trim_start().first() == Some(&b'<');
    }
    if let Some(rest) = line.strip_prefix(b"class ") {
        let (named, after) = past_names(rest, false);
        let final_ =
            rest.trim_end().ends_with(b" final") || rest.windows(7).any(|w| w == b" final ");
        return named
            && (after.first() == Some(&b'{')
                || (after.first() == Some(&b':') && after.get(1) != Some(&b':'))
                || final_);
    }
    for access in [&b"public:"[..], b"private:", b"protected:"] {
        if let Some(rest) = line.strip_prefix(access) {
            let rest = rest.trim_start();
            return rest.is_empty() || rest.starts_with(b"//") || rest.starts_with(b"/*");
        }
    }
    line.starts_with(b"extern \"C++\"")
}

/// The interpreter named by a `#!` line, skipping `env` and its options,
/// without a trailing version.
fn interpreter(content: &[u8]) -> Option<&[u8]> {
    let line = content.strip_prefix(b"#!")?;
    let line = &line[..line.find_byte(b'\n').unwrap_or(line.len())];
    let mut words = line
        .fields()
        .map(|w| w.rsplit(|&b| b == b'/').next().unwrap_or(w));
    let mut program = words.next()?;
    if program == b"env" {
        program = words.find(|w| !w.starts_with(b"-") && !w.contains(&b'='))?;
    }
    Some(program.trim_end_with(|c| c.is_ascii_digit() || c == '.'))
}

/// Borrowed [`Words`] of `&'static str` expressions. The `const` block is
/// what makes the list static: an array of `Cow`s, which have a destructor,
/// isn't promoted to a static on its own.
macro_rules! words {
    ($($word:expr),* $(,)?) => {
        Cow::Borrowed(const { &[$(Cow::Borrowed($word)),*] })
    };
}

/// Patterns after the Kotlin crate's query. It captures a whole `return …`
/// as a keyword, which would paint the plain identifiers inside it as one;
/// these take that node back and capture only the jump keywords.
const KOTLIN_JUMPS: &str = r#"(jump_expression) @none
["return" "return@" "break" "break@" "continue" "continue@"] @keyword.return
"#;

/// The bundled grammars. Queries that extend another grammar's list the
/// base first: TypeScript's `tree-sitter.json` lists its own query first,
/// which loses JSX tags to JavaScript's catch-all `(identifier) @variable`.
///
/// Scala gets [`Grammar::indentation_is_syntax`], as a Scala 3 block can
/// end by dedenting; the cost is that reindented brace code shows as
/// changed. Make doesn't need it: a recipe line that loses its tab parses
/// as something else, so it shows as changed anyway.
#[expect(
    clippy::too_many_lines,
    reason = "a table with an entry per bundled grammar"
)]
fn builtin() -> [Grammar; 31] {
    let grammar = |name, language: fn() -> tree_sitter::Language| Grammar {
        name: Cow::Borrowed(name),
        file_names: words![],
        extensions: words![],
        interpreters: words![],
        language: LanguageSource::Fn(language),
        highlights: words![],
        scopes: words![],
        tags: words![],
        outline: words![],
        locals: words![],
        indentation_is_syntax: false,
        embeds: None,
    };
    [
        Grammar {
            extensions: words!["astro"],
            highlights: words![
                tree_sitter_javascript::HIGHLIGHT_QUERY,
                tree_sitter_typescript::HIGHLIGHTS_QUERY,
            ],
            scopes: words![
                include_str!("queries/javascript/scopes.scm"),
                include_str!("queries/typescript/scopes.scm")
            ],
            tags: words![
                include_str!("queries/javascript/tags.scm"),
                include_str!("queries/typescript/tags.scm"),
            ],
            outline: words![
                include_str!("queries/javascript/outline.scm"),
                include_str!("queries/typescript/outline.scm"),
            ],
            locals: words![
                include_str!("queries/javascript/locals.scm"),
                include_str!("queries/typescript/locals.scm"),
            ],
            embeds: Some(Embedded {
                language: Cow::Borrowed("typescript"),
                region: astro_script,
            }),
            ..grammar("astro", || {
                tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into()
            })
        },
        Grammar {
            file_names: words![
                "PKGBUILD",
                "APKBUILD",
                ".bashrc",
                ".bash_profile",
                ".profile",
                ".zshrc",
                ".zprofile",
                ".zshenv",
                "bashrc",
                "zshrc",
            ],
            extensions: words!["sh", "bash", "zsh", "ksh", "bats", "ebuild"],
            interpreters: words!["sh", "bash", "zsh", "dash", "ksh", "ash"],
            highlights: words![tree_sitter_bash::HIGHLIGHT_QUERY],
            tags: words![include_str!("queries/bash/tags.scm")],
            locals: words![include_str!("queries/bash/locals.scm")],
            ..grammar("bash", || tree_sitter_bash::LANGUAGE.into())
        },
        Grammar {
            extensions: words!["c", "h"],
            highlights: words![tree_sitter_c::HIGHLIGHT_QUERY],
            scopes: words![include_str!("queries/c/scopes.scm")],
            tags: words![include_str!("queries/c/tags.scm")],
            outline: words![include_str!("queries/c/outline.scm")],
            locals: words![include_str!("queries/c/locals.scm")],
            ..grammar("c", || tree_sitter_c::LANGUAGE.into())
        },
        Grammar {
            extensions: words![
                "cc", "cpp", "cxx", "c++", "hh", "hpp", "hxx", "h++", "ipp", "tpp", "inl",
            ],
            highlights: words![
                tree_sitter_c::HIGHLIGHT_QUERY,
                tree_sitter_cpp::HIGHLIGHT_QUERY,
            ],
            scopes: words![
                include_str!("queries/c/scopes.scm"),
                include_str!("queries/cpp/scopes.scm")
            ],
            tags: words![
                include_str!("queries/cpp/tags.scm"),
                include_str!("queries/c/tags.scm"),
            ],
            outline: words![
                include_str!("queries/cpp/outline.scm"),
                include_str!("queries/c/outline.scm"),
            ],
            locals: words![
                include_str!("queries/c/locals.scm"),
                include_str!("queries/cpp/locals.scm")
            ],
            ..grammar("cpp", || tree_sitter_cpp::LANGUAGE.into())
        },
        Grammar {
            extensions: words!["cs"],
            highlights: words![tree_sitter_c_sharp::HIGHLIGHTS_QUERY],
            tags: words![include_str!("queries/csharp/tags.scm")],
            outline: words![include_str!("queries/csharp/outline.scm")],
            locals: words![include_str!("queries/csharp/locals.scm")],
            ..grammar("csharp", || tree_sitter_c_sharp::LANGUAGE.into())
        },
        Grammar {
            extensions: words!["css"],
            highlights: words![tree_sitter_css::HIGHLIGHTS_QUERY],
            ..grammar("css", || tree_sitter_css::LANGUAGE.into())
        },
        Grammar {
            file_names: words!["Dockerfile", "Containerfile"],
            extensions: words!["dockerfile", "containerfile"],
            highlights: words![tree_sitter_containerfile::HIGHLIGHTS_QUERY],
            ..grammar("dockerfile", || tree_sitter_containerfile::LANGUAGE.into())
        },
        Grammar {
            extensions: words!["ex", "exs"],
            interpreters: words!["elixir"],
            highlights: words![tree_sitter_elixir::HIGHLIGHTS_QUERY],
            tags: words![include_str!("queries/elixir/tags.scm")],
            locals: words![include_str!("queries/elixir/locals.scm")],
            ..grammar("elixir", || tree_sitter_elixir::LANGUAGE.into())
        },
        Grammar {
            extensions: words!["go"],
            highlights: words![tree_sitter_go::HIGHLIGHTS_QUERY],
            scopes: words![include_str!("queries/go/scopes.scm")],
            tags: words![include_str!("queries/go/tags.scm")],
            outline: words![include_str!("queries/go/outline.scm")],
            locals: words![include_str!("queries/go/locals.scm")],
            ..grammar("go", || tree_sitter_go::LANGUAGE.into())
        },
        Grammar {
            extensions: words!["tf", "tfvars", "hcl"],
            highlights: words![include_str!("queries/hcl/highlights.scm")],
            ..grammar("hcl", || tree_sitter_hcl::LANGUAGE.into())
        },
        Grammar {
            extensions: words!["html", "htm", "xhtml"],
            highlights: words![tree_sitter_html::HIGHLIGHTS_QUERY],
            ..grammar("html", || tree_sitter_html::LANGUAGE.into())
        },
        Grammar {
            extensions: words!["java"],
            highlights: words![tree_sitter_java::HIGHLIGHTS_QUERY],
            scopes: words![include_str!("queries/java/scopes.scm")],
            tags: words![include_str!("queries/java/tags.scm")],
            outline: words![include_str!("queries/java/outline.scm")],
            locals: words![include_str!("queries/java/locals.scm")],
            ..grammar("java", || tree_sitter_java::LANGUAGE.into())
        },
        Grammar {
            extensions: words!["js", "mjs", "cjs", "jsx"],
            interpreters: words!["node", "nodejs", "deno", "bun"],
            highlights: words![
                tree_sitter_javascript::HIGHLIGHT_QUERY,
                tree_sitter_javascript::JSX_HIGHLIGHT_QUERY,
            ],
            scopes: words![include_str!("queries/javascript/scopes.scm")],
            tags: words![
                include_str!("queries/javascript/tags.scm"),
                include_str!("queries/javascript/fields.scm"),
            ],
            outline: words![
                include_str!("queries/javascript/outline.scm"),
                include_str!("queries/javascript/outline_fields.scm"),
            ],
            locals: words![
                include_str!("queries/javascript/locals.scm"),
                include_str!("queries/javascript/parameters.scm"),
            ],
            ..grammar("javascript", || tree_sitter_javascript::LANGUAGE.into())
        },
        Grammar {
            extensions: words!["json", "jsonc", "json5", "geojson", "webmanifest"],
            highlights: words![tree_sitter_json::HIGHLIGHTS_QUERY],
            ..grammar("json", || tree_sitter_json::LANGUAGE.into())
        },
        Grammar {
            extensions: words!["kt", "kts"],
            highlights: words![tree_sitter_kotlin_sg::HIGHLIGHTS_QUERY, KOTLIN_JUMPS],
            scopes: words![include_str!("queries/kotlin/scopes.scm")],
            tags: words![include_str!("queries/kotlin/tags.scm")],
            outline: words![include_str!("queries/kotlin/outline.scm")],
            locals: words![include_str!("queries/kotlin/locals.scm")],
            ..grammar("kotlin", || tree_sitter_kotlin_sg::LANGUAGE.into())
        },
        Grammar {
            extensions: words!["lua"],
            interpreters: words!["lua", "luajit"],
            highlights: words![tree_sitter_lua::HIGHLIGHTS_QUERY],
            tags: words![include_str!("queries/lua/tags.scm")],
            locals: words![include_str!("queries/lua/locals.scm")],
            ..grammar("lua", || tree_sitter_lua::LANGUAGE.into())
        },
        Grammar {
            file_names: words!["Makefile", "makefile", "GNUmakefile"],
            extensions: words!["mk"],
            highlights: words![tree_sitter_make::HIGHLIGHTS_QUERY],
            ..grammar("make", || tree_sitter_make::LANGUAGE.into())
        },
        Grammar {
            extensions: words!["md", "markdown", "mdx"],
            highlights: words![tree_sitter_md::HIGHLIGHT_QUERY_BLOCK],
            indentation_is_syntax: true,
            ..grammar("markdown", || tree_sitter_md::LANGUAGE.into())
        },
        Grammar {
            extensions: words!["php"],
            interpreters: words!["php"],
            highlights: words![tree_sitter_php::HIGHLIGHTS_QUERY],
            tags: words![include_str!("queries/php/tags.scm")],
            outline: words![include_str!("queries/php/outline.scm")],
            locals: words![include_str!("queries/php/locals.scm")],
            ..grammar("php", || tree_sitter_php::LANGUAGE_PHP.into())
        },
        Grammar {
            extensions: words!["py", "pyi", "pyw"],
            interpreters: words!["python", "pypy"],
            highlights: words![tree_sitter_python::HIGHLIGHTS_QUERY],
            indentation_is_syntax: true,
            scopes: words![include_str!("queries/python/scopes.scm")],
            tags: words![include_str!("queries/python/tags.scm")],
            locals: words![include_str!("queries/python/locals.scm")],
            ..grammar("python", || tree_sitter_python::LANGUAGE.into())
        },
        Grammar {
            file_names: words!["Gemfile", "Rakefile", "Vagrantfile", "Podfile", "Brewfile"],
            extensions: words!["rb", "rake", "gemspec", "ru"],
            interpreters: words!["ruby"],
            highlights: words![tree_sitter_ruby::HIGHLIGHTS_QUERY],
            tags: words![include_str!("queries/ruby/tags.scm")],
            locals: words![include_str!("queries/ruby/locals.scm")],
            ..grammar("ruby", || tree_sitter_ruby::LANGUAGE.into())
        },
        Grammar {
            extensions: words!["rs"],
            highlights: words![tree_sitter_rust::HIGHLIGHTS_QUERY],
            scopes: words![include_str!("queries/rust/scopes.scm")],
            tags: words![include_str!("queries/rust/tags.scm")],
            outline: words![include_str!("queries/rust/outline.scm")],
            locals: words![include_str!("queries/rust/locals.scm")],
            ..grammar("rust", || tree_sitter_rust::LANGUAGE.into())
        },
        Grammar {
            extensions: words!["scala", "sc", "sbt"],
            highlights: words![tree_sitter_scala::HIGHLIGHTS_QUERY],
            tags: words![include_str!("queries/scala/tags.scm")],
            locals: words![include_str!("queries/scala/locals.scm")],
            indentation_is_syntax: true,
            ..grammar("scala", || tree_sitter_scala::LANGUAGE.into())
        },
        Grammar {
            extensions: words!["sql"],
            highlights: words![tree_sitter_sequel::HIGHLIGHTS_QUERY],
            ..grammar("sql", || tree_sitter_sequel::LANGUAGE.into())
        },
        Grammar {
            extensions: words!["swift"],
            highlights: words![tree_sitter_swift::HIGHLIGHTS_QUERY],
            scopes: words![include_str!("queries/swift/scopes.scm")],
            tags: words![include_str!("queries/swift/tags.scm")],
            outline: words![include_str!("queries/swift/outline.scm")],
            locals: words![include_str!("queries/swift/locals.scm")],
            ..grammar("swift", || tree_sitter_swift::LANGUAGE.into())
        },
        Grammar {
            file_names: words!["Cargo.lock", "Pipfile", "poetry.lock", "uv.lock"],
            extensions: words!["toml"],
            highlights: words![tree_sitter_toml_ng::HIGHLIGHTS_QUERY],
            ..grammar("toml", || tree_sitter_toml_ng::LANGUAGE.into())
        },
        Grammar {
            extensions: words!["tsx"],
            highlights: words![
                tree_sitter_javascript::HIGHLIGHT_QUERY,
                tree_sitter_javascript::JSX_HIGHLIGHT_QUERY,
                tree_sitter_typescript::HIGHLIGHTS_QUERY,
            ],
            scopes: words![
                include_str!("queries/javascript/scopes.scm"),
                include_str!("queries/typescript/scopes.scm")
            ],
            tags: words![
                include_str!("queries/javascript/tags.scm"),
                include_str!("queries/typescript/tags.scm"),
            ],
            outline: words![
                include_str!("queries/javascript/outline.scm"),
                include_str!("queries/typescript/outline.scm"),
            ],
            locals: words![
                include_str!("queries/javascript/locals.scm"),
                include_str!("queries/typescript/locals.scm"),
            ],
            ..grammar("tsx", || tree_sitter_typescript::LANGUAGE_TSX.into())
        },
        Grammar {
            extensions: words!["ts", "mts", "cts"],
            highlights: words![
                tree_sitter_javascript::HIGHLIGHT_QUERY,
                tree_sitter_typescript::HIGHLIGHTS_QUERY,
            ],
            scopes: words![
                include_str!("queries/javascript/scopes.scm"),
                include_str!("queries/typescript/scopes.scm")
            ],
            tags: words![
                include_str!("queries/javascript/tags.scm"),
                include_str!("queries/typescript/tags.scm"),
            ],
            outline: words![
                include_str!("queries/javascript/outline.scm"),
                include_str!("queries/typescript/outline.scm"),
            ],
            locals: words![
                include_str!("queries/javascript/locals.scm"),
                include_str!("queries/typescript/locals.scm"),
            ],
            ..grammar("typescript", || {
                tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into()
            })
        },
        Grammar {
            extensions: words!["xml", "xsd", "xsl", "svg", "plist"],
            highlights: words![tree_sitter_xml::XML_HIGHLIGHT_QUERY],
            ..grammar("xml", || tree_sitter_xml::LANGUAGE_XML.into())
        },
        Grammar {
            extensions: words!["yml", "yaml"],
            highlights: words![tree_sitter_yaml::HIGHLIGHTS_QUERY],
            indentation_is_syntax: true,
            ..grammar("yaml", || tree_sitter_yaml::LANGUAGE.into())
        },
        Grammar {
            extensions: words!["zig", "zon"],
            highlights: words![tree_sitter_zig::HIGHLIGHTS_QUERY],
            tags: words![include_str!("queries/zig/tags.scm")],
            outline: words![include_str!("queries/zig/outline.scm")],
            locals: words![include_str!("queries/zig/locals.scm")],
            ..grammar("zig", || tree_sitter_zig::LANGUAGE.into())
        },
    ]
}
