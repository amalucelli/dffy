//! What kinds of things a change touches that are worth knowing of however
//! few their lines are, told by paths alone: what's kept in a database,
//! what's deployed, who may do what. A path that only may be one isn't.

use gix::bstr::{BStr, ByteSlice};

use super::{File, Overview};
use crate::navigate::is_vendored;
use crate::outline::Group;

/// A kind of thing that a change touches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Touch {
    /// Database migrations and schemas.
    Database,
    /// Descriptions of an API: `OpenAPI`'s, Protocol Buffers', GraphQL's.
    Api,
    /// Permissions, logging in and secrets.
    Access,
    /// How it's tested and deployed.
    Deploy,
    /// What it's deployed on.
    Infrastructure,
    /// The packages it depends on, lock files among them.
    Dependencies,
    /// Its configuration, examples of it and of its environment.
    Configuration,
}

/// The files of a kind that a change touches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Touched {
    /// The kind.
    pub what: Touch,
    /// Its files, as indices in [`Overview::files`], ascending. One is of a
    /// single kind.
    pub files: Vec<usize>,
}

impl Overview {
    /// The kinds of things it touches, each once: databases first, and
    /// configuration last.
    #[must_use]
    pub fn touches(&self) -> Vec<Touched> {
        let mut out: Vec<Touched> = Vec::new();
        for (i, file) in self.files().iter().enumerate() {
            let Some(what) = Touch::of(file) else {
                continue;
            };
            match out.iter_mut().find(|of| of.what == what) {
                Some(of) => of.files.push(i),
                None => out.push(Touched {
                    what,
                    files: vec![i],
                }),
            }
        }
        out.sort_unstable_by_key(|of| of.what);
        out
    }
}

impl Touch {
    /// What `file` is, if it's of a kind.
    fn of(file: &File) -> Option<Self> {
        let path: &BStr = file.path.as_ref();
        if matches!(file.group, Group::Tests | Group::Docs) || is_vendored(path) {
            return None;
        }
        if is_lock(path) {
            return Some(Self::Dependencies);
        }
        let path = path.to_str_lossy().to_lowercase();
        let found = Path::new(&path).kind(file.group)?;
        // What's generated is made of something else that changes, but for
        // these.
        let made = matches!(found, Self::Database | Self::Api);
        (made || !file.generated).then_some(found)
    }
}

/// Whether the file at `path` is a package manager's lock file, by its path
/// alone.
#[must_use]
pub fn is_lock(path: &BStr) -> bool {
    crate::navigate::is_lock(path)
}

/// Whether the file at `path` may hold secrets, by its path alone, so that
/// what's in it is nobody else's to read. An example of one doesn't, nor
/// does code, whatever it's called: that's to be reviewed.
#[must_use]
pub fn keeps_secrets(path: &BStr) -> bool {
    let path = path.to_str_lossy().to_lowercase();
    let path = Path::new(&path);
    path.is_key() || (!path.is_example() && (path.is_environment() || path.is_secret_data()))
}

/// A file's path, in lower case.
struct Path<'a> {
    folders: Vec<&'a str>,
    name: &'a str,
    /// The name up to its first dot past its start, and after its last.
    stem: &'a str,
    extension: &'a str,
}

impl<'a> Path<'a> {
    fn new(path: &'a str) -> Self {
        let mut folders: Vec<&str> = path.split('/').collect();
        let name = folders.pop().unwrap_or_default();
        let dot = name
            .char_indices()
            .skip(1)
            .find(|(_, c)| *c == '.')
            .map_or(name.len(), |(at, _)| at);
        Self {
            folders,
            name,
            stem: &name[..dot],
            extension: name.rsplit_once('.').map_or("", |(_, extension)| extension),
        }
    }

    fn kind(&self, group: Group) -> Option<Touch> {
        let of = [
            (self.is_database(), Touch::Database),
            (self.is_api(), Touch::Api),
            (self.is_access(group), Touch::Access),
            (self.is_deploy(), Touch::Deploy),
            (self.is_infrastructure(), Touch::Infrastructure),
            (self.is_dependencies(), Touch::Dependencies),
            (self.is_configuration(), Touch::Configuration),
        ];
        of.into_iter().find(|(is, _)| *is).map(|(_, what)| what)
    }

    fn is_example(&self) -> bool {
        let mut parts = self.name.split(['.', '-', '_']);
        parts.any(|part| matches!(part, "example" | "sample" | "template"))
    }

    fn is_environment(&self) -> bool {
        self.stem == ".env" || self.stem == ".envrc" || self.extension == "env"
    }

    /// Whether it's a key, a store of them, or a file that a program keeps
    /// how it logs in in.
    fn is_key(&self) -> bool {
        const EXTENSIONS: [&str; 16] = [
            "age",
            "der",
            "jks",
            "kdbx",
            "key",
            "keystore",
            "kubeconfig",
            "ovpn",
            "p12",
            "p8",
            "pem",
            "pfx",
            "pkcs12",
            "ppk",
            "tfstate",
            "tfvars",
        ];
        const NAMES: [&str; 15] = [
            ".dockercfg",
            ".dockerconfigjson",
            ".git-credentials",
            ".htpasswd",
            ".netrc",
            ".npmrc",
            ".pgpass",
            ".pypirc",
            "_netrc",
            "id_dsa",
            "id_ecdsa",
            "id_ed25519",
            "id_rsa",
            "kubeconfig",
            "terraform.tfstate.backup",
        ];
        EXTENSIONS.contains(&self.extension)
            || NAMES.contains(&self.name)
            || (self.name == "config" && self.folders.last() == Some(&".kube"))
            || (self.name == "config.json" && self.folders.last() == Some(&".docker"))
    }

    /// Whether it's configuration or data that its path says is secret.
    fn is_secret_data(&self) -> bool {
        const DATA: [&str; 31] = [
            "",
            "bak",
            "cfg",
            "cnf",
            "conf",
            "config",
            "csv",
            "dat",
            "db",
            "enc",
            "encrypted",
            "gpg",
            "hcl",
            "ini",
            "j2",
            "json",
            "json5",
            "jsonc",
            "old",
            "plist",
            "properties",
            "props",
            "sops",
            "tmpl",
            "toml",
            "tpl",
            "tsv",
            "txt",
            "xml",
            "yaml",
            "yml",
        ];
        const WORDS: [&str; 12] = [
            "accesskey",
            "apikey",
            "authtoken",
            "clientkey",
            "credential",
            "passphrase",
            "passwd",
            "password",
            "privatekey",
            "secret",
            "serviceaccount",
            "signingkey",
        ];
        // Of a name with one dot alone, at its start, that's no extension.
        let extension = if self.stem == self.name {
            ""
        } else {
            self.extension
        };
        // However its words are parted.
        let name: String = (self.name.chars())
            .filter(|c| c.is_alphanumeric())
            .collect();
        let folders = [".aws", ".gnupg", ".ssh", "credentials", "secret", "secrets"];
        DATA.contains(&extension)
            && (WORDS.iter().any(|word| name.contains(word)) || self.is_in(&folders))
    }

    fn is_in(&self, names: &[&str]) -> bool {
        self.folders.iter().any(|folder| names.contains(folder))
    }

    /// Whether it's in the folder `of`, right inside `outer`.
    fn is_within(&self, outer: &str, of: &[&str]) -> bool {
        let mut pairs = self.folders.windows(2);
        pairs.any(|pair| pair[0] == outer && of.contains(&pair[1]))
    }

    /// Whether it's data, by how its name ends.
    fn is_data(&self) -> bool {
        matches!(self.extension, "json" | "yaml" | "yml")
    }

    fn is_database(&self) -> bool {
        self.is_in(&["migrations", "alembic"])
            || self.is_within("db", &["migrate", "migration"])
            || self.name.ends_with(".up.sql")
            || self.name.ends_with(".down.sql")
            || (self.extension == "sql" && matches!(self.stem, "schema" | "structure"))
            || self.extension == "prisma"
            || (self.name == "schema.rb" && self.folders.last() == Some(&"db"))
    }

    fn is_api(&self) -> bool {
        let described = ["openapi", "swagger", "asyncapi"];
        matches!(self.extension, "proto" | "graphqls" | "thrift")
            || self.name == "schema.graphql"
            || (self.is_data()
                && self
                    .name
                    .split(['.', '-', '_'])
                    .any(|p| described.contains(&p)))
    }

    fn is_access(&self, group: Group) -> bool {
        const WORDS: [&str; 16] = [
            "acl",
            "auth",
            "authentication",
            "authn",
            "authorization",
            "authz",
            "credentials",
            "jwt",
            "oauth",
            "oauth2",
            "oidc",
            "permission",
            "permissions",
            "rbac",
            "saml",
            "sso",
        ];
        let of_code = group == Group::Code
            && (self.is_in(&WORDS)
                || self
                    .stem
                    .split(['-', '_'])
                    .any(|word| WORDS.contains(&word)));
        of_code || matches!(self.stem, "credentials" | "permissions" | "secrets")
    }

    fn is_deploy(&self) -> bool {
        const NAMES: [&str; 14] = [
            ".drone.yml",
            ".gitlab-ci.yml",
            ".goreleaser.yaml",
            ".goreleaser.yml",
            ".travis.yml",
            "azure-pipelines.yml",
            "bitbucket-pipelines.yml",
            "cloudbuild.yaml",
            "fly.toml",
            "jenkinsfile",
            "netlify.toml",
            "procfile",
            "render.yaml",
            "vercel.json",
        ];
        let composes = matches!(self.extension, "yaml" | "yml")
            && (self.name.starts_with("docker-compose") || self.stem == "compose");
        self.is_within(".github", &["workflows", "actions"])
            || self.is_in(&[".circleci", ".buildkite", ".woodpecker"])
            || NAMES.contains(&self.name)
            || composes
            || matches!(self.stem, "dockerfile" | "containerfile")
            || matches!(self.extension, "dockerfile")
    }

    fn is_infrastructure(&self) -> bool {
        const FOLDERS: [&str; 5] = ["ansible", "helm", "k8s", "kubernetes", "terraform"];
        matches!(self.extension, "tf" | "tfvars" | "tofu")
            || matches!(
                self.name,
                "cdk.json"
                    | "chart.yaml"
                    | "helmfile.yaml"
                    | "kustomization.yaml"
                    | "pulumi.yaml"
                    | "serverless.yml"
                    | "terragrunt.hcl"
            )
            || (self.is_in(&FOLDERS) && (self.is_data() || self.extension == "tpl"))
    }

    fn is_dependencies(&self) -> bool {
        const NAMES: [&str; 22] = [
            "build.gradle",
            "build.gradle.kts",
            "build.sbt",
            "cargo.toml",
            "composer.json",
            "deno.json",
            "directory.packages.props",
            "gemfile",
            "go.mod",
            "go.work",
            "libs.versions.toml",
            "mix.exs",
            "package.json",
            "package.swift",
            "pipfile",
            "pnpm-workspace.yaml",
            "podfile",
            "pom.xml",
            "pubspec.yaml",
            "pyproject.toml",
            "setup.cfg",
            "setup.py",
        ];
        NAMES.contains(&self.name)
            || matches!(self.extension, "csproj" | "gemspec")
            || (self.extension == "txt" && self.stem.starts_with("requirements"))
    }

    fn is_configuration(&self) -> bool {
        // An editor's, or another tool's.
        let tools = self.folders.iter().any(|folder| folder.starts_with('.'));
        let environment = self.stem == ".env" || self.extension == "env";
        let data =
            self.is_data() || matches!(self.extension, "conf" | "ini" | "properties" | "toml");
        let called = matches!(
            self.stem,
            "application" | "appsettings" | "config" | "configuration" | "settings"
        );
        let example = (self.name.split('.')).any(|part| matches!(part, "example" | "sample"));
        let kept = matches!(self.folders.last(), Some(&("conf" | "config" | "configs")));
        !tools && (environment || (data && (called || example || kept)))
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Group, State};
    use super::*;
    use crate::highlight::Registry;

    fn overview(paths: &[&str]) -> Overview {
        let registry = Registry::builtin();
        let files = paths.iter().map(|&path| File {
            path: path.into(),
            from: None,
            group: Group::of(path.into(), &registry),
            generated: crate::navigate::kept_out(path.into()),
            marked: false,
            state: State::Changed,
            added: 1,
            removed: 0,
        });
        Overview::new(files.collect())
    }

    /// What each path alone is.
    fn touch(path: &str) -> Option<Touch> {
        let found = overview(&[path]).touches();
        found.first().map(|of| of.what)
    }

    #[test]
    fn a_path_says_what_is_touched() {
        use Touch::{Access, Api, Configuration, Database, Dependencies, Deploy, Infrastructure};
        for (path, want) in [
            ("db/migrations/0002_more.sql", Database),
            ("app/migrations/0002_more.py", Database),
            ("db/migrate/1_more.rb", Database),
            ("db/schema.sql", Database),
            ("prisma/schema.prisma", Database),
            ("docs/openapi.yaml", Api),
            ("api/v1/store.proto", Api),
            ("src/auth/login.ts", Access),
            ("src/user_permissions.py", Access),
            ("deploy/secrets.yaml", Access),
            (".github/workflows/auth.yml", Deploy),
            ("Dockerfile", Deploy),
            ("build/api.Dockerfile", Deploy),
            ("docker-compose.dev.yml", Deploy),
            ("infra/main.tf", Infrastructure),
            ("k8s/api.yaml", Infrastructure),
            ("web/package.json", Dependencies),
            ("Cargo.lock", Dependencies),
            ("requirements-dev.txt", Dependencies),
            (".env.example", Configuration),
            ("config/app.toml", Configuration),
            ("settings.example.yaml", Configuration),
        ] {
            assert_eq!(touch(path), Some(want), "{path}");
        }
    }

    #[test]
    fn a_path_says_what_may_hold_secrets() {
        for path in [
            ".env",
            "web/.env.production",
            "deploy/prod.env",
            "deploy/secrets.yaml",
            "config/Client-Secret.json",
            "config/db_password.txt",
            "config/private-key.yml",
            "secrets/prod.toml",
            "charts/app/templates/secret.yaml.tpl",
            "service-account.json",
            "tests/fixtures/server.pem",
            "certs/server.key",
            "store.p12",
            ".ssh/id_rsa",
            ".ssh/config",
            ".aws/credentials",
            ".kube/config",
            ".npmrc",
            ".netrc",
            ".pypirc",
            "kubeconfig",
            "prod.tfvars",
        ] {
            assert!(keeps_secrets(path.into()), "{path}");
        }
        for path in [
            ".env.example",
            ".env.production.sample",
            "secrets.example.yaml",
            "src/secrets.go",
            "src/password_reset.vue",
            "src/secrets/mod.rs",
            "tests/credentials_test.go",
            "proto/secret.proto",
            "docs/secrets.md",
            "id_rsa.pub",
            "src/environment.ts",
            "config/app.yaml",
            "src/keys.rs",
        ] {
            assert!(!keeps_secrets(path.into()), "{path}");
        }
    }

    /// What may be something else isn't said to be one.
    #[test]
    fn what_may_be_another_thing_is_none() {
        for path in [
            "src/author.rs",
            "src/migrate.c",
            "src/session.ts",
            "docs/auth.md",
            "tests/auth/login.rs",
            "queries/list.sql",
            "src/config.rs",
            ".vscode/settings.json",
            "tsconfig.json",
            "data/points.json",
            "charts/line.ts",
            "src/auth/client.gen.ts",
            "vendor/x/go.mod",
            "src/kubernetes/client.go",
        ] {
            assert_eq!(touch(path), None, "{path}");
        }
    }

    #[test]
    fn each_kind_has_its_files() {
        let found = overview(&["go.mod", "a.rs", "db/migrations/1.sql", "go.sum"]).touches();
        let of = |what, files: &[usize]| Touched {
            what,
            files: files.to_vec(),
        };
        assert_eq!(
            found,
            [of(Touch::Database, &[2]), of(Touch::Dependencies, &[0, 3])]
        );
    }
}
