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
sdk=$(xcrun --sdk "$platform" --show-sdk-path)
mkdir -p "$project/build/rust/$platform"
set --
for target in $targets; do
  rustup target list --installed | grep -qx "$target" || { echo "Install Rust target $target first" >&2; exit 1; }
  case "$target" in
    aarch64-apple-ios|aarch64-apple-ios-sim) arch=arm64 ;;
    x86_64-apple-ios) arch=x86_64 ;;
    *) echo "Unsupported Rust target: $target" >&2; exit 1 ;;
  esac
  target_env=$(printf '%s' "$target" | tr '-' '_')
  (cd "$repo" && env \
    "CMAKE_TOOLCHAIN_FILE_$target_env=$project/scripts/ios-toolchain.cmake" \
    "RELAY_IOS_SDKROOT=$sdk" "RELAY_IOS_ARCH=$arch" \
    IPHONEOS_DEPLOYMENT_TARGET=16.0 \
    cargo build --locked --release -p relay-mobile-core --target "$target")
  set -- "$@" "$CARGO_TARGET_DIR/$target/release/librelay_mobile_core.a"
done
xcrun lipo -create "$@" -output "$project/build/rust/$platform/librelay_mobile_core.a"
