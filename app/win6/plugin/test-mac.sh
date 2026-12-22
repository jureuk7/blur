#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
sdk="${OBS_SDK:-../../obs-sdk}"
mkdir -p build
cc_obs() {
    "$sdk/cc.sh" -std=gnu17 -O2 -Wall -Wextra -Werror "$@"
}
cc_obs tests/host.c -o build/test-host
# Replace only the DSP in the fault fixture. Test the shipping status code.
rustc --edition=2021 -O --crate-name fixture_live --crate-type=staticlib - -o build/fixture_live.a <<'RS'
#[path="src/bus.rs"] mod bus;
#[path="src/live.rs"] mod live;
RS
cc_obs -bundle filter.c tests/fault.c build/fixture_live.a -framework CoreFoundation -o build/fault.so
build/test-host "$PWD/build/fault.so" "$PWD/data" 48000 1
if [ "${1:-}" = fault ]; then exit; fi
export MACOSX_DEPLOYMENT_TARGET=13.0
cargo build --locked --release --target-dir target
cc_obs -bundle filter.c target/release/librgmask.a -framework CoreFoundation -Wl,-dead_strip -o build/replayguard-mask.so
for rate in 48000 44100 96000; do
    build/test-host "$PWD/build/replayguard-mask.so" "$PWD/data" "$rate" 0
done
