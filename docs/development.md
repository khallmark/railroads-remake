# Build instructions

Requirements: [Rust](https://rustup.rs) 1.95 or newer and a C compiler.

```sh
git clone -b next https://github.com/gluchy1/railroads-remake.git
cd railroads-remake
cargo run --release -p smr-game
```

This builds Extended from the `next` branch. Classic is on `main`.

Tests:

```sh
cargo test --workspace --lib --bins
```

Add `-- --include-ignored` to also run the tests that need the original game with patch 1.1.

Fixes go to `main`, new features to `next`. Pull requests must not contain files of the original game.

## Super save compatibility

Super reads Extended version 2 saves and early Super saves. Original layouts still
save as version 2. Regional placement uses version 3. New games inherit city sizes
from the common definitions and use version 4 so older builds reject them. For
randomized Santa maps from the two early version 3 builds, Super checks the saved
town positions before restoring stations. The save folder is shared. Open early
Super saves in Super and save a new copy before switching builds.

## Metal on macOS

Super uses ANGLE's Metal backend when opened from Finder. It loads the matching
`libEGL.dylib` and `libGLESv2.dylib` from its own `Contents/Frameworks`. The game issues OpenGL ES 3
calls and ANGLE translates them and the shaders to Metal at runtime. No launch configuration is needed.

To build the local Super app for the current Mac, supply a trusted, signed Metal-enabled ANGLE pair
and its license notices. The build checks the architecture and signatures, bundles the files and
signs the app. The libraries are executable code. Keep them out of Git.

```sh
SMR_ANGLE_DIR=/absolute/path/to/angle SMR_ANGLE_NOTICES=/absolute/path/to/LICENSES.chromium.html \
  sh packaging/build-macos.sh --super
```

Copy `target/super/Railroads-RE Extended (Super).app` to Applications. Open Options → Graphics to
check the backend. The startup log should identify `ANGLE Metal Renderer` and the GPU.

Ordinary Extended packages and Cargo builds default to Apple OpenGL. Super also uses OpenGL if
either bundled library is missing. Set `SMR_ANGLE_DIR` to an empty value to force OpenGL, or to an
absolute directory to override the bundled pair. An invalid explicit path fails at startup.
A saved multisample count above the GPU's limit is reduced for the session.

For a smoke test with installed game data, enable the desired effects in Options, then run

```sh
SMR_ANGLE_DIR=/absolute/path/to/angle cargo run --release -p smr-game -- --screenshot /tmp/metal.png
cargo test --manifest-path vendor/miniquad/Cargo.toml --lib
```

Check the scene, reflections and interface at Retina scale. Check the log for shader and framebuffer errors.
The vendored miniquad tests run separately from workspace tests.
