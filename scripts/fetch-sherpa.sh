#!/usr/bin/env bash
# Fetches sherpa-onnx, the prebuilt library that hears you on a call, into the folder $1, and checks it against its pinned
# hash. SHERPA_ONNX_ARCHIVE_DIR then points the build at that folder: left to itself, the crate fetches it unchecked. A new
# version of the crate asks for a file that is not there, and stops the build until the lines below are its own.
set -euo pipefail

version=2.0.4
case "$(uname -s)-$(uname -m)" in
  Linux-x86_64) kind=linux-x64-static-lib hash=26b2dcc7d07885bf3d0662c656bd6f8bdd24f83dad024fead68b1571aba052ed ;;
  Darwin-arm64) kind=osx-arm64-static-lib hash=9ad41dac6b0dec78a6750a494eb596c9eadce91e0f232bfe1b361b1ced7cd25e ;;
  Darwin-x86_64) kind=osx-x64-static-lib hash=70a47de34c8a1708d80720940b3f197fefef690fd6837e1cbb1772527041a9a2 ;;
  MINGW*-x86_64) kind=win-x64-static-MT-Release-lib hash=e20324f24f74efd6977b7b17bd21f0304e019c49f57f03fc81b40302c29a2be3 ;;
  *) echo "sherpa-onnx has no pinned library for $(uname -sm)" >&2; exit 1 ;;
esac

name="sherpa-onnx-v$version-$kind.tar.bz2"
file="$1/$name"
mkdir -p "$1"
if [ ! -e "$file" ]; then
  curl -fL --no-progress-meter --retry 5 --retry-all-errors -o "$file" "https://github.com/k2-fsa/sherpa-onnx/releases/download/v$version/$name"
fi
found=$( (sha256sum "$file" 2>/dev/null || shasum -a 256 "$file") | cut -d ' ' -f 1)
# Windows' own sha256sum starts the line with a backslash when the path has one.
if [ "${found#\\}" != "$hash" ]; then
  rm "$file"
  echo "$name is not the file that was pinned: its sha256 is $found" >&2
  exit 1
fi
echo "$file"
