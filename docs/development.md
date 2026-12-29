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

## Metal on macOS

The Apple builds use native Metal by default. The startup log identifies
the GPU. The macOS and iPadOS targets share the MSL sources in
`crates/smr-game/shaders`. Linux and Windows keep their OpenGL paths.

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
