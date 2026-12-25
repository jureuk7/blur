#!/bin/sh
set -eu
sdk="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
frameworks="${OBS_APP:-/Applications/OBS.app}/Contents/Frameworks"
if [ ! -f "$sdk/obs-studio-30.0.0/libobs/obs.h" ] || [ ! -f "$sdk/simde-0.8.2/simde/x86/sse2.h" ]; then
    "$sdk/prepare.sh"
fi
exec xcrun clang -arch arm64 -mmacosx-version-min=13.0 \
  -isystem "$sdk/obs-studio-30.0.0/libobs" -isystem "$sdk/simde-0.8.2" -isystem "$sdk" \
  -F"$frameworks" -Wl,-rpath,"$frameworks" -framework libobs "$@"
