#!/bin/sh
# Installs the newest Sage on a Mac:
#
#   curl -fsSL https://raw.githubusercontent.com/Aakshar-D/dots/master/install.sh | sh
#
# It reads the newest release's `latest.json`, downloads the app from this repository's
# releases and puts it in Applications. A file fetched this way is not marked as coming from
# the internet, so macOS does not stop it the first time it is opened.
#
# Set before running, when wanted:
#   SAGE_VERSION=0.5.4   installs that version, not the newest
#   SAGE_DRY_RUN=1       says what it would download, and stops
set -eu

repo="Aakshar-D/dots"
releases="https://github.com/$repo/releases"

fail() {
  echo "install: $1" >&2
  exit 1
}

# What the replacement of an installed Sage is in the middle of, for `cleanup`.
work=""
old=""
target=""
name=""

# Runs however the script ends, a Ctrl+C too. A Sage that was set aside and whose place is
# still empty goes back, so stopping half way never leaves a Mac without the Sage it had.
cleanup() {
  if [ -n "$old" ] && [ -e "$old" ] && [ ! -e "$target/$name" ]; then
    mv "$old" "$target/$name" || true
  fi
  # Never with an empty name: that would be a delete of everything.
  [ -z "$work" ] || rm -rf "${work:?}"
}

# Everything is in one function that the last line calls. `curl ... | sh` runs a script as it
# arrives: were the connection to drop half way, a script of plain lines would run its first
# half. Cut short, this one is a function without its end, and runs nothing.
main() {
  # A dry run is also the release's own check, which runs on other systems.
  if [ -z "${SAGE_DRY_RUN:-}" ] && [ "$(uname -s)" != "Darwin" ]; then
    fail "this installs Sage on a Mac. On Windows, use install.ps1 (see the README)."
  fi

  # The release to install: the newest, or the one asked for.
  base="$releases/latest/download"
  if [ -n "${SAGE_VERSION:-}" ]; then
    base="$releases/download/v${SAGE_VERSION#v}"
  fi

  # A manifest on disk is for the release's own check (tools/release/install.test.mjs).
  if [ -n "${SAGE_MANIFEST_FILE:-}" ]; then
    manifest=$(cat "$SAGE_MANIFEST_FILE")
  else
    manifest=$(curl -fsSL --retry 3 "$base/latest.json") ||
      fail "Sage's release could not be read from $base/latest.json. Check your connection, or the version asked for."
  fi
  # On one line, so a pattern can read across what were lines.
  manifest=$(printf '%s' "$manifest" | tr -d '\r\n')

  case "$(uname -m)" in
    arm64 | aarch64) platform="darwin-aarch64" ;;
    *) platform="darwin-x86_64" ;;
  esac

  version=$(printf '%s' "$manifest" | sed -n 's/^[^}]*"version" *: *"\([^"]*\)".*/\1/p')
  # The `url` of the manifest's entry for this platform.
  url=$(printf '%s' "$manifest" |
    sed -n "s/.*\"$platform\"[^}]*\"url\" *: *\"\([^\"]*\)\".*/\1/p")
  [ -n "$url" ] || fail "Sage ${version:-(unknown version)} has no Mac app."

  # Only a file of this repository's releases is ever installed.
  case "$url" in
    "$releases/download/"*) ;;
    *) fail "the release names a download outside $releases, so nothing was installed." ;;
  esac

  echo "Sage $version: $url"
  if [ -n "${SAGE_DRY_RUN:-}" ]; then
    exit 0
  fi

  # Asked before the download, not after it: an open Sage cannot be replaced.
  if pgrep -x Sage >/dev/null 2>&1 || pgrep -x dots-app >/dev/null 2>&1; then
    fail "Sage is running. Quit it (the menu bar icon, then Quit), and run this again."
  fi

  work=$(mktemp -d)
  trap cleanup EXIT
  trap 'exit 130' INT TERM HUP
  curl -fL --retry 3 --progress-bar "$url" -o "$work/sage.tar.gz" || fail "the download failed."
  tar -xzf "$work/sage.tar.gz" -C "$work" || fail "the download could not be unpacked."
  app=$(find "$work" -maxdepth 1 -name '*.app' | head -n 1)
  [ -n "$app" ] || fail "the download held no app."
  name=$(basename "$app")

  # Applications for everyone when this account may write there, else this account's own.
  target="/Applications"
  if [ ! -w "$target" ]; then
    target="$HOME/Applications"
    mkdir -p "$target"
    if [ -e "/Applications/$name" ]; then
      echo "This account may not change /Applications, so Sage goes in $target."
      echo "The older Sage in /Applications stays there; ask an administrator to remove it."
    fi
  fi

  # The Sage already there is set aside, and put back when the new one cannot take its place.
  if [ -e "$target/$name" ]; then
    mv "$target/$name" "$work/old.app" || fail "the Sage already in $target could not be replaced."
    old="$work/old.app"
  fi
  if ! mv "$app" "$target/$name"; then
    # What part of the new one arrived is removed, so that `cleanup` puts the old one back.
    rm -rf "${target:?}/${name:?}"
    fail "Sage could not be put in $target."
  fi
  echo "Sage $version is installed in $target."
  # Installed either way: where no window can be opened, that is said and is no failure.
  open "$target/$name" 2>/dev/null || echo "Open it from $target."
}

main
