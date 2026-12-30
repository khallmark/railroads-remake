#!/bin/bash
set -euo pipefail
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:$PATH"
cd "$SRCROOT/../.."
case "$PLATFORM_NAME" in
    iphonesimulator) target=aarch64-apple-ios-sim ;;
    iphoneos) target=aarch64-apple-ios ;;
    *) echo "Unsupported platform $PLATFORM_NAME" >&2; exit 1 ;;
esac
profile=debug
flags=()
if [ "${SMR_MULTIPLAYER:-0}" = 1 ]; then
    flags+=(--features multiplayer)
    cp LICENSE THIRD-PARTY-NOTICES.txt MULTIPLAYER-NOTICES.txt "$TARGET_BUILD_DIR/$UNLOCALIZED_RESOURCES_FOLDER_PATH/"
fi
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
