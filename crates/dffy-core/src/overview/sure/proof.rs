//! Which kinds are facts, in which languages: those whose places were read
//! one by one in real changes, at most one in fifty of them wrong.
//! Elsewhere they're worth a look.
//!
//! To prove a kind in a language, run it over a few hundred commits of
//! public code and read about 50 places, or all there are. Then add the
//! language to its row of [`PROVEN`].

use super::Kind;

/// Where a kind is a fact.
#[derive(Debug, Clone, Copy)]
enum In {
    /// What it says is there as it's read, whatever the language: its
    /// fixtures are enough.
    All,
    /// In these languages, as [`family`] has them.
    Only(&'static [&'static str]),
}

/// A file that a test's answer is held to, as a language.
pub(super) const ANSWER: &str = "answer";

/// The languages that most of what code can do is proven in.
const POWERS: &[&str] = &["go", "python", "rust", "typescript"];

/// A kind that has no row is worth a look.
const PROVEN: &[(Kind, In)] = &[
    (Kind::TestRemoved, In::Only(&["go", "typescript"])),
    (
        Kind::TestAdded,
        In::Only(&["go", "python", "ruby", "rust", "typescript"]),
    ),
    (
        Kind::AnswerChanged,
        In::Only(&[ANSWER, "go", "python", "rust", "typescript"]),
    ),
    (Kind::Dropped, In::All),
    (Kind::RowsDeleted, In::All),
    (Kind::TableChanged, In::All),
    (Kind::TableAdded, In::All),
    (Kind::Secret, In::All),
    (Kind::HostFirst, In::Only(&["go", "rust", "typescript"])),
    (Kind::Host, In::Only(&["go", "rust", "typescript"])),
    (Kind::SettingFirst, In::Only(POWERS)),
    (Kind::Setting, In::Only(POWERS)),
    (Kind::ProgramFirst, In::Only(POWERS)),
    (Kind::Program, In::Only(POWERS)),
    (Kind::ProgramBuilt, In::Only(POWERS)),
    (Kind::Shell, In::Only(&["python", "typescript"])),
    (Kind::FileWritten, In::Only(POWERS)),
    (Kind::FileDeleted, In::Only(POWERS)),
    (Kind::PermissionChanged, In::Only(POWERS)),
    (Kind::TextRun, In::Only(&["python", "typescript"])),
    (
        Kind::HtmlUnescaped,
        In::Only(&["go", "python", "typescript"]),
    ),
    (Kind::SafetyOffFirst, In::Only(POWERS)),
    (Kind::SafetyOff, In::Only(POWERS)),
    (Kind::SqlJoined, In::Only(POWERS)),
    (Kind::RouteAdded, In::Only(POWERS)),
    (Kind::Listens, In::Only(&["go", "typescript"])),
    (Kind::CookieSet, In::Only(&["go", "python", "typescript"])),
    (Kind::Background, In::Only(POWERS)),
    (Kind::Timed, In::Only(&["go", "rust", "typescript"])),
    (Kind::DependencyAdded, In::All),
    (Kind::DependencyRemoved, In::All),
    (Kind::DependencyMoved, In::All),
    (Kind::Copied, In::All),
    (Kind::ErrorDropped, In::Only(&["go", "typescript"])),
    (
        Kind::Silenced,
        In::Only(&["go", "python", "rust", "typescript"]),
    ),
    (
        Kind::SilencedInTests,
        In::Only(&["go", "python", "rust", "typescript"]),
    ),
    (Kind::Todo, In::Only(&["c", "go", "rust", "typescript"])),
];

/// Whether `kind` is a fact in a file in `language`.
pub(super) fn is_sure(kind: Kind, language: &str) -> bool {
    let row = PROVEN.iter().find(|(of, _)| *of == kind);
    row.is_some_and(|(_, proven)| match proven {
        In::All => true,
        In::Only(languages) => languages.contains(&family(language)),
    })
}

/// `language`, or the one that's read as it is.
fn family(language: &str) -> &str {
    match language {
        "javascript" | "tsx" => "typescript",
        language => language,
    }
}
