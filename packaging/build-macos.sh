#!/bin/sh
# Builds the program for both processors of the Mac and packs it: Railroads-RE-macos.zip, on next
# Railroads-RE-Extended-macos.zip. Run it on a Mac.
set -eu
cd "$(dirname "$0")/.."
. packaging/edition.sh
. packaging/flags.sh
export CARGO_ENCODED_RUSTFLAGS="$flags" MACOSX_DEPLOYMENT_TARGET=11.0
target=${CARGO_TARGET_DIR:-target}
rustup target add aarch64-apple-darwin x86_64-apple-darwin
for t in aarch64 x86_64; do
  cargo build --locked --release -p smr-game --bin smr-game --target "$t-apple-darwin"
done
pkg="$target/pkg"; app="$pkg/$name.app"
rm -rf "$pkg" "$target/AppIcon.iconset" "$name-macos.zip"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$target/AppIcon.iconset"
lipo -create -output "$app/Contents/MacOS/$name" \
  "$target/aarch64-apple-darwin/release/smr-game" "$target/x86_64-apple-darwin/release/smr-game"
sh packaging/check-paths.sh "$app/Contents/MacOS/$name"
cp packaging/macos/Info.plist "$app/Contents/Info.plist"
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)
for key in CFBundleVersion CFBundleShortVersionString; do
  plutil -replace $key -string "${version%%-*}" "$app/Contents/Info.plist"
done
for key in CFBundleName CFBundleDisplayName CFBundleExecutable; do
  plutil -replace $key -string "$name" "$app/Contents/Info.plist"
done
id=$(printf '%s' "$name" | tr '[:upper:]' '[:lower:]')
plutil -replace CFBundleIdentifier -string "io.github.gluchy1.$id" "$app/Contents/Info.plist"
for n in 16 32 128 256; do
  sips -z $n $n packaging/macos/icon.png --out "$target/AppIcon.iconset/icon_${n}x${n}.png" > /dev/null
  sips -z $((n * 2)) $((n * 2)) packaging/macos/icon.png --out "$target/AppIcon.iconset/icon_${n}x${n}@2x.png" > /dev/null
done
iconutil -c icns "$target/AppIcon.iconset" -o "$app/Contents/Resources/AppIcon.icns"
cp LICENSE THIRD-PARTY-NOTICES.txt "$app/Contents/Resources/"
cp packaging/README.txt "$pkg/README.txt"
sh packaging/macos/embed-angle.sh "$app"
codesign --force --sign - "$app"
ditto -c -k --norsrc --noextattr "$pkg" "$name-macos.zip"
echo "ready: $PWD/$name-macos.zip"
