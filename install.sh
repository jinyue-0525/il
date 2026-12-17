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

repo=jinyue-0525/il
base="https://github.com/$repo/releases"
release="$base/latest/download"
marker=il-native-version.txt
platform="darwin-$arch"
archive="il-$platform.tar.gz"
channel=${IL_CHANNEL:-}
if [ -z "$channel" ] && [ -f "$cli/.il-main" ]; then channel=main; fi

download() {
  curl -fsSL --proto '=https' --proto-redir '=https' "$1" -o "$work/$2"
}

fetch() {
  if [ -n "${IL_RELEASE_DIR:-}" ]; then
    cp "$IL_RELEASE_DIR/$1" "$work/$1"
  else
    download "$release/$1" "$1"
  fi
}

if [ "$channel" = main ] && [ -z "${IL_RELEASE_DIR:-}" ]; then
  api="https://api.github.com/repos/$repo/actions"
  download "$api/workflows/release.yml/runs?branch=main&event=workflow_dispatch&status=success&per_page=1" runs.json
  if ! run=$(plutil -extract workflow_runs.0.id raw -o - "$work/runs.json"); then
    echo "No successful native build on main" >&2
    exit 1
  fi
  download "$api/runs/$run/artifacts?name=$platform" artifacts.json
  if ! id=$(plutil -extract artifacts.0.id raw -o - "$work/artifacts.json") ||
     ! digest=$(plutil -extract artifacts.0.digest raw -o - "$work/artifacts.json") ||
     [ "$(plutil -extract artifacts.0.expired raw -o - "$work/artifacts.json")" != false ] ||
     [[ "$digest" != sha256:* ]]; then
    echo "No current verified $platform artifact for build $run" >&2
    exit 1
  fi
  if command -v gh >/dev/null && gh auth status --hostname github.com >/dev/null 2>&1; then
    gh api --hostname github.com "repos/$repo/actions/artifacts/$id/zip" > "$work/native.zip"
  else
    download "https://nightly.link/$repo/actions/artifacts/$id.zip" native.zip
  fi
  (cd "$work" && printf '%s  native.zip\n' "${digest#sha256:}" | shasum -a 256 -c -)
  unzip -p "$work/native.zip" il > "$work/il"
else
  if ! fetch "$marker"; then
    echo "Native il release metadata unavailable. The legacy Node.js release cannot be installed by this installer." >&2
    exit 1
  fi
  release="$base/download/v$(cat "$work/$marker")"
  fetch "$archive"
  fetch "$archive.sha256"
  (cd "$work" && shasum -a 256 -c "$archive.sha256" && tar -xzf "$archive" il)
fi
chmod +x "$work/il"
mkdir -p "$cli"
touch "$cli/.il-release"
mv "$work/il" "$cli/il"
"$cli/il" setup --server release
if [ "$channel" = main ]; then
  touch "$cli/.il-main"
elif [ -f "$cli/.il-main" ]; then
  rm "$cli/.il-main"
fi
