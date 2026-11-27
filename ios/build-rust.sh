#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
root="$PWD"
revision=72bad71c4125e0d5ae84f03df91cb05f786501dd
sdk="$root/build/ios-sdk"
mkdir -p "$sdk"
if [[ ! -d "$sdk/zed-$revision" ]]; then
    staging=$(mktemp -d "$sdk/fetch.XXXXXX")
    trap 'rm -rf "$staging"' EXIT
    curl -fsSL --retry 2 "https://codeload.github.com/zed-industries/zed/tar.gz/$revision" -o "$staging/zed.tar.gz"
    (cd "$staging" && echo '0fea291366abef480bfbaa89fc2d73b07ea6136aafb2447cfc385e1ae0f7697a  zed.tar.gz' | shasum -a 256 -c -)
    tar -xzf "$staging/zed.tar.gz" -C "$staging"
    mv "$staging/zed-$revision" "$sdk/"
fi

export PATH="${MUSICMAN_RUST_BIN:-${HOME}/.cargo/bin}:${PATH}:/opt/homebrew/bin"
case "${PLATFORM_NAME:?build with Xcode}" in
    iphoneos) target=aarch64-apple-ios ;;
    iphonesimulator) target=aarch64-apple-ios-sim ;;
    *) echo "Unsupported platform $PLATFORM_NAME" >&2; exit 1 ;;
esac
export IPHONEOS_DEPLOYMENT_TARGET=17.0
export CARGO_TARGET_DIR="$root/build/ios-target"
unset SDKROOT
profile=dev
output=debug
if [[ "$CONFIGURATION" == Release ]]; then profile=release; output=release; fi
cargo build --locked --manifest-path ios/Cargo.toml --target "$target" --profile "$profile"
mkdir -p "$BUILT_PRODUCTS_DIR"
cp "$CARGO_TARGET_DIR/$target/$output/libmusicman_ios.a" "$BUILT_PRODUCTS_DIR/libmusicman_ios.a"
