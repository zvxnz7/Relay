#!/bin/sh
set -eu
platform=${1:?Usage: build-rust.sh iphoneos|iphonesimulator [arm64 x86_64]}
shift
case "$platform" in
  iphoneos) targets="aarch64-apple-ios" ;;
  iphonesimulator)
    targets=""
    for arch in "${@:-arm64}"; do
      case "$arch" in
        arm64) targets="$targets aarch64-apple-ios-sim" ;;
        x86_64) targets="$targets x86_64-apple-ios" ;;
        *) echo "Unsupported simulator architecture: $arch" >&2; exit 1 ;;
      esac
    done ;;
  *) echo "Expected iphoneos or iphonesimulator" >&2; exit 1 ;;
esac
repo=$(CDPATH= cd -- "$(dirname "$0")/../../../.." && pwd)
project=$(CDPATH= cd -- "$(dirname "$0")/.." && pwd)
export CARGO_TARGET_DIR="$project/build/rust-target"
mkdir -p "$project/build/rust/$platform"
set --
for target in $targets; do
  rustup target list --installed | grep -qx "$target" || { echo "Install Rust target $target first" >&2; exit 1; }
  (cd "$repo" && cargo build --locked --release -p relay-mobile-core --target "$target")
  set -- "$@" "$CARGO_TARGET_DIR/$target/release/librelay_mobile_core.a"
done
xcrun lipo -create "$@" -output "$project/build/rust/$platform/librelay_mobile_core.a"
