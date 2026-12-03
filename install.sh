#!/bin/sh
# Installs Jinn on macOS or Linux from its GitHub releases.
#
#   curl -fsSL https://github.com/illindima/jinn/releases/latest/download/install.sh | sh
#
# Settings (environment variables):
#   JINN_VERSION      a release tag such as v0.2.0 (default: the latest release)
#   JINN_INSTALL_DIR  where the `jinn` binary goes (default: ~/.local/bin)
#   JINN_DOWNLOAD_URL where the archives are (default: the release on GitHub)
set -eu

REPO="illindima/jinn"

say() { printf 'jinn: %s\n' "$*"; }
fail() {
	printf 'jinn: error: %s\n' "$*" >&2
	exit 1
}

# The release target for this machine.
target() {
	os=$(uname -s)
	arch=$(uname -m)
	case "$arch" in
	x86_64 | amd64) arch=x86_64 ;;
	arm64 | aarch64) arch=aarch64 ;;
	*) fail "no build for the $arch processor; build from source: cargo install --git https://github.com/$REPO jinn" ;;
	esac
	case "$os" in
	Darwin)
		# A shell running under Rosetta reports x86_64 on Apple silicon: prefer the native build.
		if [ "$arch" = x86_64 ] && [ "$(sysctl -n hw.optional.arm64 2>/dev/null || echo 0)" = 1 ]; then
			arch=aarch64
		fi
		echo "$arch-apple-darwin"
		;;
	Linux) echo "$arch-unknown-linux-musl" ;;
	*) fail "no build for $os; on Windows use install.ps1 (see the README)" ;;
	esac
}

download() {
	if command -v curl >/dev/null 2>&1; then
		curl -fsSL --retry 3 -o "$2" "$1"
	elif command -v wget >/dev/null 2>&1; then
		wget -q -O "$2" "$1"
	else
		fail "curl or wget is needed"
	fi
}

sha256() {
	if command -v sha256sum >/dev/null 2>&1; then
		sha256sum "$1" | cut -d' ' -f1
	elif command -v shasum >/dev/null 2>&1; then
		shasum -a 256 "$1" | cut -d' ' -f1
	else
		fail "sha256sum or shasum is needed to check the download"
	fi
}

main() {
	target=$(target)
	if [ -n "${JINN_DOWNLOAD_URL:-}" ]; then
		base=$JINN_DOWNLOAD_URL
	elif [ -n "${JINN_VERSION:-}" ]; then
		base="https://github.com/$REPO/releases/download/$JINN_VERSION"
	else
		base="https://github.com/$REPO/releases/latest/download"
	fi
	dir=${JINN_INSTALL_DIR:-"$HOME/.local/bin"}
	archive="jinn-$target.tar.gz"

	tmp=$(mktemp -d)
	trap 'rm -rf "$tmp"' EXIT INT TERM

	say "downloading $archive"
	download "$base/$archive" "$tmp/$archive" || fail "could not download $base/$archive"
	download "$base/$archive.sha256" "$tmp/$archive.sha256" || fail "could not download the checksum"
	expected=$(cut -d' ' -f1 <"$tmp/$archive.sha256")
	actual=$(sha256 "$tmp/$archive")
	[ "$expected" = "$actual" ] || fail "checksum mismatch for $archive (expected $expected, got $actual)"

	tar -xzf "$tmp/$archive" -C "$tmp"
	mkdir -p "$dir"
	# Replace by renaming, so a running jinn keeps working.
	cp "$tmp/jinn-$target/jinn" "$dir/.jinn.new"
	chmod 755 "$dir/.jinn.new"
	mv -f "$dir/.jinn.new" "$dir/jinn"

	say "installed $("$dir/jinn" --version 2>/dev/null || echo jinn) to $dir/jinn"
	case ":$PATH:" in
	*":$dir:"*) say "run: jinn" ;;
	*)
		say "$dir is not on your PATH. Add it, e.g. for zsh:"
		say "  echo 'export PATH=\"$dir:\$PATH\"' >> ~/.zshrc && exec zsh"
		;;
	esac
}

main "$@"
