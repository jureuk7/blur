#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
if [ -f ../env.sh ]; then source ../env.sh; fi
sdk="${OBS_SDK:-../../obs-sdk}"
mkdir -p build
x86_64-w64-mingw32-clang -std=gnu17 -O2 -Wall -Wextra -Werror -isystem "$sdk/obs-studio-33.0.1/libobs" -isystem "$sdk/simde-0.8.2" -isystem "$sdk" -c filter.c -o build/filter.o
llvm-nm -u build/filter.o
