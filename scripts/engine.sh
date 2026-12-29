#!/usr/bin/env bash
# Builds and tests the Rust engine. On Windows, run it inside WSL:
#   wsl bash scripts/engine.sh test
set -euo pipefail
cd "$(dirname "$0")/.."
ROOT="$PWD"
export PATH="$HOME/.cargo/bin:$PATH"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HOME/.cache/archsim-target}"
if [[ "${1:-}" == fmt ]]; then exec cargo fmt; fi
# Under WSL, build from a copy on the Linux disk. It is faster, and files are
# compared by content: Cargo compares times, and when the WSL clock drifts
# from the Windows one it silently tests an old build.
if [[ "$ROOT" == /mnt/* ]]; then
  SRC="$HOME/.cache/archsim-src"
  mkdir -p "$SRC"
  rsync -rc --delete --exclude /crates/app/gen crates examples Cargo.toml Cargo.lock rustfmt.toml LICENSE "$SRC/"
  cd "$SRC"
  # New dependencies are written down in the project, not only in the copy.
  trap 'cmp -s "$SRC/Cargo.lock" "$ROOT/Cargo.lock" || cp "$SRC/Cargo.lock" "$ROOT/Cargo.lock"' EXIT
fi
case "${1:-test}" in
  test) cargo test "${@:2}" ;;
  lint) cargo fmt --check && cargo clippy --all-targets -- -D warnings ;;
  wasm)
    # This file is published, so leave the names of private folders out of it.
    RUSTFLAGS="--remap-path-prefix=$HOME=/build" cargo build --release -p archsim-wasm --target wasm32-unknown-unknown
    mkdir -p "$ROOT/web/public"
    cp "$CARGO_TARGET_DIR/wasm32-unknown-unknown/release/archsim_wasm.wasm" "$ROOT/web/public/engine.wasm"
    ls -l "$ROOT/web/public/engine.wasm" ;;
  # The desktop app. Build the screens first: cd web && npx vite build
  app|app-check|app-run|app-bundle)
    if [[ "$PWD" != "$ROOT" ]]; then mkdir -p web && rsync -rc --delete "$ROOT/web/dist" web/; fi
    export PATH="$HOME/.cache/archsim-tools/bin:$PATH"
    case "$1" in
      app) cargo build --release -p arch-simulator --features custom-protocol ;;
      app-check) cargo clippy -p arch-simulator --all-targets -- -D warnings && cargo test -p arch-simulator ;;
      app-run) cargo run --release -p arch-simulator --features custom-protocol ;;
      app-bundle) cd crates/app && cargo tauri build "${@:2}" ;;
    esac ;;
  cli) cargo run --release -q -p archsim-cli -- "${@:2}" ;;
  *) echo "usage: engine.sh test|lint|fmt|wasm|cli|app|app-check|app-run|app-bundle" >&2; exit 2 ;;
esac
