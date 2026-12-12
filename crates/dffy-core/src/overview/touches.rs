//! What kinds of things a change touches that are worth knowing of however
//! few their lines are, told by the names that the tools that read them
//! give those files, and which files hold credentials.

use gix::bstr::{BStr, ByteSlice};

use super::{File, Overview};
use crate::navigate::is_vendored;
use crate::outline::Group;

/// A kind of thing that a change touches. A kind is told only by a rule a
/// tool defines, never by a word in a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Touch {
    /// The packages it depends on: a package manager's manifests and lock
    /// files.
    Dependencies,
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
    /// The kinds of things it touches, each once.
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
        if file.group == Group::Tests || is_vendored(path) {
            return None;
        }
        (is_lock(path) || is_manifest(path)).then_some(Self::Dependencies)
    }
}

/// Whether the file at `path` is a package manager's lock file, by the name
/// the package manager gives it.
#[must_use]
pub fn is_lock(path: &BStr) -> bool {
    crate::navigate::is_lock(path)
}

/// Whether the file at `path` is where a package manager or a build tool
/// reads what a project depends on, by the name it reads.
fn is_manifest(path: &BStr) -> bool {
    const NAMES: [&[u8]; 23] = [
        b"Cargo.toml",
        b"Directory.Packages.props",
        b"Gemfile",
        b"Package.swift",
        b"Pipfile",
        b"Podfile",
        b"build.gradle",
        b"build.gradle.kts",
        b"build.sbt",
        b"composer.json",
        b"deno.json",
        b"deno.jsonc",
        b"go.mod",
        b"go.work",
        b"libs.versions.toml",
        b"mix.exs",
        b"package.json",
        b"pnpm-workspace.yaml",
        b"pom.xml",
        b"pubspec.yaml",
        b"pyproject.toml",
        b"requirements.txt",
        b"setup.py",
    ];
    let name = path.rsplit(|&b| b == b'/').next().unwrap_or_default();
    NAMES.contains(&name) || name.ends_with(b".csproj") || name.ends_with(b".gemspec")
}

/// Whether the file at `path`, of `bytes` where they're at hand, holds a
/// credential, so that what's in it is nobody else's to read: its bytes have
/// what [`super::Kind::Secret`] is seen at, a token in a provider's
/// documented shape or a private key's block, or it's where a tool keeps
/// one by the tool's own name for it, case aside: an SSH private key's
/// default names, `.netrc` and `_netrc`, `.pgpass`, `.git-credentials`,
/// `.npmrc`, `.pypirc`, `.htpasswd`, a kubeconfig, Docker's `config.json`,
/// `.dockercfg` and `.dockerconfigjson`, the AWS CLI's `credentials`,
/// dotenv's `.env` and `.env.*`, direnv's `.envrc`, and keys, key stores,
/// age's and `OpenVPN`'s files, Terraform's states and variables by their
/// extensions. A public key, `id_rsa.pub`, isn't. Nothing else is looked
/// for. Without `bytes` only the path says.
#[must_use]
pub fn keeps_secrets(path: &BStr, bytes: Option<&[u8]>) -> bool {
    holds_credentials(path) || bytes.is_some_and(super::sure::has_secret)
}

/// The paths of [`keeps_secrets`].
fn holds_credentials(path: &BStr) -> bool {
    const NAMES: [&[u8]; 18] = [
        b".dockercfg",
        b".dockerconfigjson",
        b".envrc",
        b".git-credentials",
        b".htpasswd",
        b".netrc",
        b".npmrc",
        b".pgpass",
        b".pypirc",
        b"_netrc",
        b"terraform.tfstate.backup",
        b"id_dsa",
        b"id_ecdsa",
        b"id_ecdsa_sk",
        b"id_ed25519",
        b"id_ed25519_sk",
        b"id_rsa",
        b"kubeconfig",
    ];
    const EXTENSIONS: [&[u8]; 16] = [
        b"age",
        b"der",
        b"jks",
        b"kdbx",
        b"key",
        b"keystore",
        b"kubeconfig",
        b"ovpn",
        b"p12",
        b"p8",
        b"pem",
        b"pfx",
        b"pkcs12",
        b"ppk",
        b"tfstate",
        b"tfvars",
    ];
    let path = path.to_ascii_lowercase();
    let mut folders = path.rsplit(|&b| b == b'/');
    let name = folders.next().unwrap_or_default();
    let folder = folders.next();
    let extension = name.rsplit_once_str(".").map(|(_, of)| of);
    NAMES.contains(&name)
        || name == b".env"
        || name.starts_with(b".env.")
        || extension.is_some_and(|of| EXTENSIONS.contains(&of))
        || (name == b"config" && folder == Some(b".kube"))
        || (name == b"config.json" && folder == Some(b".docker"))
        || (name == b"credentials" && folder == Some(b".aws"))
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

    /// A manifest or a lock file by the name its tool reads, and nothing by
    /// a word in its path.
    #[test]
    fn a_tools_name_says_what_is_touched() {
        for path in [
            "web/package.json",
            "Cargo.lock",
            "go.mod",
            "requirements.txt",
            "app/app.csproj",
        ] {
            assert_eq!(touch(path), Some(Touch::Dependencies), "{path}");
        }
        for path in [
            "requirements-dev.txt",
            "vendor/x/go.mod",
            "db/migrations/0002_more.sql",
            "src/auth/login.ts",
            "deploy/secrets.yaml",
            "Dockerfile",
            "infra/main.tf",
            "config/app.toml",
            "docs/openapi.yaml",
        ] {
            assert_eq!(touch(path), None, "{path}");
        }
    }

    /// Credentials by what's in a file, or by the name a tool keeps them
    /// under, and never by a word in a path.
    #[test]
    fn what_may_hold_secrets() {
        for path in [
            ".env",
            "web/.env.production",
            ".env.example",
            "tests/fixtures/server.pem",
            "certs/server.key",
            "store.p12",
            ".ssh/id_rsa",
            ".aws/credentials",
            ".kube/config",
            ".docker/config.json",
            ".npmrc",
            ".netrc",
            ".pypirc",
            "kubeconfig",
            "terraform.tfstate",
            "terraform.tfstate.backup",
            "prod.tfvars",
            ".envrc",
            ".htpasswd",
            ".dockercfg",
            "release.keystore",
            "AuthKey.p8",
            "client.ovpn",
            "secrets.age",
        ] {
            assert!(keeps_secrets(path.into(), None), "{path}");
        }
        for path in [
            "deploy/secrets.yaml",
            "config/db_password.txt",
            "src/secrets.go",
            "id_rsa.pub",
            ".ssh/config",
            "config/app.yaml",
        ] {
            assert!(!keeps_secrets(path.into(), None), "{path}");
        }
        // Split, so that this file isn't one that holds a key.
        let key = ["ghp_aB3dE6fG9", "hJ2kL5mN8pQ1rS4tU7vW0xY3zA6"].concat();
        let key = format!("token: \"{key}\"\n");
        let words = b"title: \"a change of the docs\"\n";
        assert!(keeps_secrets(
            "config/database.yml".into(),
            Some(key.as_bytes())
        ));
        assert!(!keeps_secrets("config/database.yml".into(), Some(words)));
    }

    /// What's in a file holds it back only as a provider's token or a
    /// private key: nothing is read for a key's name or a value's look.
    #[test]
    fn only_a_providers_token_or_a_private_key_is_kept_back() {
        // Put together, so that this file isn't one that holds a key.
        let block = ["-----BEGIN RSA ", "PRIVATE KEY-----\n"].concat();
        let body = format!("{block}{}\n-----END RSA PRIVATE KEY-----\n", "M".repeat(64));
        assert!(keeps_secrets("deploy/a.txt".into(), Some(body.as_bytes())));
        let pass = ["hun", "ter2", "hunter"].concat();
        for (path, text) in [
            ("config/database.yml", format!("password: \"{pass}\"\n")),
            ("config/app.yml", format!("url: postgres://u:{pass}@h\n")),
            ("deploy/prod.vars", format!("DB_PASSWORD={pass}\n")),
        ] {
            assert!(
                !keeps_secrets(path.into(), Some(text.as_bytes())),
                "{path}: {text}"
            );
        }
        // A tool's own names, case aside.
        for path in [".ENV", "ID_RSA", "certs/Server.PEM", ".NPMRC"] {
            assert!(keeps_secrets(path.into(), None), "{path}");
        }
    }

    #[test]
    fn each_kind_has_its_files() {
        let found = overview(&["go.mod", "a.rs", "db/migrations/1.sql", "go.sum"]).touches();
        assert_eq!(
            found,
            [Touched {
                what: Touch::Dependencies,
                files: vec![0, 3],
            }]
        );
    }
}
