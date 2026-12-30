#!/bin/sh
# Builds the program for Windows and packs it: Railroads-RE-windows.zip, on next Railroads-RE-Extended-windows.zip.
# Run it in Git Bash.
set -eu
cd "$(dirname "$0")/.."
. packaging/edition.sh
. packaging/flags.sh
add "-Ctarget-feature=+crt-static"
export CARGO_ENCODED_RUSTFLAGS="$flags"
target=${CARGO_TARGET_DIR:-target}
build_game
rm -rf "$target/pkg" "$name-windows.zip"; mkdir "$target/pkg"
cp "$target/release/smr-game.exe" "$target/pkg/$name.exe"
powershell -NoProfile -ExecutionPolicy Bypass -File packaging/windows-resources.ps1 \
  -Program "$(cygpath -w "$target/pkg/$name.exe")" -Picture packaging/macos/icon.png -Title "$title" \
  -Version "$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)"
cp LICENSE THIRD-PARTY-NOTICES.txt packaging/README.txt "$target/pkg/"
if [ "${SMR_MULTIPLAYER:-0}" = 1 ]; then cat MULTIPLAYER-NOTICES.txt >> "$target/pkg/THIRD-PARTY-NOTICES.txt"; fi
sh packaging/check-paths.sh "$target/pkg/$name.exe"
zip="$PWD/$name-windows.zip"
if command -v 7z > /dev/null; then
  (cd "$target/pkg" && 7z a "$zip" . > /dev/null)
else
  "$(cygpath -u "$SYSTEMROOT")/System32/tar.exe" -a -c -f "$(cygpath -w "$zip")" -C "$(cygpath -w "$target/pkg")" "$name.exe" LICENSE THIRD-PARTY-NOTICES.txt README.txt
fi
echo "ready: $zip"
