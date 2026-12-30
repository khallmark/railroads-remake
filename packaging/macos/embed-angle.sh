#!/bin/sh
# Supply an absolute directory of matching, universal ANGLE XCFrameworks.
set -eu
app=$1
src=${SMR_ANGLE_XCFRAMEWORKS:-target/ANGLESwiftUI/ANGLESwiftUI}
if [ -z "${SMR_ANGLE_XCFRAMEWORKS:-}" ] && [ ! -d "$src" ]; then
    echo "Building without optional ANGLE frameworks"
    exit 0
fi
mkdir -p "$app/Contents/Frameworks"
for lib in libGLESv2 libEGL; do
    dest="$app/Contents/Frameworks/$lib.framework"
    ditto "$src/$lib.xcframework/macos-arm64_x86_64/$lib.framework" "$dest"
    archs=$(lipo -archs "$dest/$lib")
    for arch in arm64 x86_64; do
        case " $archs " in *" $arch "*) ;; *) echo "$lib lacks $arch" >&2; exit 1 ;; esac
    done
    codesign --force --sign - "$dest"
done
