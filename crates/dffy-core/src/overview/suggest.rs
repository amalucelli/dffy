//! What a change is worth checking for, by what's plain from it: no agent is
//! asked, and no word in a name counts. Each rule is a row of [`RULES`].

use gix::bstr::ByteSlice as _;

use super::sure::{Kind, Sure};
use super::{File, keeps_secrets};

/// What a change can be checked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Check {
    /// Whether someone can reach, change or lose what they shouldn't.
    Unsafe,
    /// What could break with no test noticing.
    Untested,
    /// What can go.
    Simpler,
    /// All there is.
    Everything,
}

/// What a check is suggested for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Cause {
    /// A migration changes what's stored.
    Migration,
    /// Code changes who may use a file.
    Permission,
    /// Code talks to a host that no other code does.
    Host,
    /// A file that a tool keeps credentials in changes, or a key is written
    /// out.
    Credentials,
    /// A package is depended on that wasn't.
    Dependency,
    /// A test is gone or isn't run, or checks less.
    Tests,
    /// No test names a new function.
    Untested,
    /// A new function is another's copy, word for word.
    Copied,
    /// Nothing uses some new code.
    Unused,
    /// It's more than is read at once.
    Large,
}

/// What each kind of fact is worth checking a change for, and why. Those that
/// are not `firm` say nothing of a small change, where whoever reads it sees
/// them.
const RULES: &[(Kind, Cause, Check, bool)] = &[
    (Kind::Dropped, Cause::Migration, Check::Unsafe, true),
    (Kind::RowsDeleted, Cause::Migration, Check::Unsafe, true),
    (Kind::TableChanged, Cause::Migration, Check::Unsafe, true),
    (Kind::TableAdded, Cause::Migration, Check::Unsafe, true),
    (
        Kind::PermissionChanged,
        Cause::Permission,
        Check::Unsafe,
        true,
    ),
    (Kind::HostFirst, Cause::Host, Check::Unsafe, true),
    (Kind::Secret, Cause::Credentials, Check::Unsafe, true),
    (
        Kind::DependencyAdded,
        Cause::Dependency,
        Check::Unsafe,
        true,
    ),
    (Kind::TestRemoved, Cause::Tests, Check::Untested, true),
    (Kind::TestSkipped, Cause::Tests, Check::Untested, true),
    (Kind::TestFocused, Cause::Tests, Check::Untested, true),
    (Kind::AssertionRemoved, Cause::Tests, Check::Untested, true),
    (Kind::Untested, Cause::Untested, Check::Untested, false),
    (Kind::Copied, Cause::Copied, Check::Simpler, false),
    (Kind::Unused, Cause::Unused, Check::Simpler, false),
];

/// The most files a small change has.
const SMALL: usize = 3;

/// How many of the three checks have a reason when everything is checked.
const ALL: usize = 3;

/// The check suggested for a change of `files` that `sure` says this of, and
/// what for, what it's checked for first; `large` when it's more than is
/// read at once. `None` where nothing in it is worth one.
pub fn suggest<'a>(
    sure: &Sure,
    files: impl Iterator<Item = &'a File>,
    large: bool,
) -> Option<(Check, Vec<Cause>)> {
    let mut n = 0;
    let mut secrets = false;
    for file in files {
        n += 1;
        secrets = secrets || keeps_secrets(file.path.as_bstr(), None);
    }
    let seen = |kind: Kind| (sure.facts.iter().chain(&sure.look)).any(|fact| fact.kind == kind);
    let rules = RULES
        .iter()
        .filter(|(kind, _, _, firm)| (*firm || n > SMALL) && seen(*kind));
    let mut why: Vec<(Check, Cause)> = rules.map(|&(_, why, check, _)| (check, why)).collect();
    why.extend(secrets.then_some((Check::Unsafe, Cause::Credentials)));
    why.sort_unstable();
    why.dedup();
    let mut checks: Vec<Check> = why.iter().map(|&(check, _)| check).collect();
    checks.dedup();
    let because = why.into_iter().map(|(_, why)| why);
    if large {
        let all = std::iter::once(Cause::Large).chain(because);
        return Some((Check::Everything, all.collect()));
    }
    let check = match checks[..] {
        [] => return None,
        [first, ..] if checks.len() < ALL => first,
        _ => Check::Everything,
    };
    Some((check, because.collect()))
}

#[cfg(test)]
mod tests {
    use super::super::sure::{Fact, Seen};
    use super::*;
    use crate::git::Stat;
    use crate::outline::tests::{GRAMMARS, diff};
    use crate::view::Side;

    fn files(paths: &[&str]) -> Vec<File> {
        let file = |path: &&str| File::new(&diff(path, "", "").change, &Stat::default(), &GRAMMARS);
        paths.iter().map(file).collect()
    }

    fn sure(kinds: &[Kind]) -> Sure {
        let fact = |&kind: &Kind| Fact {
            kind,
            places: vec![Seen {
                path: "a.rs".into(),
                side: Side::New,
                lines: 0..1,
                text: "".into(),
                about: None,
            }],
        };
        Sure {
            facts: kinds.iter().map(fact).collect(),
            ..Sure::default()
        }
    }

    const FOUR: [&str; 4] = ["a.rs", "b.rs", "c.rs", "d.rs"];

    /// Each row of the table suggests its check, for its reason.
    #[test]
    fn each_fact_suggests_its_check() {
        let four = files(&FOUR);
        for &(kind, why, check, firm) in RULES {
            let told = suggest(&sure(&[kind]), four.iter(), false);
            assert_eq!(told, Some((check, vec![why])), "{kind:?}");
            let small = suggest(&sure(&[kind]), four.iter().take(SMALL), false);
            assert_eq!(small.is_some(), firm, "{kind:?} in a small change");
        }
        let with_env = files(&["a.rs", "deploy/.env"]);
        assert_eq!(
            suggest(&Sure::default(), with_env.iter(), false),
            Some((Check::Unsafe, vec![Cause::Credentials]))
        );
    }

    /// Several say the check that matters most and every reason, a reason
    /// for each of the three or a change too large to read at once says
    /// everything, and nothing seen says nothing.
    #[test]
    fn facts_together() {
        let four = files(&FOUR);
        let both = [Kind::HostFirst, Kind::Untested, Kind::Unused];
        assert_eq!(
            suggest(&sure(&both[..2]), four.iter(), false),
            Some((Check::Unsafe, vec![Cause::Host, Cause::Untested]))
        );
        let all = suggest(&sure(&both), four.iter(), false);
        assert_eq!(all.expect("suggests").0, Check::Everything);
        assert_eq!(
            suggest(&Sure::default(), four.iter(), true),
            Some((Check::Everything, vec![Cause::Large]))
        );
        assert_eq!(suggest(&sure(&[Kind::TestAdded]), four.iter(), false), None);
    }
}
