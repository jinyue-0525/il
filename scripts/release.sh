#!/bin/bash
set -euo pipefail

version=$(node -p "require('./package.json').version")
tag="v$version"
out="${IL_RELEASE_DIR:-$PWD/release}"
mkdir -p "$out"
npm run build
filename=$(npm pack --silent --pack-destination "$out")
mv "$out/$filename" "$out/il.tgz"

for target in darwin-arm64 darwin-x64 win32-x64; do
  os="${target%-*}"
  arch="${target#*-}"
  stage=$(mktemp -d "$out/.stage.XXXXXXXX")
  mkdir "$stage/il"
  tar -xzf "$out/il.tgz" --strip-components=1 -C "$stage/il"
  cp package-lock.json "$stage/il/"
  case "$os" in
    darwin) cp install.sh "$stage/il/"; cp bin/il-local "$stage/il/bin/" ;;
    win32) cp install.ps1 "$stage/il/"; cp bin/il.cmd "$stage/il/bin/" ;;
  esac
  (cd "$stage/il" && npm ci --os="$os" --cpu="$arch" --omit=dev --ignore-scripts --no-bin-links --no-audit --no-fund)
  archive="il-$target.tar.gz"
  COPYFILE_DISABLE=1 tar -czf "$out/$archive" -C "$stage" il
  rm -r "$stage"
  (cd "$out" && shasum -a 256 "$archive" > "$archive.sha256")
done

sed -e "s/@TAG@/$tag/g" -e "s/@VERSION@/$version/g" \
  -e "s/@ARM_SHA@/$(cut -d' ' -f1 "$out/il-darwin-arm64.tar.gz.sha256")/" \
  -e "s/@INTEL_SHA@/$(cut -d' ' -f1 "$out/il-darwin-x64.tar.gz.sha256")/" \
  scripts/il.rb.in > "$out/il.rb"
(cd "$out" && shasum -a 256 il.tgz > il.tgz.sha256)
