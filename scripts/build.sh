#!/usr/bin/env bash
# Run from any directory. No user configuration or live daemon is touched.
set -euo pipefail
cd "$(dirname "$0")/.."
case "${1:-}" in
  ""|--install|--desktop) ;;
  *) printf 'Usage: %s [--install|--desktop]\n' "$0" >&2; exit 2 ;;
esac
if ! command -v rustup >/dev/null; then
  printf 'Install Rust using https://rustup.rs before running this script.\n' >&2
  exit 1
fi
if ! rustup target list --installed | grep -qx wasm32-unknown-unknown; then
  rustup target add wasm32-unknown-unknown
fi
if ! command -v trunk >/dev/null; then
  cargo install trunk --version 0.22.3 --locked
fi
(cd crates/pcontext-ui && trunk build --release --locked --skip-version-check)
case "${1:-}" in
  --install)
    if [[ -n "${PCONTEXT_INSTALL_ROOT:-}" ]]; then
      cargo install --locked --root "$PCONTEXT_INSTALL_ROOT" --path crates/pcontext-cli
    else
      cargo install --locked --path crates/pcontext-cli
    fi
    ;;
  --desktop) cargo build --release --locked --features custom-protocol --manifest-path apps/pcontext-desktop/Cargo.toml ;;
  *) cargo build --release --locked -p pcontext-cli ;;
esac
