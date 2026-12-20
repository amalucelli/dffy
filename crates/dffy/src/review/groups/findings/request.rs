//! What a reviewer is asked, in words any agent that reads code can follow:
//! what to check, that it reports and changes nothing, and how it gives back
//! what it found. `dffy agents show` has the same words, for a review that
//! dffy didn't ask for.

use super::super::summary::request::Review;
use super::checks::Wanted;
use crate::review::finding::Check;

/// What each of the five checks asks, by its name.
pub(crate) fn asks(check: &Check) -> &str {
    match check {
        Check::Wrong => "does it do what was asked, in every case that can happen?",
        Check::Unsafe => "can someone reach, change or lose what they shouldn't?",
        Check::Slow => "is there work that grows with the data, or a wait that needn't be there?",
        Check::Untested => "what new behavior could break with no test noticing?",
        Check::Simpler => {
            "what can go: dead code, an abstraction with one user, a copy of what the repository \
             has already, an option nobody sets?"
        }
        Check::Other(name) => name,
    }
}

/// These, a line each.
pub(crate) fn says_checks(checks: &[Check]) -> String {
    let each = checks
        .iter()
        .map(|of| format!("- `{}`: {}\n", of.name(), asks(of)));
    each.collect()
}

/// What's worth reporting.
pub(crate) const SAYS_SURE: &str = "\
- Few and sure beats many: report what you'd stand behind, at most ten. Follow each to the code that shows it before you report it.
- Only what this change brings or leaves broken. Leave out style, naming and formatting: linters say those.
- Say it in plain words, for someone who hasn't read the code: what's wrong, then what happens because of it.
- Change nothing: no file, no commit, no comment on a code host. The user picks what's fixed.
";

/// How a finding is given.
pub(crate) const SAYS_LINES: &str = r#"
A problem:

{"path":"src/orders.py","start":12,"end":14,"check":"wrong","says":"An order cancelled twice is paid back twice.","because":"The shop loses the money.","harm":"loses","known":"ran"}

- `path`, `start` and `end`: lines of the change, in or near what changes, as the file is after it. With `"side":"old"`, as it was before.
- `check`: one of the names above, or a short one of your own.
- `says`: what's wrong, in a sentence of at most 200 characters. `because`: what happens because of it, in at most 400.
- `harm`: `loses` when it loses work or crashes, `wrong`, or `minor`.
- `known`: `ran` when you ran the code and saw it, `traced` when you followed the code to it, `suspects` when neither.
"#;

/// How what was asked for is, by a reviewer that knows what that was.
pub(crate) const SAYS_ASKED: &str = r#"
Something that was asked for:

{"asked":"Pay back a cancelled order","state":"part","missing":"An order paid by card isn't paid back.","path":"src/orders.py","start":8,"end":10}

- `asked`: one thing in few words, the asker's own where they fit, and a listed one as it's listed. At most eight, what matters most first. Leave out what a later request took back, and what asks for no change. When you aren't told what was asked, go by what the description says the change is for, or without one by its commits.
- `state`: `done`, `part`, `missing`, or `extra` for something large that the change does and nobody asked for.
- `missing`: what's still to do of what's done in `part`.
- `path`, `start` and `end`: the lines that do it, as of a problem. What's `missing` has none. What has none in the change is shown as not found.
"#;

const REPORTS: &str = "\
Review this change to a program for the person who decides whether it goes in. You didn't write it, and a machine may have. Find what's wrong with it and report that. Change nothing, whatever else you're asked: they pick what's fixed.

";

const OWN: &str = "\
What to review it for is above. Do that on the change below, report what it finds in the way said here, and change nothing, even where it says to fix as it goes.

";

const HOW: &str = "\
How to go about it:

- What changes in the files to read is at the end, every line with its number. Read that before you open anything, then open what calls it, what it calls and its tests, as far as you need to be sure. Open several files at once when your tools let you.
- Files listed to open aren't there. Open each of them and read what changes in it.
";

const END: &str = "\
Review the change now. End your answer with what you found as JSON, one object a line, with nothing after it: those lines are all that's read of it.
";

const NOTHING: &str = "
With nothing to report, end with this line alone:

{\"findings\":[]}
";

/// The whole of what's asked for `wanted`, around what dffy tells of the
/// change.
pub(in crate::review::groups) fn review(wanted: &Wanted) -> Review {
    let mut top = String::new();
    if let Some(says) = &wanted.says {
        top.push_str(says.trim());
        top.push_str("\n\n");
        top.push_str(OWN);
    } else {
        top.push_str(REPORTS);
        top.push_str(match wanted.checks.len() {
            1 => "Look for this alone, and leave out the rest:\n\n",
            _ => "What to look for:\n\n",
        });
        top.push_str(&says_checks(&wanted.checks));
        top.push('\n');
    }
    top.push_str(HOW);
    top.push_str(SAYS_SURE);
    top.push('\n');
    let mut end = format!("{END}{SAYS_LINES}");
    if wanted.answers_asked() {
        end.push_str(SAYS_ASKED);
    }
    end.push_str(NOTHING);
    Review { top, end }
}

/// The line that a session is handed to check `wanted` of the change that
/// `command` gives findings of, which it reads on stdin, with `some` files
/// alone when the command names those, and what was `left` to do of what was
/// asked for. The command is last, as a name may end in a dot.
pub(crate) fn handed(wanted: &Wanted, (some, left): (bool, &[String]), command: &str) -> String {
    let what = if let Some(says) = &wanted.says {
        let says = says.split_whitespace().collect::<Vec<_>>().join(" ");
        format!(
            "{says} · Do that on the change dffy shows, report what it finds and change nothing, even where it says to fix as it goes."
        )
    } else {
        let names: Vec<&str> = wanted.checks.iter().map(Check::name).collect();
        format!(
            "Review the change dffy shows for what's {}, report what you find and change nothing.",
            names.join(", ")
        )
    };
    let some = if some {
        " Review only the files after -- in the command below."
    } else {
        ""
    };
    let left = if left.is_empty() {
        String::new()
    } else {
        let left: Vec<String> = left.iter().map(|of| format!("\"{of}\"")).collect();
        format!(
            " An earlier review says this was asked for and not done yet, in its words: {}. Say of each whether these files do it now.",
            left.join(", ")
        )
    };
    format!(
        "{what}{some}{left} Read \"Review a change\" in dffy agents show, and give what you found with this command as it is, with your name in it, which reads it on stdin: {command}"
    )
}
