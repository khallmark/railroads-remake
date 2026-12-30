# Used by the two build scripts: options for the compiler that keep the folders of this computer out of the program.
# Cargo separates the options in CARGO_ENCODED_RUSTFLAGS by the character 0x1f, so a folder may hold spaces.
sep=$(printf '\037')
native() { if command -v cygpath > /dev/null; then cygpath -w "$1"; else printf '%s' "$1"; fi; }
flags=""
add() { flags="$flags${flags:+$sep}$1"; }
add "--remap-path-prefix=$(native "$HOME")=home"
add "--remap-path-prefix=$(native "${RUSTUP_HOME:-$HOME/.rustup}")=rustup"
add "--remap-path-prefix=$(native "${CARGO_HOME:-$HOME/.cargo}")=cargo"
add "--remap-path-prefix=$(native "$PWD")=railroads-re"
export CARGO_PROFILE_RELEASE_STRIP=symbols CARGO_INCREMENTAL=0
unset RUSTFLAGS

# Both desktop packagers opt in explicitly, just like Xcode.
build_game() {
  if [ "${SMR_MULTIPLAYER:-0}" = 1 ]; then set -- "$@" --features multiplayer; fi
  cargo build --locked --release -p smr-game --bin smr-game "$@"
}
