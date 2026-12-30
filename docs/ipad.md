# Play Extended on iPad

This is a landscape, single-window development build for arm64 iPads. The UIKit
host drives an MTKView or a GL surface. Both Apple platforms use the same Metal shaders,
Rust simulation and JSON save format.
The iPad app contains no game data. Use the files from your own installation.

## Trackpad and pointer

Use a keyboard case with a trackpad, or move the Mac pointer onto the iPad with Universal
Control. Hover to inspect a town. Click to select, click and drag to pan, slide two fingers
to rotate and pitch, and pinch to zoom. Diagonal slides blend rotation and pitch outside
the same ±10° zones as touch. The iPad receives the gestures that iPadOS forwards to the app.
System gestures stay with iPadOS.

Tap the FPS readout to expand or collapse the [frame pacing graph](controls.md#frame-pacing).

## First run

Choose **Import game data from Files** and select the **SMRailroadsData** folder
itself. It should contain Assets and Resource, possibly in lowercase. Bring a
local copy of that folder to Files first. Allow enough free space for an extra
copy. The picker checks the folder, copies it into temporary storage, checks
the copy, then moves it into the app's Documents folder. If a previous manual
copy was incomplete, the importer keeps it under an Incomplete- name.

A new game opens on Super’s regional US East layout with no competitors.
Look for Dover near the bottom
and Wilmington above it. There is already a short length of track at Dover.

1. Tap **Track**, then the end of the starting track facing Wilmington. **Next end**
   selects a nearby end. Tap near Wilmington to preview the extension.
   Tap to adjust the end until the price is acceptable, tap **Build**, then **Cancel** to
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

Older saves retain their original city sites. Start a new game to test the
regional placement. A regional save needs a build with Super’s version 4 reader.

| Gesture | While exploring | While aiming a build |
| --- | --- | --- |
| Tap | Select an object or press a button | Set a preview point |
| One-finger drag | Pan the map | Pan without moving the preview |
| Pinch or spread | Zoom around the initial midpoint | Zoom without moving the preview |
| Two fingers sliding vertically | Change the pitch | Tilt without moving the preview |
| Two fingers sliding horizontally | Rotate the view | Rotate without moving the preview |
| Two fingers sliding diagonally | Rotate and change pitch together | Orbit without moving the preview |
| Release | Finish the gesture | Keep the preview until **Build**, **Place** or **Cancel** |

Within 10° of horizontal or vertical in either direction, a two-finger
drag moves only that axis. As you steer diagonally, the second axis
blends in until both have full sensitivity at 45°. Change direction
without lifting. A pinch stays zoom-only even if you twist. Lift to
switch between zooming and dragging. **North** resets heading and
automatic pitch. Track height uses **Lower**, **Ground** and **Raise**.
A finger lifting after a pinch cannot issue a tap. The initial pick of a track
end uses a tap. Aiming begins after that pick. Desktop dialogs outside the
first route still have small controls and keyboard-oriented interactions.

## Graphics driver

In **Options → Graphics**, the default **Native Metal** path avoids translation
and supports FXAA, focus and motion blur, fog and volumetric lighting.
**Anti-Aliasing** offers the MSAA levels supported by the Metal device.
It starts off. MSAA smooths geometry before the effects run. Metal keeps
the extra samples in tile memory and saves the resolved color and depth.
Higher sample counts still cost GPU time, especially at full Retina.
**Options → Optics → Anisotropic Filtering** sharpens angled ground and
model textures up to 16×. FXAA is a separate switch on the same tab.

**ANGLE (Metal)** translates
GL calls to Metal. **OpenGL ES 3** uses the legacy system driver directly.
To enable ANGLE, set the Xcode build setting `SMR_ANGLE_XCFRAMEWORKS` to a
trusted directory containing matching libEGL and libGLESv2 XCFrameworks with
device and simulator slices. Without them only the system drivers are listed.

**Render Resolution** applies to all three drivers. Auto selects full Retina
for Native Metal and standard resolution for the GL drivers. To compare
drivers on the same workload, explicitly select Full Retina (2x) or
Standard (1x). Full Retina draws four times as many pixels on a 2x display.
Press **OK** to apply a driver or resolution change. The map pauses while
the game replaces the rendering view and reloads graphics. Your railway,
camera and play speed stay in memory. **Cancel** keeps the current driver.
The anti-aliasing choices describe the active driver, so switch to Metal
before selecting MSAA.

## Build

Use an Apple silicon Mac with Xcode, the iOS SDK, XcodeGen and the project's
Rust toolchain. With rustup, install the targets from the repository root.

```sh
rustup target add aarch64-apple-ios-sim aarch64-apple-ios
xcodegen generate --spec packaging/ipad/project.yml
open packaging/ipad/Railroads.xcodeproj
```

Xcode links Metal and MetalKit from the SDK. The game compiles its embedded
Metal Shading Language sources on the device. The optional launch argument
`--metal-smoke` exercises a textured train and touch input without a scenario.

Select the Railroads scheme and an iPad destination. For hardware, configure
your signing team and a unique bundle identifier. The deployment target is
iPadOS 16. The tested simulator is an 11-inch iPad Pro (M5) on iPadOS 27.
A hardware build without signing only checks compilation and packaging.

To test alongside an existing install on a device, use a distinct bundle ID
and name in the Railroads target. For example, add
`PRODUCT_BUNDLE_IDENTIFIER=org.railroads-re.super.ipad RAILROADS_DISPLAY_NAME="Railroads Super"`
to the device build command. Each app has its own game data and saves.
Keep the default identifier for the simulator UI test.

If using Homebrew Rust with matching Rust sources and no preinstalled iOS
targets, the local development fallback is to append `SMR_BUILD_STD=1 RUSTC_BOOTSTRAP=1`
to the xcodebuild invocation. This opts into Cargo's unstable build-std for
that invocation only.

## Check ProMotion on a device

The presentation probes below require Native Metal.

The game requests the current screen’s maximum refresh rate on launch and
when the scene becomes active. The display link pauses in the background
and during import. A 120 Hz display gives the renderer about 8.33 ms per
frame. Power settings, temperature and scene complexity can reduce that rate.

To measure a Release build, set the launch environment variable
`SMR_REFRESH_TEST=1` in Xcode on a physical iPad. Keep the game in the
foreground and leave the camera still. The test requests 60 FPS first,
then the screen maximum. Each pass skips 90 presentations and records
361 Metal presentation timestamps in seconds, giving 360 frame intervals.
The app then stays at the maximum and stops recording. Simulator builds
skip this probe.

Retrieve `Library/Caches/baseline.json` and `Library/Caches/peak.json` from
the app container. Check the modification dates to avoid reading an earlier
run. Each file includes the requested rate, drawable dimensions and the
`presented` array. Divide 360 by the elapsed seconds from first to last
timestamp for the average displayed FPS. Check consecutive intervals for
missed refreshes. Unset the variable for normal launches.

For a breakdown of dense scenes, use `SMR_FRAME_TRACE=1` alone on a
physical device. It leaves the refresh target and camera alone. Once the
map is playable, the app records 720 frames in `Library/Caches/frames.json`.
Set `SMR_TRACE_FRAMES` to request a different length, up to 7,200 frames.
The first row includes the process ID and drawable width and height in
pixels. Check the ID against the launch before using the file. Every 120
frames the trace samples the system thermal state (0 nominal, 1 fair,
2 serious, 3 critical). Each row includes frame start, drawable acquisition, submission, CPU return
(`end`), GPU start and end, and presentation times in seconds. It also
counts render passes, render-thread calls to `Assets::read` and bytes
uploaded through texture updates. These counters exclude background asset
reads and buffer uploads. Check the file date, count zero presentation
timestamps separately and use successive nonzero timestamps for pacing.

For a longer test, use a separate app container with a copy of the save.
Turn off automatic alerts in that copy so a newspaper cannot cover the map.
Leave autosaves on. Check that render passes and the on-screen scene still
show a moving game before counting a run.

* Set `SMR_FRAME_TRACE=1`, `SMR_TRACE_FRAMES=3600` and
  `SMR_TRACE_BATCHES=20` for 72,000 frames, about ten minutes at 120 FPS.
  Multiple batches (up to 60) keep the screen awake while sampling and
  write `Library/Caches/frames-<pid>-<index>.json` from index zero.
* Launch with `--driver metal --load <save> --pan 2,0 --pan-reverse 1800`.
  The camera reverses every 1,800 frames. Omit both pan arguments for play.
* For a filtering sweep, keep the resolution, camera, save and effects
  fixed. Try 1×, 2×, 4×, 8× and 16× filtering with MSAA off, then at 2×
  and 4× MSAA. Interleave the combinations to spread the effect of heat.
  Compare one full 3,600-frame round trip per combination. Check the
  startup log for the requested sample count and pixel dimensions.
* Join the batches in numeric order before computing intervals. Include
  boundary intervals. Compare like parts of the route at similar thermal
  states. GPU timestamps and CPU spans can overlap and do not measure watts.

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
