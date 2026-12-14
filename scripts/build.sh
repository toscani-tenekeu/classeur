#!/usr/bin/env bash
# Builds the release program for this machine's processor (x86_64 or aarch64): the web interface
# first (Bun and Vite), then one static musl binary with the interface inside.
#   scripts/build.sh [out dir]   (default dist)
# Writes <out>/classeur-<arch>-linux and its .sha256, the names the installer and the updater download.
set -euo pipefail
cd "$(dirname "$0")/.."
out=${1:-dist}

case "$(uname -m)" in
  x86_64 | amd64) arch=x86_64 ;;
  aarch64 | arm64) arch=aarch64 ;;
  *) echo "Unsupported processor: $(uname -m)" >&2; exit 1 ;;
esac
target="$arch-unknown-linux-musl"

(cd web && bun install --frozen-lockfile && bun run build)
(cd server && CLASSEUR_REQUIRE_WEB=1 cargo build --release --locked --target "$target")

mkdir -p "$out"
name="classeur-$arch-linux"
cp "server/target/$target/release/classeur" "$out/$name"
strip "$out/$name" 2>/dev/null || true
(cd "$out" && sha256sum "$name" > "$name.sha256")

v=$(tr -d '[:space:]' < VERSION)
got=$("$out/$name" version | awk '{print $2}')
[ "$got" = "$v" ] || { echo "The program says $got, VERSION says $v" >&2; exit 1; }
size=$(stat -c %s "$out/$name")
echo "$out/$name: $((size / 1024)) KB, version $got"
if [ "$size" -gt $((25 * 1024 * 1024)) ]; then
  echo "The program is over the 25 MB budget" >&2
  exit 1
fi
