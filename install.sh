#!/bin/bash
set -euo pipefail

case "$(uname -sm)" in
  "Darwin arm64") arch=arm64 ;;
  "Darwin x86_64") arch=x64 ;;
  *) echo "il requires an Apple Silicon or Intel Mac" >&2; exit 1 ;;
esac

if [ "${1:-}" = --npm ]; then
  cp "bin/il-darwin-$arch" bin/il.exe
  chmod +x bin/il.exe
  exec bin/il.exe setup --server npm
fi

store="$HOME/.local/share/il"
cli="$store/cli"
if [ -e "$cli" ] && [ ! -f "$cli/.il-release" ]; then
  echo "Existing directory is not managed by il: $cli" >&2
  exit 1
fi
mkdir -p "$store"
work=$(mktemp -d "$store/.install.XXXXXXXX")
trap 'rm -r "$work"' EXIT

base='https://github.com/jinyue-0525/il/releases'
release="$base/latest/download"
marker=il-native-version.txt
archive="il-darwin-$arch.tar.gz"
fetch() {
  if [ -n "${IL_RELEASE_DIR:-}" ]; then
    cp "$IL_RELEASE_DIR/$1" "$work/$1"
  else
    curl -fsSL --proto '=https' --proto-redir '=https' "$release/$1" -o "$work/$1"
  fi
}

if ! fetch "$marker"; then
  echo "Native il release metadata unavailable. The legacy Node.js release cannot be installed by this installer." >&2
  exit 1
fi
release="$base/download/v$(cat "$work/$marker")"
fetch "$archive"
fetch "$archive.sha256"
(cd "$work" && shasum -a 256 -c "$archive.sha256" && tar -xzf "$archive" il)
chmod +x "$work/il"
mkdir -p "$cli"
touch "$cli/.il-release"
mv "$work/il" "$cli/il"
"$cli/il" setup --server release
