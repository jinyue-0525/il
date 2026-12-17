#!/bin/bash
set -euo pipefail

native="${IL_NATIVE_DIR:-$PWD/native}"
out="${IL_RELEASE_DIR:-$PWD/release}"
mkdir -p "$out"
out=$(cd "$out" && pwd)
stage=$(mktemp -d "$out/.stage.XXXXXXXX")
trap 'rm -r "$stage"' EXIT
version=$(sed -n 's/^version = "\(.*\)"/\1/p' crates/il/Cargo.toml)
tag="v$version"
printf '%s\n' "$version" > "$out/il-native-version.txt"
mkdir -p "$stage/bin" "$stage/scripts"
cp package.json README.md LICENSE NOTICE install.sh "$stage/"
cp scripts/npm-install.cmd "$stage/scripts/"

for target in darwin-arm64 darwin-x64 win32-x64; do
  case "$target" in
    darwin-*) binary=il; name="il-$target" ;;
    win32-x64) binary=il.exe; name=il.exe ;;
  esac
  install -m 755 "$native/$target/$binary" "$stage/$binary"
  archive="il-$target.tar.gz"
  COPYFILE_DISABLE=1 tar -czf "$out/$archive" -C "$stage" "$binary" LICENSE NOTICE
  mv "$stage/$binary" "$stage/bin/$name"
  (cd "$out" && shasum -a 256 "$archive" > "$archive.sha256")
done

sed -e "s/@TAG@/$tag/g" -e "s/@VERSION@/$version/g" \
  -e "s/@ARM_SHA@/$(cut -d' ' -f1 "$out/il-darwin-arm64.tar.gz.sha256")/" \
  -e "s/@INTEL_SHA@/$(cut -d' ' -f1 "$out/il-darwin-x64.tar.gz.sha256")/" \
  scripts/il.rb.in > "$out/il.rb"
filename=$(cd "$stage" && npm pack --ignore-scripts --silent --pack-destination "$out")
mv "$out/$filename" "$out/il.tgz"
(cd "$out" && shasum -a 256 il.tgz > il.tgz.sha256)
