# Build instructions

Requirements: [Rust](https://rustup.rs) 1.95 or newer and a C compiler.

```sh
git clone -b next https://github.com/gluchy1/railroads-remake.git
cd railroads-remake
cargo run --release -p smr-game
```

This builds Extended from the `next` branch. Classic is on `main`.
For the experimental iPad target, see [iPad build and touch controls](ipad.md).

Tests:

```sh
cargo test --workspace --lib --bins
```

Add `-- --include-ignored` to also run the tests that need the original game with patch 1.1.

Fixes go to `main`, new features to `next`. Pull requests must not contain files of the original game.

## Super save compatibility

Super reads Extended version 2 saves and early Super saves. It writes version 4
for all Santa games and for maps using regional placement or inherited city sizes.
Older builds reject these files. Other original layouts still save as version 2.

For Santa games saved by the early version 3 builds, Super checks town positions
and levels before restoring stations. The save folder is shared. Open early
Super saves in Super and save a new copy before switching builds.

## Graphics drivers on Apple platforms

The Apple builds use native Metal by default. The startup log identifies
the GPU. The macOS and iPadOS targets share the MSL sources in
`crates/smr-game/shaders`. Linux and Windows keep their OpenGL paths.

Choose **Options → Graphics → Graphics Driver** and press **OK**. The
Apple host replaces the view after presentation and rebuilds the renderer
in the same window. The simulation and camera stay in memory while graphics
reload. Native Metal is the default and avoids GL translation.
Apple OpenGL uses the legacy driver directly. ANGLE translates the GL
shaders to Metal. All three drivers support FXAA, depth of field, camera
motion blur, fog and volumetric lighting. Metal renders into a full-size
color and depth target when any of these effects are active. The lens runs
before weather and UI. Metal defaults to one sample per pixel. Optional
hardware MSAA resolves world color and depth before the lens runs, with
sample counts queried from the device. The multisampled world starts with
a color and depth clear. Keep all its draws in one encoder, since only the
resolved images persist. On Apple GPUs the samples stay in tile memory.
A new texture uploaded during this pass gets its mipmaps in a separate
blit command buffer submitted ahead of the frame on the same queue.

**Optics** offers independent FXAA and up to 16× anisotropic filtering on
mipmapped scene textures. The terrain and model shaders use a bilinear
level-zero fetch only when the longest axis of the texture footprint is
shorter than a texel across the entire pixel quad. A surface that shrinks
along even one axis keeps the selected sampler and mip filtering.

For one launch, use `--driver metal`, `--driver opengl` or `--driver angle`.

To include ANGLE, set `SMR_ANGLE_XCFRAMEWORKS` to the directory containing
the trusted libEGL and libGLESv2 XCFrameworks before packaging. The default
local directory is `target/ANGLESwiftUI/ANGLESwiftUI`. For macOS development
you can also set `SMR_ANGLE_DIR` to an absolute directory of matching frameworks
or dylibs at launch. With no libraries, the list excludes ANGLE and a saved
ANGLE choice falls back to native Metal for that session.

On macOS 14 and later, continuous Metal rendering follows the window’s
display link, including during live resize. Move the window between screens
and check that the logged display target follows the new screen’s maximum
refresh rate. Older systems retain the Core Video fallback. To check frame
pacing, add `--frames 600` to the screenshot command below. The summary
measures time between game frames. A 120 Hz screen allows about 8.33 ms
per frame. See [iPad timing](ipad.md#check-promotion-on-a-device) for
on-device presentation measurements.

This first version uses single-sample rendering, generates mipmaps from
decoded DDS images and skips the optional OpenGL depth-resolve effects.
The smoke scene runs without any game data. Tap or click to pause the train.
The screenshot command needs a local game installation.

```sh
cargo run --release -p smr-game -- --metal-smoke --exit-after-smoke
cargo run --release -p smr-game -- --scenario US_East --screenshot /tmp/metal.png
cargo test --manifest-path vendor/miniquad/Cargo.toml --lib
```

Check the scene, reflections and interface at Retina scale. Check the log for shader and framebuffer errors.
The vendored miniquad tests run separately from workspace tests.

Run `sh packaging/build-macos.sh --super` to build the native app for this
Mac in `target/super/Railroads-RE Extended (Super).app`. It uses the system
Metal frameworks and the same shaders as the Cargo build.

## Headless runs

Pass `--headless` to run automated checks without opening a window, taking focus, opening sound, or
showing message boxes. Every frame counts a fixed 1/60 s and draws at full speed into an offscreen
target of the exact `--size` in pixels. Settings, saves and reports stay in a fresh temporary folder
unless `--user-dir DIR` is given (reading a save named with `--load` still works).

`--headless` requires an option that ends the run, such as `--shots`, `--frames`, `--screenshot`, or
`--script`. Take several frames of a scripted run in one launch:

```sh
cargo run --release -p smr-game -- --headless --demo --size 1280x720 --shots 60,240,900 /tmp/shots
```

This writes `/tmp/shots/f000060.png`, `/tmp/shots/f000240.png` and `/tmp/shots/f000900.png` and exits
with code 0. Run a saved game for a fixed number of frames in its own folder:

```sh
cargo run --release -p smr-game -- --headless --load /path/to/save.json --user-dir /tmp/run --frames 180
```
