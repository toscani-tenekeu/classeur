#!/usr/bin/env bash
# Installs or upgrades Classeur on a Linux server:
#
#   curl -fsSL https://raw.githubusercontent.com/toscani-tenekeu/classeur/main/install.sh | sudo bash
#
# Downloads the Classeur program for this processor (x86_64 or aarch64) from the latest GitHub
# release, checks it against its checksum, and runs `classeur install`, which does the rest:
# the archive tools, the folders, the service, and moving a 0.x install over (its data is kept).
#
# Optional settings, given as environment variables:
#   CLASSEUR_DIR       where to install            (default /opt/classeur)
#   CLASSEUR_HOST      address to listen on        (default 0.0.0.0)
#   CLASSEUR_PORT      port to listen on           (default 7080)
#   CLASSEUR_URL       public address, if you put Classeur behind a domain name
#   CLASSEUR_VERSION   a release to install, like v1.0.0, instead of the latest
#   CLASSEUR_BINARY    install this program file instead of downloading one
set -euo pipefail

REPO="toscani-tenekeu/classeur"

say() { printf '\n==> %s\n' "$1"; }
die() { printf 'Error: %s\n' "$1" >&2; exit 1; }

[ "$(id -u)" -eq 0 ] || die "run this script as root (sudo bash install.sh)."
[ "$(uname -s)" = "Linux" ] || die "Classeur runs on Linux only."
case "$(uname -m)" in
  x86_64 | amd64) ARCH=x86_64 ;;
  aarch64 | arm64) ARCH=aarch64 ;;
  *) die "Classeur needs a 64-bit x86 or ARM processor; this one is $(uname -m)." ;;
esac

tmp="$(mktemp)"
trap 'rm -f "$tmp"' EXIT

if [ -n "${CLASSEUR_BINARY:-}" ]; then
  cp "$CLASSEUR_BINARY" "$tmp"
else
  if [ -n "${CLASSEUR_VERSION:-}" ]; then
    url="https://github.com/$REPO/releases/download/$CLASSEUR_VERSION/classeur-$ARCH-linux"
  else
    url="https://github.com/$REPO/releases/latest/download/classeur-$ARCH-linux"
  fi
  if command -v curl >/dev/null 2>&1; then
    get() { curl -fsSL --retry 3 "$@"; }
  elif command -v wget >/dev/null 2>&1; then
    get() { if [ "$1" = -o ]; then wget -qO "$2" "$3"; else wget -qO- "$1"; fi; }
  else
    die "curl or wget is needed to download Classeur."
  fi
  say "Downloading $url"
  get -o "$tmp" "$url" || die "the download failed."
  sum="$(get "$url.sha256" | awk '{print $1}')" || die "could not download the checksum."
  if [ -z "$sum" ] || [ "$sum" != "$(sha256sum "$tmp" | awk '{print $1}')" ]; then
    die "the download does not match its checksum. Try again."
  fi
fi

chmod 755 "$tmp"
"$tmp" version >/dev/null || die "the downloaded program does not run on this server."
"$tmp" install
