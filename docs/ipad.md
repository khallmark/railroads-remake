# Play Extended on iPad

This is a landscape, single-window development build for arm64 iPads. The UIKit
host gives the Metal renderer a CAMetalLayer. The game uses the same ANGLE ES 3
surface, Rust simulation and JSON save format as the Metal branch on macOS.
The iPad app contains no game data. Use the files from your own installation.

## First run

Choose **Import game data from Files** and select the **SMRailroadsData** folder
itself. It should contain Assets and Resource, possibly in lowercase. Bring a
local copy of that folder to Files first. Allow enough free space for an extra
copy. The picker checks the folder, copies it into temporary storage, checks
the copy, then moves it into the app's Documents folder. If a previous manual
copy was incomplete, the importer keeps it under an Incomplete- name.

A new game opens on US East with no competitors. Look for Dover near the bottom
and Wilmington above it. There is already a short length of track at Dover.

1. Tap **Track**, then the end of the starting track facing Wilmington. **Next end**
   selects a nearby end. Tap near Wilmington to preview the extension.
   Move the end until the price is acceptable, tap **Build**, then **Cancel** to
   leave the construction tool.
2. Tap **Station**, then tap the new track near Wilmington. Check the preview,
   tap **Build**, then **Cancel**.
3. Tap **Train**. With exactly two connected stations of your own, the route
   editor suggests both stops and cars. Review or edit them and tap **Buy train**.
4. Tap **Speed** once for 2×, again for ½× and again for 1×. **Pause** changes to **Play**. Watch the train
   reach the next station and deliver its first load.
5. **Save** replaces the quick save. **Load** asks before reloading it. A normal
   launch resumes that save when available. Save before leaving the app.
   Backgrounding pauses the display loop and cancels touches.

| Gesture | While exploring | While aiming a build |
| --- | --- | --- |
| Tap | Select an object or press a button | Set a preview point |
| One-finger drag | Pan the map | Aim with the marker 55 points above your finger |
| Pinch or twist | Zoom or turn around the fingers | Change view while keeping the target fixed in the world |
| Two fingers moving together | Slide vertically to tilt | Pan the map |
| Release | Finish the gesture | Keep the preview until **Build**, **Place** or **Cancel** |

**North** resets the heading. Track height uses **Lower**, **Ground** and **Raise**.
A finger lifting after a pinch cannot issue a tap. The initial pick of a track
end uses a tap. Aiming begins after that pick. Desktop dialogs outside the
first route still have small controls and keyboard-oriented interactions.

## Graphics driver

In **Options → Graphics**, choose **ANGLE (Metal)** to translate GL calls to Metal or
**OpenGL ES 3** to use the older system driver directly. ANGLE is the iPad default.
Translation can add overhead. OpenGL ES bypasses that work but uses a legacy API.
Press OK to save, close the app from the app switcher, then reopen it. Cancel
leaves the saved driver alone. This setting does not change saved railways.

## Build

Use an Apple silicon Mac with Xcode, the iOS SDK, XcodeGen and the project's
Rust toolchain. With rustup, install the targets from the repository root.

```sh
rustup target add aarch64-apple-ios-sim aarch64-apple-ios
xcodegen generate --spec packaging/ipad/project.yml
open packaging/ipad/Railroads.xcodeproj
```

Supply libEGL.xcframework and libGLESv2.xcframework built with ANGLE's Metal
backend. Set the Xcode build setting `SMR_ANGLE_XCFRAMEWORKS` to their parent
directory. The expected slices are `ios-arm64` and `ios-arm64_x86_64-simulator`.
The simulator and unsigned device builds here used prebuilt frameworks from
[ANGLESwiftUI at 3a8cd23](https://github.com/levinli303/ANGLESwiftUI/tree/3a8cd236db963e294474ac996827835e0ab97b6d).
To reproduce that local dependency in the default location, run the following
in a fresh checkout. The build itself never downloads frameworks.

```sh
git clone https://github.com/levinli303/ANGLESwiftUI.git target/ANGLESwiftUI
git -C target/ANGLESwiftUI checkout --detach 3a8cd236db963e294474ac996827835e0ab97b6d
```

Select the Railroads scheme and an iPad destination. For hardware, configure
your signing team and a unique bundle identifier. The deployment target is
iPadOS 16. The tested simulator is an 11-inch iPad Pro (M5) on iPadOS 27.
A hardware build without signing only checks compilation and packaging.

If using Homebrew Rust with matching Rust sources and no preinstalled iOS
targets, the local development fallback is to append `SMR_BUILD_STD=1 RUSTC_BOOTSTRAP=1`
to the xcodebuild invocation. This opts into Cargo's unstable build-std for
that invocation only.

## Verify a full touch session

Install the app once, import the data and close the app. The simulator can
also be seeded directly by copying SMRailroadsData into its Documents folder.
Use the default bundle identifier and a booted 11-inch M5 simulator. The tap
coordinates are specific to that landscape screen and the stock US East map.

```sh
xcodebuild -project packaging/ipad/Railroads.xcodeproj -scheme Railroads \
  -destination 'platform=iOS Simulator,name=iPad Pro 11-inch (M5)' \
  -parallel-testing-enabled NO test
home=$(xcrun simctl get_app_container booted org.railroads-re.extended.ipad data)
SMR_IPAD_SAVE="$home/Documents/railroads-re-experimental/simulator-test.json" \
  cargo test --locked -p smr-game --test ipad -- --ignored
```

XCTest taps the actual controls, checks that the track and station counts stay
unchanged until confirmation, buys the train, waits for delivery, saves, terminates and relaunches.
It uses a simulator-only save slot. The desktop test loads that file using the
same original data and advances the train to another arrival. To transfer a
personal save, copy `railroads-re-experimental/quick.json` from the app's
Documents folder in Files. Keep data folders, saves and test captures local.
