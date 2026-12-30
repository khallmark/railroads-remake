#!/bin/sh
# Builds the program for both processors of the Mac and packs it: Railroads-RE-macos.zip, on next
# Railroads-RE-Extended-macos.zip. Use --super for a local native app using Metal.
set -eu
cd "$(dirname "$0")/.."
. packaging/edition.sh
. packaging/flags.sh
export CARGO_ENCODED_RUSTFLAGS="$flags" MACOSX_DEPLOYMENT_TARGET=11.0
target=${CARGO_TARGET_DIR:-target}
if [ "${1:-}" = --super ]; then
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
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
if [ "${1:-}" = --super ]; then
  cp "$target/release/smr-game" "$app/Contents/MacOS/$exe"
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
# Assets.car holds the layered icon and plain pictures of it for systems before macOS 26. This needs Xcode 26.
xcrun actool packaging/apple/AppIcon.icon --compile "$app/Contents/Resources" --app-icon AppIcon --platform macosx \
  --target-device mac --minimum-deployment-target "$MACOSX_DEPLOYMENT_TARGET" --warnings --errors \
  --output-partial-info-plist "$target/AppIcon.plist" > "$target/AppIcon.log" || true
[ -f "$app/Contents/Resources/Assets.car" ] || {
  cat "$target/AppIcon.log" >&2
  echo "The icon did not compile. Use Xcode 26 or newer." >&2
  exit 1
}
cp LICENSE THIRD-PARTY-NOTICES.txt "$app/Contents/Resources/"
sh packaging/macos/embed-angle.sh "$app"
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
