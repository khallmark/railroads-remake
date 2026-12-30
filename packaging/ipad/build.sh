#!/bin/bash
set -euo pipefail
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:$PATH"
cd "$SRCROOT/../.."
case "$PLATFORM_NAME" in
    iphonesimulator) target=aarch64-apple-ios-sim; slice=ios-arm64_x86_64-simulator ;;
    iphoneos) target=aarch64-apple-ios; slice=ios-arm64 ;;
    *) echo "Unsupported platform $PLATFORM_NAME" >&2; exit 1 ;;
esac
angle=${SMR_ANGLE_XCFRAMEWORKS:-"$PWD/target/ANGLESwiftUI/ANGLESwiftUI"}
profile=debug
flags=()
if [ "$CONFIGURATION" = Release ]; then
    flags+=(--release)
    profile=release
fi
# A standard Rust installation with the iOS targets installed needs no extra flags.
if [ "${SMR_BUILD_STD:-0}" = 1 ]; then
    flags+=(-Zbuild-std=std,panic_abort)
fi
export CARGO_TARGET_DIR="$PWD/target"
cargo build --locked --bin smr-game -p smr-game --target "$target" ${flags[@]+"${flags[@]}"}
install -m 755 "$CARGO_TARGET_DIR/$target/$profile/smr-game" "$TARGET_BUILD_DIR/$EXECUTABLE_PATH"
frameworks="$TARGET_BUILD_DIR/$FRAMEWORKS_FOLDER_PATH"
# Native Metal and ES builds also work without the optional ANGLE distribution.
if [[ ! -d "$angle" && -z "${SMR_ANGLE_XCFRAMEWORKS:-}" ]]; then
    rm -rf "$frameworks/libEGL.framework" "$frameworks/libGLESv2.framework"
    exit 0
fi
mkdir -p "$frameworks"
for name in libGLESv2 libEGL; do
    src="$angle/$name.xcframework/$slice/$name.framework"
    dest="$frameworks/$name.framework"
    ditto "$src" "$dest"
    lipo "$src/$name" -thin arm64 -output "$dest/$name" 2>/dev/null || cp "$src/$name" "$dest/$name"
    if [ "$CODE_SIGNING_ALLOWED" != NO ]; then
        codesign --force --sign "${EXPANDED_CODE_SIGN_IDENTITY:--}" "$dest"
    fi
done
