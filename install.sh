#!/bin/sh
# Installs dffy from a GitHub release, with the plugins released with it in the
# dffy-plugins folder beside it.
#
#   curl -fsSL https://raw.githubusercontent.com/amalucelli/dffy/main/install.sh | sh
#
# Options:
#   --plugin NAME     ignored: every plugin comes with dffy. Accepted so that older
#                     install commands still work. The config's plugins setting picks
#                     which ones dffy uses.
#
# Environment:
#   DFFY_PLUGINS      ignored, as --plugin is
#   DFFY_VERSION      release tag to install, e.g. v0.1.0 (default: the latest release)
#   DFFY_INSTALL_DIR  where to put the binaries (default: $HOME/.local/bin)
#   DFFY_BASE_URL     directory URL holding the archives and checksums.txt, overriding
#                     the GitHub release; for testing against a local build
#
# Archive names must match the archives section of .goreleaser.yaml.

set -eu

repo="amalucelli/dffy"

say() {
	printf 'dffy-install: %s\n' "$*" >&2
}

die() {
	say "error: $*"
	exit 1
}

has() {
	command -v "$1" >/dev/null 2>&1
}

detect_os() {
	case "$(uname -s)" in
	Linux)
		# The Linux builds link glibc.
		if has ldd && ldd --version 2>&1 | grep -qi musl; then
			die "no build for musl libc; build from source with: cargo install --git https://github.com/$repo dffy"
		fi
		echo linux
		;;
	Darwin) echo darwin ;;
	*) die "unsupported OS: $(uname -s); releases cover Linux and macOS" ;;
	esac
}

detect_arch() {
	case "$(uname -m)" in
	x86_64 | amd64)
		# A shell under Rosetta reports x86_64 on Apple silicon; prefer the native build.
		if [ "$1" = darwin ] && [ "$(sysctl -n sysctl.proc_translated 2>/dev/null || true)" = 1 ]; then
			echo arm64
		else
			echo amd64
		fi
		;;
	aarch64 | arm64) echo arm64 ;;
	*) die "unsupported architecture: $(uname -m); releases cover x86_64 and aarch64" ;;
	esac
}

# download URL DEST
download() {
	if has curl; then
		# DFFY_BASE_URL may point at a local build over file:// or plain http.
		case "$1" in
		https://*) curl --proto '=https' --tlsv1.2 -fsSL --retry 3 -o "$2" "$1" || die "download failed: $1" ;;
		*) curl -fsSL --retry 3 -o "$2" "$1" || die "download failed: $1" ;;
		esac
	elif has wget; then
		wget -q -O "$2" "$1" || die "download failed: $1"
	else
		die "curl or wget is required"
	fi
}

sha256() {
	if has sha256sum; then
		sha256sum "$1" | cut -d ' ' -f 1
	elif has shasum; then
		shasum -a 256 "$1" | cut -d ' ' -f 1
	else
		die "sha256sum or shasum is required to verify the download"
	fi
}

parse_args() {
	plugin_flag=""
	while [ $# -gt 0 ]; do
		case "$1" in
		--plugin)
			[ $# -ge 2 ] || die "--plugin needs a name"
			plugin_flag=1
			shift 2
			;;
		--plugin=*)
			plugin_flag=1
			shift
			;;
		*) die "unknown option '$1'" ;;
		esac
	done
	if [ -n "$plugin_flag" ] || [ -n "${DFFY_PLUGINS:-}" ]; then
		say "every plugin now comes with dffy, so --plugin and DFFY_PLUGINS are ignored; the plugins setting in dffy's config picks which ones it uses"
	fi
}

# fetch ARCHIVE: download ARCHIVE into $tmp, verify it against checksums.txt and
# extract it into $tmp/archive.
fetch() {
	download "$base/$1" "$tmp/$1"
	expected=$(awk -v name="$1" '$2 == name { print $1 }' "$tmp/checksums.txt")
	[ -n "$expected" ] || die "$1 is not listed in checksums.txt"
	actual=$(sha256 "$tmp/$1")
	[ "$actual" = "$expected" ] || die "checksum mismatch for $1: expected $expected, got $actual"
	mkdir "$tmp/archive"
	tar -xzf "$tmp/$1" -C "$tmp/archive" || die "cannot extract $1"
	[ -f "$tmp/archive/dffy" ] || die "$1 has no dffy in it"
}

# unquarantine PATH: on macOS, let PATH, a file or a folder, run though it was downloaded.
unquarantine() {
	if [ "$os" = darwin ]; then
		xattr -dr com.apple.quarantine "$1" 2>/dev/null || true
	fi
}

# place_dffy: move dffy from the archive into $install_dir.
place_dffy() {
	# Copy next to the target and rename, so a running binary is never overwritten in place.
	cp "$tmp/archive/dffy" "$install_dir/.dffy.tmp" || die "cannot write to $install_dir"
	chmod 755 "$install_dir/.dffy.tmp"
	mv -f "$install_dir/.dffy.tmp" "$install_dir/dffy"
	unquarantine "$install_dir/dffy"

	# stdin is closed so a binary that reads it can't eat the rest of a piped script.
	say "installed $("$install_dir/dffy" --version </dev/null 2>/dev/null || echo dffy) to $install_dir/dffy"
}

# place_plugins: replace the plugin folder beside dffy with the archive's, then
# remove the copies of those plugins that older versions of this script put in
# $install_dir itself, which dffy would otherwise still list.
place_plugins() {
	folder=dffy-plugins
	# Releases before the folder have none: their plugins stay where they are.
	[ -d "$tmp/archive/$folder" ] || return 0
	rm -rf "$install_dir/.$folder.tmp"
	cp -R "$tmp/archive/$folder" "$install_dir/.$folder.tmp" || die "cannot write to $install_dir"
	chmod 755 "$install_dir/.$folder.tmp" "$install_dir/.$folder.tmp"/*
	unquarantine "$install_dir/.$folder.tmp"
	rm -rf "$install_dir/$folder"
	mv "$install_dir/.$folder.tmp" "$install_dir/$folder"

	names=""
	for plugin in "$install_dir/$folder"/*; do
		name=$(basename "$plugin")
		names="${names:+$names, }$name"
		if [ -f "$install_dir/$name" ]; then
			rm -f "$install_dir/$name"
			say "removed $install_dir/$name: it now comes with dffy"
		fi
	done
	say "installed the plugins $names to $install_dir/$folder"
}

main() {
	parse_args "$@"

	os=$(detect_os)
	arch=$(detect_arch "$os")

	version=${DFFY_VERSION:-}
	case "$version" in
	"" | v*) ;;
	*) version="v$version" ;;
	esac
	if [ -n "${DFFY_BASE_URL:-}" ]; then
		base=${DFFY_BASE_URL%/}
	elif [ -n "$version" ]; then
		base="https://github.com/$repo/releases/download/$version"
	else
		base="https://github.com/$repo/releases/latest/download"
	fi

	install_dir=${DFFY_INSTALL_DIR:-${HOME:?HOME is not set; set DFFY_INSTALL_DIR}/.local/bin}

	tmp=$(mktemp -d) || die "cannot create a temporary directory"
	trap 'rm -rf "$tmp"' EXIT
	trap 'exit 130' INT
	trap 'exit 143' TERM

	say "downloading dffy${version:+ $version}"
	download "$base/checksums.txt" "$tmp/checksums.txt"
	# The archive is verified before anything is installed.
	fetch "dffy_${os}_${arch}.tar.gz"

	mkdir -p "$install_dir" || die "cannot create $install_dir"
	place_dffy
	place_plugins

	case ":${PATH:-}:" in
	*":$install_dir:"*) ;;
	*) say "$install_dir is not on your PATH; add it in your shell profile, e.g. export PATH=\"$install_dir:\$PATH\"" ;;
	esac
}

# Called last, so a download cut short by the pipe runs nothing.
main "$@"
