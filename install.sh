#!/bin/bash
set -euo pipefail

store="$HOME/.local/share/il"
if [ -e "$store/cli" ] && [ ! -f "$store/cli/.il-release" ]; then
  echo "Existing directory is not managed by il: $store/cli" >&2
  exit 1
fi
release="https://github.com/jinyue-0525/il/releases/latest/download"
node_version="24.24.0"
case "$(uname -sm)" in
  "Darwin arm64") arch=arm64; node_sha=a729e07b7a04780eaf657544ab0a6d6c25a64a06f835cbc4caf50d9fe4126e14 ;;
  "Darwin x86_64") arch=x64; node_sha=584e8ea7a28ae61bd74d550c23883026b6febf7c0def35588a0ff62128875272 ;;
  *) echo "il requires an Apple Silicon or Intel Mac" >&2; exit 1 ;;
esac

mkdir -p "$store" "$HOME/.local/bin"
work=$(mktemp -d "$store/.install.XXXXXXXX")
trap 'rm -r "$work"' EXIT
cd "$work"

fetch() {
  curl -fsSL --proto '=https' --proto-redir '=https' "$1" -o "$2"
}
export PATH="$store/node/bin:$PATH"
if ! command -v node >/dev/null || ! command -v npm >/dev/null || ! node -e 'const [major,minor,patch]=process.versions.node.split(".").map(Number);process.exitCode=Number(major<22 || (major===22 && (minor<22 || minor===22 && patch<2)))'; then
  fetch "https://nodejs.org/dist/v$node_version/node-v$node_version-darwin-$arch.tar.gz" node.tar.gz
  echo "$node_sha  node.tar.gz" | shasum -a 256 -c -
  mkdir -p "$store/node"
  tar -xzf node.tar.gz --strip-components=1 -C "$store/node"
fi

if [ "${IL_CHANNEL:-}" = main ] || [ -f "$store/cli/.il-main" ]; then
  fetch "https://codeload.github.com/jinyue-0525/il/tar.gz/refs/heads/main" source.tar.gz
  mkdir il
  tar -xzf source.tar.gz --strip-components=1 -C il
  (cd il && npm ci --include=dev --ignore-scripts --no-audit --no-fund && npm run build &&
    npm prune --omit=dev --ignore-scripts --no-audit --no-fund)
  touch il/.il-main
else
  archive="il-darwin-$arch.tar.gz"
  fetch "$release/$archive" "$archive"
  fetch "$release/$archive.sha256" "$archive.sha256"
  shasum -a 256 -c "$archive.sha256"
  tar -xzf "$archive"
fi
touch il/.il-release
if [ -d "$store/cli" ]; then mv "$store/cli" previous; fi
mv il "$store/cli"
if ! node "$store/cli/dist/setup.js"; then
  mv "$store/cli" failed
  if [ -d previous ]; then mv previous "$store/cli"; fi
  exit 1
fi
case ":$PATH:" in
  *":$HOME/.local/bin:"*) ;;
  *)
    case "${SHELL:-}" in
      */zsh) profile="$HOME/.zshrc" ;;
      */bash) profile="$HOME/.bash_profile" ;;
      *) profile="$HOME/.profile" ;;
    esac
    line='export PATH="$HOME/.local/bin:$PATH"'
    grep -Fqx "$line" "$profile" 2>/dev/null || printf '\n%s\n' "$line" >> "$profile"
    printf 'Restart your shell or run: %s\n' "$line"
    ;;
esac
"$HOME/.local/bin/il" doctor
