//! The packages that a package says it depends on, as each package
//! manager's manifest lists them. They're read a line at a time, as the
//! managers themselves write them.

use gix::bstr::{BStr, ByteSlice};

use crate::diff::Text;

/// What a manifest says.
#[derive(Debug, Default)]
pub(crate) struct Manifest {
    /// The packages it's of, or that are kept beside it: no dependencies.
    pub(crate) own: Vec<String>,
    pub(crate) needs: Vec<Needed>,
    /// Its manager takes a version that only differs past its first number
    /// that isn't 0 to be as good.
    pub(crate) caret: bool,
}

/// A package that another depends on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Needed {
    pub(crate) name: String,
    /// As it's asked for; `None` where that's said elsewhere.
    pub(crate) version: Option<String>,
    /// The line it's on.
    pub(crate) line: usize,
}

/// Which manager's manifest the file at `path` is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Manager {
    Cargo,
    Npm,
    Go,
    Pip,
    Pyproject,
    Gem,
    Composer,
    Maven,
    Gradle,
}

impl Manager {
    fn of(path: &BStr) -> Option<Self> {
        let name = path.rsplit(|&b| b == b'/').next().unwrap_or(path);
        Some(match name {
            b"Cargo.toml" => Self::Cargo,
            b"package.json" => Self::Npm,
            b"go.mod" => Self::Go,
            b"pyproject.toml" => Self::Pyproject,
            b"Gemfile" => Self::Gem,
            b"composer.json" => Self::Composer,
            b"pom.xml" => Self::Maven,
            b"build.gradle" | b"build.gradle.kts" => Self::Gradle,
            _ if name.starts_with(b"requirements") && name.ends_with(b".txt") => Self::Pip,
            _ if name.ends_with(b".gemspec") => Self::Gem,
            _ => return None,
        })
    }
}

/// Whether the file at `path` is a manifest that's read.
pub(crate) fn is_manifest(path: &BStr) -> bool {
    Manager::of(path).is_some()
}

impl Manifest {
    /// What the file at `path`, `text`, says, if it's a manifest.
    pub(crate) fn of(path: &BStr, text: &Text) -> Option<Self> {
        let manager = Manager::of(path)?;
        let mut out = Self {
            caret: matches!(manager, Manager::Cargo | Manager::Npm | Manager::Composer),
            ..Self::default()
        };
        let lines: Vec<String> = (0..text.len())
            .map(|line| text.line(line).to_str_lossy().trim_end().to_owned())
            .collect();
        match manager {
            Manager::Cargo => out.cargo(&lines),
            Manager::Npm | Manager::Composer => out.json(&lines, manager),
            Manager::Go => out.go(&lines),
            Manager::Pip => out.pip(&lines),
            Manager::Pyproject => out.pyproject(&lines),
            Manager::Gem => out.gem(&lines),
            Manager::Maven => out.maven(&lines),
            Manager::Gradle => out.gradle(&lines),
        }
        Some(out)
    }

    fn need(&mut self, line: usize, name: &str, version: Option<&str>) {
        let version = version.map(str::trim).filter(|version| !version.is_empty());
        if !name.is_empty() {
            self.needs.push(Needed {
                name: name.to_owned(),
                version: version.map(str::to_owned),
                line,
            });
        }
    }

    fn cargo(&mut self, lines: &[String]) {
        let mut section = String::new();
        let mut table: Option<usize> = None;
        for (i, line) in lines.iter().enumerate() {
            if let Some(of) = header(line) {
                of.clone_into(&mut section);
                // `[dependencies.name]`.
                table = None;
                if let Some((list, name)) = section.rsplit_once('.')
                    && is_list(list)
                    && !is_list(&section)
                {
                    let at = self.needs.len();
                    self.need(i, name, None);
                    table = (at < self.needs.len()).then_some(at);
                }
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let (key, value) = (key.trim().trim_matches('"'), value.trim());
            if let Some(at) = table {
                match key {
                    "version" => self.needs[at].version = quoted(value).map(str::to_owned),
                    "path" => self.own.push(self.needs[at].name.clone()),
                    _ => {}
                }
            } else if section == "package" && key == "name" {
                self.own.extend(quoted(value).map(str::to_owned));
            } else if is_list(&section) && !line.starts_with(char::is_whitespace) {
                // One that its workspace says the version of is the
                // workspace's to add.
                let shared = key.ends_with(".workspace") || field(value, "workspace").is_some();
                if shared {
                    continue;
                }
                let name = key.split('.').next().unwrap_or(key);
                if field(value, "path").is_some() {
                    self.own.push(name.to_owned());
                    continue;
                }
                self.need(i, name, version(value));
            }
        }
    }

    /// npm's and Composer's, an object of versions by name in each section.
    fn json(&mut self, lines: &[String], manager: Manager) {
        let sections: &[&str] = match manager {
            Manager::Composer => &["require", "require-dev"],
            _ => &[
                "dependencies",
                "devDependencies",
                "optionalDependencies",
                "peerDependencies",
            ],
        };
        let mut depth = 0_usize;
        let mut inside = false;
        for (i, line) in lines.iter().enumerate() {
            let mut parts = line.split('"');
            let (key, value) = (parts.nth(1).unwrap_or_default(), parts.nth(1));
            if depth == 1 && sections.contains(&key) && line.ends_with('{') {
                inside = true;
            } else if depth == 1 && key == "name" {
                self.own.extend(value.map(str::to_owned));
            } else if depth == 2 && inside {
                let beside = value.is_some_and(|value| {
                    let starts = ["workspace:", "file:", "link:"];
                    starts.iter().any(|start| value.starts_with(start))
                });
                let platform = manager == Manager::Composer && !key.contains('/');
                if beside {
                    self.own.push(key.to_owned());
                } else if !platform && value.is_some() {
                    self.need(i, key, value);
                }
            }
            // What's in quotes opens nothing.
            for (at, part) in line.split('"').enumerate() {
                if at % 2 == 0 {
                    depth += part.matches('{').count();
                    depth = depth.saturating_sub(part.matches('}').count());
                }
            }
            inside &= depth >= 2;
        }
    }

    fn go(&mut self, lines: &[String]) {
        let mut inside = false;
        for (i, line) in lines.iter().enumerate() {
            let line = line.trim();
            if let Some(module) = line.strip_prefix("module ") {
                self.own.push(module.trim().to_owned());
            }
            inside = (inside && line != ")") || line == "require (";
            let of = line.strip_prefix("require ");
            let of = of.or_else(|| inside.then_some(line));
            let Some(of) = of.filter(|of| !of.contains("// indirect")) else {
                continue;
            };
            let mut words = of.split_whitespace();
            if let (Some(path), Some(version)) = (words.next(), words.next())
                && path.contains('.')
            {
                // A major version is part of its path.
                let name = match path.rsplit_once("/v") {
                    Some((name, major)) if major.bytes().all(|b| b.is_ascii_digit()) => name,
                    _ => path,
                };
                self.need(i, name, Some(version));
            }
        }
    }

    fn pip(&mut self, lines: &[String]) {
        for (i, line) in lines.iter().enumerate() {
            self.requirement(i, line);
        }
    }

    /// A line as pip reads it: `name[extra]>=1.0; …`.
    fn requirement(&mut self, i: usize, line: &str) {
        let line = line.split('#').next().unwrap_or_default().trim();
        let is_name = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
        let end = line.find(|c| !is_name(c)).unwrap_or(line.len());
        let (name, rest) = line.split_at(end);
        if name.is_empty() || !line.starts_with(|c: char| c.is_ascii_alphanumeric()) {
            return;
        }
        let rest = rest.split(';').next().unwrap_or_default();
        let rest = rest.rsplit_once(']').map_or(rest, |(_, rest)| rest);
        let name = name.to_ascii_lowercase().replace(['_', '.'], "-");
        self.need(i, &name, Some(rest));
    }

    fn pyproject(&mut self, lines: &[String]) {
        let mut section = String::new();
        let mut inside = false;
        for (i, line) in lines.iter().enumerate() {
            if let Some(of) = header(line) {
                of.clone_into(&mut section);
                inside = false;
                continue;
            }
            let key = line.split('=').next().unwrap_or_default().trim();
            let lists = (section == "project" && key == "dependencies")
                || matches!(
                    &*section,
                    "project.optional-dependencies" | "dependency-groups"
                );
            if (section == "project" || section == "tool.poetry") && key == "name" {
                self.own.extend(quoted(line).map(str::to_owned));
            }
            let opens = lists && line.contains("= [");
            if opens || inside {
                let parts: Vec<&str> = line.split('"').collect();
                for [before, of] in parts.as_chunks().0 {
                    // Another group of the same file.
                    if !before.contains("include-group") {
                        self.requirement(i, of);
                    }
                }
                inside = !line.trim_end().ends_with(']');
            } else if section.starts_with("tool.poetry.") && section.ends_with("dependencies") {
                let value = line.split_once('=').map(|(_, value)| value.trim());
                let Some(value) = value.filter(|_| key != "python") else {
                    continue;
                };
                if field(value, "path").is_some() {
                    self.own.push(key.to_owned());
                    continue;
                }
                self.need(i, key, version(value));
            }
        }
    }

    fn gem(&mut self, lines: &[String]) {
        for (i, line) in lines.iter().enumerate() {
            let line = line.trim();
            let of = line.strip_prefix("gem ").or_else(|| {
                let (_, of) = line.split_once("dependency")?;
                line.contains(".add_").then_some(of)
            });
            let Some(of) = of else { continue };
            let of = of.replace('\'', "\"");
            let mut parts = of.split('"').skip(1).step_by(2);
            let name = parts.next().unwrap_or_default();
            if of.contains("path:") {
                self.own.push(name.to_owned());
                continue;
            }
            let version = parts.next();
            let version = version.filter(|of| of.contains(|c: char| c.is_ascii_digit()));
            self.need(i, name, version);
        }
    }

    fn maven(&mut self, lines: &[String]) {
        let tag = |line: &str, name: &str| {
            let (_, rest) = line.split_once(&format!("<{name}>"))?;
            Some(rest.split('<').next().unwrap_or_default().trim().to_owned())
        };
        let mut open = None;
        let mut group = String::new();
        for (i, line) in lines.iter().enumerate() {
            if line.contains("<dependency>") {
                open = Some(i);
            } else if line.contains("</dependency>") {
                open = None;
            }
            let Some(at) = open else { continue };
            if let Some(of) = tag(line, "groupId") {
                group = of;
            }
            if let Some(of) = tag(line, "artifactId") {
                self.need(at, &format!("{group}:{of}"), None);
            }
            if let Some(of) = tag(line, "version")
                && !of.starts_with('$')
                && let Some(needed) = self.needs.last_mut()
            {
                needed.version = Some(of);
            }
        }
    }

    fn gradle(&mut self, lines: &[String]) {
        for (i, line) in lines.iter().enumerate() {
            let line = line.trim().replace('\'', "\"");
            let word = line.split([' ', '(']).next().unwrap_or_default();
            let word = word.to_ascii_lowercase();
            let is = ["implementation", "api", "only", "kapt", "ksp"];
            if !is.iter().any(|end| word.ends_with(end)) {
                continue;
            }
            let of = line.split('"').nth(1).unwrap_or_default();
            let mut parts = of.split(':');
            if let (Some(group), Some(name)) = (parts.next(), parts.next())
                && !group.is_empty()
            {
                let version = parts.next().filter(|of| !of.starts_with('$'));
                self.need(i, &format!("{group}:{name}"), version);
            }
        }
    }
}

/// The name of the table that `line` of TOML opens.
fn header(line: &str) -> Option<&str> {
    let line = line.trim().strip_prefix('[')?;
    line.strip_suffix(']')
        .filter(|line| !line.contains('"') || line.contains("cfg"))
}

/// Whether Cargo's table `section` is of dependencies.
fn is_list(section: &str) -> bool {
    let last = section.rsplit('.').next().unwrap_or(section);
    matches!(
        last,
        "dependencies" | "dev-dependencies" | "build-dependencies"
    )
}

/// What's in the first quotes of `text`.
fn quoted(text: &str) -> Option<&str> {
    text.split('"').nth(1)
}

/// The version that `value`, what TOML says of a package, asks for.
fn version(value: &str) -> Option<&str> {
    if value.starts_with('{') {
        field(value, "version")
    } else {
        quoted(value)
    }
}

/// What the key `name` of the inline table `text` is.
fn field<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let parts = text.split([',', '{']).map(str::trim);
    let mut values = parts.filter_map(|part| {
        let (key, value) = part.split_once('=')?;
        (key.trim() == name).then(|| value.trim().trim_end_matches('}').trim())
    });
    values.next().map(|value| value.trim_matches('"'))
}

/// Whether going from version `old` to `new` may break what uses it: its
/// first number is another, or where `caret` says that its manager goes by
/// that, its first one that isn't 0.
pub(crate) fn is_major(old: &str, new: &str, caret: bool) -> bool {
    let parts = |version: &str| -> Option<(usize, u64)> {
        let start = version.find(|c: char| c.is_ascii_digit())?;
        let end = version[start..].find(|c: char| !(c.is_ascii_digit() || c == '.'));
        let version = &version[start..end.map_or(version.len(), |end| start + end)];
        let mut numbers = version.split('.').map(|part| part.parse().unwrap_or(0));
        if !caret {
            return numbers.next().map(|n| (0, n));
        }
        numbers.enumerate().find(|(_, n)| *n > 0)
    };
    match (parts(old), parts(new)) {
        (Some(old), Some(new)) => old != new,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What `text` at `path` needs, each with the version asked for, and
    /// what's its own.
    fn needs(path: &str, text: &str) -> (Vec<String>, Vec<String>) {
        let text = Text::new(text.as_bytes().to_vec());
        let manifest = Manifest::of(path.into(), &text).expect("a manifest");
        let needs = manifest.needs.iter().map(|of| match &of.version {
            Some(version) => format!("{} {version}", of.name),
            None => of.name.clone(),
        });
        (needs.collect(), manifest.own)
    }

    #[test]
    fn each_manifest_says_what_it_needs() {
        for (path, text, want, own) in [
            (
                "Cargo.toml",
                "[package]\nname = \"a\"\nversion = \"1.0.0\"\n\n[dependencies]\nb = \"2.1\"\nc = { version = \"3\", features = [\n  \"x\",\n] }\nd.workspace = true\ne = { path = \"../e\" }\n\n[target.'cfg(unix)'.dependencies]\nf = \"0.1\"\n\n[dev-dependencies.g]\nversion = \"4\"\n\n[features]\nh = [\"b\"]\n",
                &["b 2.1", "c 3", "f 0.1", "g 4"][..],
                &["a", "e"][..],
            ),
            (
                "web/package.json",
                "{\n  \"name\": \"a\",\n  \"scripts\": {\n    \"x\": \"y\"\n  },\n  \"dependencies\": {\n    \"b\": \"^2.1.0\",\n    \"@c/d\": \"workspace:*\"\n  },\n  \"devDependencies\": {\n    \"e\": \"3\"\n  }\n}\n",
                &["b ^2.1.0", "e 3"],
                &["a", "@c/d"],
            ),
            (
                "go.mod",
                "module x.y/a\n\ngo 1.22\n\nrequire (\n\tx.y/b/v2 v2.1.0\n\tx.y/c v1.0.0 // indirect\n)\n\nrequire x.y/d v0.1.0\n",
                &["x.y/b v2.1.0", "x.y/d v0.1.0"],
                &["x.y/a"],
            ),
            (
                "requirements.txt",
                "# These.\nB_c[x]>=2.0 ; python_version > \"3\"\n-r more.txt\nd==1.0\n",
                &["b-c >=2.0", "d ==1.0"],
                &[],
            ),
            (
                "pyproject.toml",
                "[project]\nname = \"a\"\ndependencies = [\n    \"b>=2\",\n    \"c\",\n]\n\n[tool.poetry.dependencies]\npython = \"^3\"\nd = \"^1.0\"\n\n[dependency-groups]\ne = [\n    { include-group = \"f\" },\n    \"g\",\n]\n",
                &["b >=2", "c", "d ^1.0", "g"],
                &["a"],
            ),
            (
                "Gemfile",
                "source \"https://rubygems.org\"\ngem \"b\", \"~> 2.0\"\ngem 'c'\ngem \"d\", path: \"d\"\n",
                &["b ~> 2.0", "c"],
                &["d"],
            ),
            (
                "composer.json",
                "{\n    \"require\": {\n        \"php\": \"^8\",\n        \"b/c\": \"^2.0\"\n    }\n}\n",
                &["b/c ^2.0"],
                &[],
            ),
            (
                "pom.xml",
                "<project>\n<version>1</version>\n<dependencies>\n<dependency>\n<groupId>b</groupId>\n<artifactId>c</artifactId>\n<version>2.0</version>\n</dependency>\n</dependencies>\n</project>\n",
                &["b:c 2.0"],
                &[],
            ),
            (
                "build.gradle.kts",
                "dependencies {\n    implementation(\"b:c:2.0\")\n    testImplementation(libs.d)\n}\n",
                &["b:c 2.0"],
                &[],
            ),
        ] {
            let (needed, its) = needs(path, text);
            assert_eq!(needed, want, "{path}");
            assert_eq!(its, own, "{path}");
        }
        assert!(Manifest::of("a.toml".into(), &Text::new(Vec::new())).is_none());
    }

    /// A table being written, of a package that has no name yet.
    #[test]
    fn a_table_without_a_name_is_of_no_package() {
        let text = "[dependencies.]\nversion = \"1\"\npath = \"x\"\n";
        assert_eq!(needs("Cargo.toml", text), (Vec::new(), Vec::new()));
        let text = format!("[dependencies.a]\nversion = \"2\"\n{text}");
        let (needed, own) = needs("Cargo.toml", &text);
        assert_eq!((needed, own), (vec!["a 2".to_owned()], Vec::new()));
    }

    #[test]
    fn a_version_moves_past_what_its_users_know() {
        for (old, new) in [("1.2", "2"), ("^0.1.3", "0.2"), ("v1.0.0", "v2.0.0")] {
            assert!(is_major(old, new, true), "{old} {new}");
        }
        assert!(is_major("v1.0.0", "v2.0.0", false));
        assert!(!is_major("v0.41.0", "v0.42.0", false));
        for (old, new) in [
            ("1.2", "1.3"),
            ("^0.2.3", "0.2.9"),
            ("2", "2.1"),
            ("*", "2"),
        ] {
            assert!(!is_major(old, new, true), "{old} {new}");
        }
    }
}
