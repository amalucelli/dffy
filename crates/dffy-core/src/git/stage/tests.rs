use std::path::Path;

use super::*;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git").arg("-C").arg(dir).args(args).output();
    let out = out.expect("git runs");
    assert!(out.status.success(), "git {args:?}: {out:?}");
    String::from_utf8(out.stdout).expect("utf-8")
}

/// With the index changed right before git writes a patch, lines like those
/// around its own don't have it go elsewhere: it goes in at its place, as with
/// more lines after all it knows of, or not at all.
#[test]
fn a_patch_goes_in_at_its_place_or_not_at_all() {
    let block = "1\n2\n3\n4\n";
    let of = |text: &str| Some((Text::new(text.as_bytes().to_vec()), Mode::File));
    let (two, four) = (block.repeat(2), block.repeat(4));
    let now = format!("{two}new\n{two}");
    let (was, now) = (of(&four), of(&now));
    let hunks = whole(text(&was), text(&now));
    let patch = build(b"f".as_bstr(), &was, &now, &hunks);
    let gone_in = format!("{two}new\n{two}");
    for (index, then) in [
        (four.clone(), Some(gone_in.clone())),
        (format!("{four}{block}"), Some(format!("{gone_in}{block}"))),
        (format!("0\n{four}"), None),
        (format!("1\n2\n{four}"), None),
        (block.repeat(3), None),
        (four.replacen('4', "four", 1), None),
    ] {
        let dir = tempfile::tempdir().expect("tempdir");
        let d = dir.path();
        git(d, &["init", "-q"]);
        std::fs::write(d.join("f"), &index).expect("write");
        git(d, &["add", "f"]);
        assert_eq!(git_apply(d, &patch).is_ok(), then.is_some(), "{index:?}");
        assert_eq!(git(d, &["show", ":f"]), then.unwrap_or(index));
    }
}
