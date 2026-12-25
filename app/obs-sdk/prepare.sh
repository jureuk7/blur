#!/bin/sh
# Fetch only build dependencies into this directory. No OBS settings are used.
set -eu
cd "$(dirname "$0")"
download() {
    name=$1; url=$2; checksum=$3
    if [ ! -f "$name" ]; then
        curl --fail --location --silent --show-error --retry 2 --proto '=https' --proto-redir '=https' "$url" -o "$name.tmp"
        mv "$name.tmp" "$name"
    fi
    printf '%s  %s\n' "$checksum" "$name" | shasum -a 256 -c -
}
download obs30.tar.gz https://codeload.github.com/obsproject/obs-studio/tar.gz/refs/tags/30.0.0 c23dd463862b1a8f40365d84fd52105d7eafc3614fb3d470b695ba28a6e4da06
download simde.tar.gz https://codeload.github.com/simd-everywhere/simde/tar.gz/refs/tags/v0.8.2 ed2a3268658f2f2a9b5367628a85ccd4cf9516460ed8604eed369653d49b25fb
tar -xzf obs30.tar.gz obs-studio-30.0.0/libobs obs-studio-30.0.0/COPYING
tar -xzf simde.tar.gz simde-0.8.2/simde simde-0.8.2/COPYING
