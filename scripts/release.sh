#!/bin/bash
set -euo pipefail

version=$(node -p "require('./package.json').version")
tag="v$version"
out="${IL_RELEASE_DIR:-$PWD/release}"
mkdir -p "$out"
npm run build
filename=$(npm pack --silent --pack-destination "$out")
mv "$out/$filename" "$out/il.tgz"

for arch in arm64 x64; do
  stage=$(mktemp -d "$out/.stage.XXXXXXXX")
  mkdir "$stage/il"
  tar -xzf "$out/il.tgz" --strip-components=1 -C "$stage/il"
  cp package-lock.json install.sh "$stage/il/"
  cp bin/il-local "$stage/il/bin/"
  (cd "$stage/il" && npm ci --os=darwin --cpu="$arch" --omit=dev --ignore-scripts --no-audit --no-fund)
  archive="il-darwin-$arch.tar.gz"
  COPYFILE_DISABLE=1 tar -czf "$out/$archive" -C "$stage" il
  rm -r "$stage"
  (cd "$out" && shasum -a 256 "$archive" > "$archive.sha256")
done

sed -e "s/@TAG@/$tag/g" -e "s/@VERSION@/$version/g" \
  -e "s/@ARM_SHA@/$(cut -d' ' -f1 "$out/il-darwin-arm64.tar.gz.sha256")/" \
  -e "s/@INTEL_SHA@/$(cut -d' ' -f1 "$out/il-darwin-x64.tar.gz.sha256")/" \
  scripts/il.rb.in > "$out/il.rb"
(cd "$out" && shasum -a 256 il.tgz > il.tgz.sha256)
