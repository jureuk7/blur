#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
if [ -f ../env.sh ]; then source ../env.sh; fi
bash compile.sh
target=x86_64-pc-windows-gnu
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS="${CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS:-} --remap-path-prefix=$HOME=/build"
cargo build --locked --release --target "$target" --target-dir target
llvm-dlltool -m i386:x86-64 -d obs.def -l build/libobs.a
dir=dist/replayguard-mask
mkdir -p "$dir/bin/64bit" "$dir/data/locale"
cp data/locale/*.ini "$dir/data/locale/"
dll="$dir/bin/64bit/replayguard-mask.dll"
x86_64-w64-mingw32-clang -shared -static -O2 -Wl,--gc-sections,--no-insert-timestamp,--exclude-all-symbols -s \
    build/filter.o plugin.def "target/$target/release/librgmask.a" build/libobs.a \
    -lkernel32 -lntdll -luserenv -lws2_32 -ldbghelp -lbcrypt -o "$dll"
llvm-readobj --coff-exports --coff-imports "$dll" >build/pe.txt
python3 tests/verify-pe.py
