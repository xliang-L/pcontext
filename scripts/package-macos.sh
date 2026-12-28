#!/usr/bin/env bash
# Build local, ad-hoc signed packages without reading or using a signing identity.
set -euo pipefail
cd "$(dirname "$0")/.."
[[ "$(uname -s)" == Darwin ]] || { echo "macOS is required" >&2; exit 1; }
if [[ -n "${CARGO_TARGET_DIR:-}" ]]; then
  echo "Run without CARGO_TARGET_DIR so the workspace and desktop outputs stay separate." >&2
  exit 1
fi
version="$(awk -F'"' '/^version = / {print $2; exit}' Cargo.toml)"
[[ -n "$version" ]]
name="PContext-$version-macos-$(uname -m)"
out="${PCONTEXT_OUTPUT:-$PWD/artifacts}"
mkdir -p "$out"
out="$(cd "$out" && pwd)"
for ext in "" .zip .dmg .sha256; do
  [[ ! -e "$out/$name$ext" && ! -L "$out/$name$ext" ]] || {
    echo "Existing package at $out/$name$ext. Set PCONTEXT_OUTPUT to a fresh directory." >&2
    exit 1
  }
done
./scripts/build.sh
if [[ -n "${TAURI_BIN:-}" ]]; then
  tauri=("$TAURI_BIN")
elif command -v tauri >/dev/null; then
  tauri=(tauri)
else
  tauri=(npx --yes --package @tauri-apps/cli@2.13.1 tauri)
fi
(cd apps/pcontext-desktop && "${tauri[@]}" build --ci --no-sign --bundles app -- --locked)
stage="$(mktemp -d "$out/.pcontext-build.XXXXXXXX")"
trap 'rm -rf "$stage"' EXIT
dest="$stage/$name"
mkdir -p "$dest"
ditto apps/pcontext-desktop/target/release/bundle/macos/PContext.app "$dest/PContext.app"
cp target/release/pcontext LICENSE README.zh-CN.md README.md "$dest/"
cp scripts/demo.command "$dest/PContext 体验.command"
cp scripts/try-tools.command "$dest/PContext 工具提炼体验.command"
cp scripts/try-memories.command "$dest/PContext 个人记忆体验.command"
cp -R docs "$dest/"
codesign --force --sign - "$dest/pcontext"
codesign --force --sign - "$dest/PContext.app"
codesign --verify --strict "$dest/pcontext"
codesign --verify --deep --strict "$dest/PContext.app"
[[ "$("$dest/pcontext" --version)" == "pcontext $version" ]]
ditto -c -k --sequesterRsrc --keepParent "$dest" "$stage/$name.zip"
(
  cd "$stage"
  packages=("$name.zip")
  if [[ "${PCONTEXT_NO_DMG:-0}" != 1 ]]; then
    hdiutil create -quiet -volname PContext -fs HFS+ -srcfolder "$dest" -format UDZO "$name.dmg"
    hdiutil verify -quiet "$name.dmg"
    packages+=("$name.dmg")
  fi
  shasum -a 256 "${packages[@]}" "$name/PContext 体验.command" "$name/PContext 工具提炼体验.command" "$name/PContext 个人记忆体验.command" "$name/pcontext" "$name/PContext.app/Contents/MacOS/pcontext-desktop" > "$name.sha256"
  shasum -a 256 -c "$name.sha256"
)
for product in "$stage/$name"*; do mv "$product" "$out/"; done
echo "Local build (ad-hoc signature, no notarization) at $out/$name"
