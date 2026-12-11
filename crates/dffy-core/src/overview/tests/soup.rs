//! Whatever the text of a file is, reading it never panics: a panic aborts
//! dffy. Each language's own text with edits, and its words in any order.

use super::*;
use crate::git::FileDiff;
use crate::navigate::Manifest;
use crate::outline::tests::{GRAMMARS, diff, renamed};
use crate::outline::{Mentions, Outline};

macro_rules! fixture {
    ($name:literal) => {
        include_str!(concat!("../../highlight/tags/fixtures/fixture.", $name))
    };
}

/// A file of each kind that's read: code, code of tests, manifests, and what
/// checks the code. `@` stands for the folder it's in.
const FILES: &[(&str, &str)] = &[
    ("a.cpp", fixture!("cpp")),
    ("A.cs", fixture!("cs")),
    ("a.ex", fixture!("ex")),
    ("a.go", fixture!("go")),
    ("A.java", fixture!("java")),
    ("a.js", fixture!("js")),
    ("a.kt", fixture!("kt")),
    ("a.lua", fixture!("lua")),
    ("a.php", fixture!("php")),
    ("a.py", fixture!("py")),
    ("a.rb", fixture!("rb")),
    ("a.scala", fixture!("scala")),
    ("a.sh", fixture!("sh")),
    ("a.swift", fixture!("swift")),
    ("a.ts", fixture!("ts")),
    ("a.tsx", fixture!("ts")),
    ("a.zig", fixture!("zig")),
    (
        "a.rs",
        "use a::{b, c as d};\n\n/// Says.\n#[inline]\npub(crate) fn f<T: A>(&mut self, a: u8, b: Vec<T>) -> Result<u8, E> {\n    let x = b?.c().unwrap();\n    if x != 1 {\n        todo!(\"{}\", y.unwrap());\n    }\n    // TODO: more\n    // let a = b;\n    // c(d);\n    // e(f);\n    Ok(x)\n}\n\npub enum B { C(u8), D { e: u8 } }\n\nimpl<T> A for B<T> {\n    const C: u8 = 1;\n    fn g(self) {}\n}\n\nmacro_rules! m { ($a:expr) => { $a } }\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n\n    #[tokio::test(flavor = \"multi_thread\")]\n    #[ignore]\n    async fn a() {\n        let a = b(1);\n        assert!(!(a == 1));\n        assert_eq!(a.c(), [\"d\", \"e\"], \"says {}\", f);\n        assert!(matches!(a, Some(1)));\n    }\n\n    #[rstest]\n    #[case(1, 2)]\n    fn b(#[case] c: u8) {}\n\n    proptest! {\n        #[test]\n        fn c(a in 0..1) { prop_assert!(a < 1); }\n    }\n}\n",
    ),
    // What code can do.
    (
        "b.go",
        "package a\n\nimport \"net/http\"\n\nconst apiURL = \"https://api.b.io:80/c\"\n\nfunc d(r chi.Router) {\n\te := os.Getenv(\"E_F\")\n\texec.Command(\"sh\", \"-c\", e)\n\tr.Get(\"/g\", h)\n\tq := fmt.Sprintf(\"SELECT %s FROM i\", \"j\"+k)\n\tl := &tls.Config{InsecureSkipVerify: true}\n\ttoken := \"ghp_Ab3dE6gH9jK2mN5pQ8rT1vW4xY7zB0cD3fG6\"\n\tgo m()\n}\n",
    ),
    (
        "b.ts",
        "import { spawn } from 'child_process';\nconst { A, B: c } = process.env;\nawait fetch(`https://api.b.io/${c}`);\nspawn('git', [d], { shell: true });\nquery(`SELECT * FROM ${e} WHERE f = ` + g);\napp.get('/h', i);\nj.innerHTML = k;\n@Get('/l')\nconst apiKey = { secret: \"Ab3dE6gH9jK2mN5pQ8rT1vW4\" };\n",
    ),
    (
        "b.py",
        "a = os.environ.get(\"A_B\", \"https://api.b.io\")\nsubprocess.run([\"git\", c], shell=True)\nd.execute(f\"SELECT {e} FROM f\" % (g,))\n@app.get(\"/h\")\ndef i():\n    with open(j, \"w\") as k:\n        eval(l)\n    api_key = \"-----BEGIN PRIVATE KEY-----\"\n",
    ),
    (
        "b.rs",
        "fn a() {\n    let b = std::env::var(\"B_C\");\n    std::process::Command::new(\"git\").arg(\"-c\");\n    unsafe { d() };\n    e(format!(\"SELECT {} FROM {F}\", g));\n    router.route(\"/h\", get(i));\n}\n\n#[arg(env = \"J_K\")]\nstruct L;\n",
    ),
    (
        "a.c",
        "#include <a.h>\n\n#pragma GCC diagnostic ignored \"-Wx\"\nstatic int a __attribute__((x));\n\nstruct b { int c; };\n\nstatic void t(struct kunit *test)\n{\n\tBUG_ON(a);\n\tKUNIT_EXPECT_EQ(test, b(1), 2);\n}\nstruct kunit_case c[] = { KUNIT_CASE(t) };\n",
    ),
    (
        "@/a_test.go",
        "package a\n\nimport \"testing\"\n\nfunc TestA(t *testing.T) {\n\tt.Parallel()\n\tfor _, tt := range []struct{ a string; b int }{\n\t\t{\"a\", 1},\n\t\t{a: \"b\", b: 2},\n\t} {\n\t\tt.Run(tt.a, func(t *testing.T) {\n\t\t\tif !(f(tt.a) == tt.b) {\n\t\t\t\tt.Fatal(\"x\")\n\t\t\t}\n\t\t\tassert.Equal(t, 1, g(), \"says\")\n\t\t\t_ = h()\n\t\t})\n\t}\n}\n\nfunc (s *S) TestB() {\n\ts.Require().NoError(x)\n}\n\nvar _ = Describe(\"a\", func() {\n\tIt(\"b\", func() { Expect(c).To(Equal(1)) })\n})\n",
    ),
    (
        "@/a.test.ts",
        "describe('a', () => {\n  it.each([[1, 2], [3, 4]])('b %s', async (c, d) => {\n    expect(await e(c)).not.toBe(d);\n    assert.equal(x, 1, 'msg');\n  });\n  test.only(`f ${g}`, function () {\n    // @ts-ignore\n    expect(!(a === b)).toBe(true);\n    h().catch(() => {});\n  });\n  test(fn.name, () => {});\n  it.todo('i');\n});\nDeno.test({ name: 'j', fn() {} });\n",
    ),
    (
        "@/test_a.py",
        "import pytest\n\n@pytest.mark.parametrize('a', [\n    (1, 2),\n])\ndef test_a(a):\n    assert not (a == 1), \"says\"\n    with pytest.raises(E):\n        f()\n\nclass TestB(unittest.TestCase):\n    @unittest.skip('x')\n    def test_c(self):\n        self.assertEqual(x, 1, 'msg')\n        try:\n            g()\n        except Exception:\n            pass\n",
    ),
    (
        "@/a_test.cc",
        "TEST(A, B) {\n  EXPECT_EQ(a(1), 2) << \"says\";\n  ASSERT_TRUE(!(b));\n}\n\nTYPED_TEST(A, C) {\n  GTEST_SKIP();\n}\n",
    ),
    (
        "@/a_spec.rb",
        "describe 'a' do\n  it 'b' do\n    skip 'x' if y\n    expect(c).not_to eq(1)\n  end\nend\n",
    ),
    (
        "db/migrations/1.sql",
        "CREATE TABLE a (id INT);\nALTER TABLE a DROP COLUMN b;\nDELETE FROM a WHERE b = 1;\n-- +goose Down\nDROP TABLE a;\n",
    ),
    (
        ".github/workflows/a.yml",
        "jobs:\n  a:\n    steps:\n      - uses: a/b@v4\n      - name: Lint\n        run: |\n          cargo clippy || true\n        continue-on-error: true\n",
    ),
    ("src/snapshots/a.snap", "---\nsource: a.rs\n---\none\ntwo\n"),
    ("Makefile", "test:\n\tcargo test || true\n"),
    (
        "tsconfig.json",
        "{\n  \"strict\": true,\n  \"skipLibCheck\": true\n}\n",
    ),
    (
        "Cargo.toml",
        "[package]\nname = \"a\"\n\n[dependencies]\nb = \"1\"\nc = { version = \"2\", path = \"../c\" }\nd.workspace = true\n\n[dependencies.e]\nversion = \"3\"\npath = \"f\"\n\n[target.'cfg(unix)'.dev-dependencies]\ng = \"0.1\"\n\n[lints.rust]\nh = \"allow\"\n",
    ),
    (
        "package.json",
        "{\n  \"name\": \"a\",\n  \"dependencies\": {\n    \"b\": \"^1.0.0\",\n    \"c\": \"workspace:*\"\n  },\n  \"branches\": 80\n}\n",
    ),
    (
        "composer.json",
        "{\n  \"require\": {\n    \"php\": \"^8\",\n    \"a/b\": \"^2.0\"\n  }\n}\n",
    ),
    (
        "go.mod",
        "module x.y/a\n\nrequire (\n\tx.y/b/v2 v2.1.0\n\tx.y/c v1.0.0 // indirect\n)\n\nrequire x.y/d v0.1.0\n",
    ),
    (
        "requirements.txt",
        "# a\nb_c[x]>=2.0 ; python_version > \"3\"\n-r more.txt\nd==1.0\n",
    ),
    (
        "pyproject.toml",
        "[project]\nname = \"a\"\ndependencies = [\n  \"b>=2\",\n]\n\n[tool.poetry.dependencies]\npython = \"^3\"\nc = \"^1.0\"\n\n[tool.ruff]\nignore = [\n  \"E1\",\n]\n\n[tool.coverage.report]\nfail_under = 90\n",
    ),
    (
        "Gemfile",
        "source \"x\"\ngem \"a\", \"~> 2.0\"\ngem 'b', path: 'c'\n",
    ),
    (
        "a.gemspec",
        "Gem::Specification.new do |s|\n  s.add_dependency \"a\", \"1\"\nend\n",
    ),
    (
        "pom.xml",
        "<project>\n<dependency>\n<groupId>a</groupId>\n<artifactId>b</artifactId>\n<version>2.0</version>\n</dependency>\n</project>\n",
    ),
    (
        "build.gradle.kts",
        "dependencies {\n  implementation(\"a:b:2.0\")\n  testImplementation(libs.c)\n}\n",
    ),
];

/// What breaks a reader's idea of the text: half of something, and text that
/// isn't ASCII.
const ODD: &[&str] = &[
    "",
    "\n",
    "\r\n",
    "\t",
    " ",
    "(",
    ")",
    "[",
    "]",
    "{",
    "}",
    "<",
    ">",
    "!",
    "!!",
    "\"",
    "'",
    "`",
    "\\",
    "=",
    ":=",
    "::",
    ":",
    ".",
    "..",
    ",",
    ";",
    "#",
    "#[",
    "@",
    "/",
    "//",
    "/*",
    "*/",
    "-",
    "--",
    "->",
    "=>",
    "*",
    "&",
    "|",
    "||",
    "?",
    "$",
    "${",
    "%",
    "_",
    "0",
    "1.",
    "é",
    "…",
    "\u{feff}",
    "\u{0}",
    "名",
    "if",
    "if !(",
    "not",
    "fn",
    "func",
    "def",
    "test",
    "it(",
    "assert(",
    "expect(",
    "assert",
    "TEST(",
    "TODO",
    "[dependencies.]",
    "version = \"1\"",
    "\"\"\"",
    "<<<<<<< a",
    "=======",
];

/// `text` in words, what's between them, and line breaks.
fn words(text: &str) -> Vec<&str> {
    let class = |c: char| match c {
        '\n' => 0,
        c if c.is_alphanumeric() || c == '_' => 1,
        c if c.is_whitespace() => 2,
        _ => 3,
    };
    let mut out = Vec::new();
    let mut start = 0;
    let mut last = None;
    for (at, c) in text.char_indices() {
        let of = class(c);
        if last.is_some_and(|last| last != of || matches!(of, 0 | 3)) {
            out.push(&text[start..at]);
            start = at;
        }
        last = Some(of);
    }
    out.push(&text[start..]);
    out
}

/// `text` with some edits, each of a kind at two places of it.
fn edited(text: &str, edits: &[(u8, usize, usize)]) -> String {
    let mut all = words(text);
    for &(edit, a, b) in edits {
        let len = all.len().max(1);
        let (at, to) = (a % len, b % len);
        match edit {
            _ if all.is_empty() => all.push(ODD[b % ODD.len()]),
            0 => drop(all.remove(at)),
            1 => all.insert(at, all[to]),
            2 => all.swap(at, to),
            3 => all[at] = ODD[b % ODD.len()],
            4 => all.insert(at, ODD[b % ODD.len()]),
            5 => drop(all.drain(at..(at + b % 20).min(len))),
            6 => all.truncate(at.max(1)),
            7 => drop(all.drain(..at)),
            // To the end of its line, or of what it's in.
            8 => {
                let end = all[at..].iter().position(|word| *word == "\n");
                all.drain(at..end.map_or(len, |end| at + end));
            }
            _ => {
                let mut part: Vec<&str> = all.drain(at.min(to)..at.max(to)).collect();
                all.append(&mut part);
            }
        }
    }
    all.concat()
}

/// The words of `text`, and odd ones, in the order `picks` has them.
fn soup(text: &str, picks: &[usize]) -> String {
    let all = words(text);
    let picked = picks.iter().map(|&pick| match pick % 4 {
        0 => ODD[pick / 4 % ODD.len()],
        _ => all[pick / 4 % all.len()],
    });
    picked.collect()
}

/// Reads all there's to read of `diff`.
fn read(diff: &FileDiff) {
    let path = diff.change.path.clone();
    for (path, text) in [
        (diff.change.old_path(), &diff.old),
        (path.as_ref(), &diff.new),
    ] {
        drop(Manifest::of(path, text));
    }
    let outline = Outline::of(diff, &GRAMMARS).expect("compiles");
    let (_, reading) = Reading::of(diff, &GRAMMARS).expect("compiles");
    let mentions = Mentions::of(diff, &outline, &GRAMMARS);
    let evidence = Evidence::of(diff, &GRAMMARS);
    let mut uses = Uses::default();
    uses.put(path.clone(), &outline, mentions);
    let mut overview = Overview::new(vec![File::new(&diff.change, &Stat::default(), &GRAMMARS)]);
    overview.read(path.clone(), reading);
    overview.witness(path, evidence);
    let codebase = Codebase::of(&uses);
    for codebase in [None, Some(&codebase)] {
        drop(overview.sure(&uses, codebase));
        drop(overview.places(&uses, codebase));
    }
    drop((overview.breaks(&uses), overview.read_first()));
    let items = outline.items.len();
    drop(uses.shown_first(diff.change.path.as_ref(), &outline));
    for item in 0..items {
        drop(uses.used_by(diff.change.path.as_ref(), item));
    }
}

/// Reads the changes of the file `at` between its text and `text`, and
/// those that only have one.
fn read_all(at: usize, text: &str) {
    let (path, old) = FILES[at];
    let path = path.replace('@', "tests");
    for (old, new) in [(old, text), (text, old), ("", text), (text, "")] {
        read(&diff(&path, old, new));
    }
    read(&diff(&format!("tests/{path}"), old, text));
    // What's read as one thing on a side and as another on the other.
    let other = FILES[(at + 7) % FILES.len()].0.replace('@', "tests");
    read(&renamed(&other, &path, old, text));
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, ..ProptestConfig::default() })]

    #[test]
    fn edited_text_is_read(
        at in 0..FILES.len(),
        edits in prop::collection::vec((0..10_u8, any::<usize>(), any::<usize>()), 1..12),
    ) {
        read_all(at, &edited(FILES[at].1, &edits));
    }

    #[test]
    fn words_in_any_order_are_read(
        at in 0..FILES.len(),
        picks in prop::collection::vec(any::<usize>(), 0..120),
    ) {
        read_all(at, &soup(FILES[at].1, &picks));
    }
}

/// What opens and never closes takes no stack for each time it does.
#[test]
fn what_never_closes_is_read() {
    const STACK: usize = 320 << 10;
    let deep = || {
        for (path, _) in FILES {
            let path = path.replace('@', "tests");
            for opens in ["(", "!", "a(", "a = ", "if a {\n"] {
                read(&diff(&path, "", &opens.repeat(700)));
            }
        }
    };
    let thread = std::thread::Builder::new().stack_size(STACK);
    let read = thread.spawn(deep).expect("a thread");
    read.join().expect("it's read");
}
