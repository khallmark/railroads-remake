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

## Graphics drivers on macOS

Extended can run the same terrain, models, post-processing and scaled interface through ANGLE's Metal backend.
The game issues OpenGL ES 3 calls and ANGLE translates them and the shaders to Metal at runtime. Apple OpenGL
is the default on Mac. Choose **Options → Graphics → Graphics Driver**, confirm the choice with OK,
then quit and reopen the game. OpenGL uses the legacy Apple driver directly. ANGLE can help with
OpenGL driver issues at the cost of translating calls and shaders.

To include ANGLE in the app, set `SMR_ANGLE_XCFRAMEWORKS` to the folder containing the matching
libEGL and libGLESv2 XCFrameworks before running `packaging/build-macos.sh`. The default local
folder is `target/ANGLESwiftUI/ANGLESwiftUI`. Without both libraries, only OpenGL is offered.
Only package trusted frameworks and include their required notices when distributing a build.

Use matching `libEGL.dylib` and `libGLESv2.dylib` from a trusted Metal-enabled ANGLE build for the architecture
of the running game. The libraries are loaded as executable code. For a development run, you can use them outside the bundle.
Set the absolute directory for one launch.

```sh
SMR_ANGLE_DIR=/absolute/path/to/angle cargo run --release -p smr-game
```

The startup log should identify `ANGLE Metal Renderer` and the GPU. A saved choice takes precedence over
the default implied by `SMR_ANGLE_DIR`. Use `--driver opengl` or `--driver angle` for a one-run override.
A missing library falls back to OpenGL without overwriting the saved preference.
A saved multisample count above the GPU's limit is reduced for the session.

For a smoke test with installed game data, enable the desired effects in Options, then run

```sh
SMR_ANGLE_DIR=/absolute/path/to/angle cargo run --release -p smr-game -- --screenshot /tmp/metal.png
cargo test --manifest-path vendor/miniquad/Cargo.toml --lib
```

Check the scene, reflections and interface at Retina scale. Check the log for shader and framebuffer errors.
The vendored miniquad tests run separately from workspace tests.
