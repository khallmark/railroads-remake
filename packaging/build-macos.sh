#!/bin/sh
# Builds the program for both processors of the Mac and packs it: Railroads-RE-macos.zip, on next
# Railroads-RE-Extended-macos.zip. Use --super for a local native app with bundled ANGLE.
set -eu
cd "$(dirname "$0")/.."
. packaging/edition.sh
. packaging/flags.sh
export CARGO_ENCODED_RUSTFLAGS="$flags" MACOSX_DEPLOYMENT_TARGET=11.0
target=${CARGO_TARGET_DIR:-target}
if [ "${1:-}" = --super ]; then
  : "${SMR_ANGLE_DIR:?Set SMR_ANGLE_DIR to the trusted ANGLE library directory}"
  : "${SMR_ANGLE_NOTICES:?Set SMR_ANGLE_NOTICES to the matching license file}"
  test -f "$SMR_ANGLE_NOTICES" || { echo "Missing ANGLE notices" >&2; exit 1; }
  name="Railroads-RE Extended (Super)"
  exe=Railroads-RE-Super
  id=io.github.khallmark.railroads-re-super
  pkg="$target/super"
  cargo build --locked --release -p smr-game --bin smr-game
else
  exe="$name"
  id="io.github.gluchy1.$(printf '%s' "$name" | tr '[:upper:]' '[:lower:]')"
  pkg="$target/pkg"
  rustup target add aarch64-apple-darwin x86_64-apple-darwin
  for t in aarch64 x86_64; do
    cargo build --locked --release -p smr-game --bin smr-game --target "$t-apple-darwin"
  done
fi
app="$pkg/$name.app"
if [ "${1:-}" = --super ]; then
  rm -rf "$app"
else
  rm -rf "$pkg"
fi
rm -rf "$target/AppIcon.iconset"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$target/AppIcon.iconset"
if [ "${1:-}" = --super ]; then
  cp "$target/release/smr-game" "$app/Contents/MacOS/$exe"
  mkdir "$app/Contents/Frameworks"
  arch=$(lipo -archs "$target/release/smr-game")
  for lib in libEGL.dylib libGLESv2.dylib; do
    dest="$app/Contents/Frameworks/$lib"
    cp "$SMR_ANGLE_DIR/$lib" "$dest"
    lipo "$dest" -verify_arch "$arch"
    codesign --verify --strict "$dest"
  done
  cp "$SMR_ANGLE_NOTICES" "$app/Contents/Resources/$(basename "$SMR_ANGLE_NOTICES")"
else
  lipo -create -output "$app/Contents/MacOS/$exe" \
    "$target/aarch64-apple-darwin/release/smr-game" "$target/x86_64-apple-darwin/release/smr-game"
fi
sh packaging/check-paths.sh "$app/Contents/MacOS/$exe"
cp packaging/macos/Info.plist "$app/Contents/Info.plist"
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)
for key in CFBundleVersion CFBundleShortVersionString; do
  plutil -replace $key -string "${version%%-*}" "$app/Contents/Info.plist"
done
for key in CFBundleName CFBundleDisplayName; do
  plutil -replace $key -string "$name" "$app/Contents/Info.plist"
done
plutil -replace CFBundleExecutable -string "$exe" "$app/Contents/Info.plist"
plutil -replace CFBundleIdentifier -string "$id" "$app/Contents/Info.plist"
for n in 16 32 128 256; do
  sips -z $n $n packaging/macos/icon.png --out "$target/AppIcon.iconset/icon_${n}x${n}.png" > /dev/null
  sips -z $((n * 2)) $((n * 2)) packaging/macos/icon.png --out "$target/AppIcon.iconset/icon_${n}x${n}@2x.png" > /dev/null
done
iconutil -c icns "$target/AppIcon.iconset" -o "$app/Contents/Resources/AppIcon.icns"
cp LICENSE THIRD-PARTY-NOTICES.txt "$app/Contents/Resources/"
codesign --force --sign - "$app"
codesign --verify --deep --strict "$app"
if [ "${1:-}" = --super ]; then
  echo "ready: $app"
  exit 0
fi
cp packaging/README.txt "$pkg/README.txt"
rm -f "$name-macos.zip"
ditto -c -k --norsrc --noextattr "$pkg" "$name-macos.zip"
echo "ready: $PWD/$name-macos.zip"
