#!/bin/bash
# SPDX-License-Identifier: GPL-2.0-or-later
set -euo pipefail
cd "$(dirname "$0")"
sdk="${OBS_SDK:-../../obs-sdk}"
export MACOSX_DEPLOYMENT_TARGET=13.0
export CARGO_TARGET_AARCH64_APPLE_DARWIN_RUSTFLAGS="--remap-path-prefix=$HOME=/build"
cargo build --locked --release --target aarch64-apple-darwin --target-dir target
bundle=dist/replayguard-mask.plugin
contents="$bundle/Contents"
bin="$contents/MacOS/replayguard-mask"
mkdir -p "$contents/MacOS" "$contents/Resources/locale" build
cp Info.plist "$contents/"
cp data/locale/*.ini "$contents/Resources/locale/"
plutil -lint "$contents/Info.plist"
cc_obs() {
    "$sdk/cc.sh" -std=gnu17 -O2 -Wall -Wextra -Werror "$@"
}
cc_obs -bundle filter.c target/aarch64-apple-darwin/release/librgmask.a -framework CoreFoundation -Wl,-dead_strip -o "$bin"
xcrun strip -S -x "$bin"
install_name_tool -rpath "${OBS_APP:-/Applications/OBS.app}/Contents/Frameworks" '@executable_path/../Frameworks' "$bin"
codesign -f -s - "$bundle"
codesign --verify --strict --verbose=2 "$bundle"
lipo -verify_arch arm64 "$bin"
if LC_ALL=C grep -a -q '/Users/' "$bin"; then
    echo "Local source paths detected in plugin." >&2
    exit 1
fi
cc_obs tests/host.c -o build/test-host
for rate in 48000 44100 96000; do
    build/test-host "$PWD/$bin" "$PWD/$contents/Resources" "$rate" 0
done
