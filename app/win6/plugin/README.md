# Keyveil OBS 0.6.17 preview

The C filter and Rust static library use GPL-2.0-or-later. The offline desktop application is optional. The Windows host supplies obs.dll. No OBS DLL or FFmpeg binary is required in this plugin folder.

## Using a personal model

Create and enable a personal model in Keyveil settings, then restart OBS. Open the microphone filter’s settings to check which model is in use. Each filter reads its local profile once when OBS creates it. A missing, disabled or unreadable profile selects the default model. No profile files are read during audio processing.

The module filenames, source ID and bundle identifier remain unchanged so existing OBS scenes can find the filter. After upgrading, use **Keyveil · Keyboard texture** or **Keyveil · 타건음 변환** when adding a filter.

## Checking the live filter

In Keyveil settings, the local OBS status shows filter activity, input level, sample rate, keyboard sound mode and whether OBS loaded the personal or default model. Replace and Reduce use the same labels as the editor. An existing scene keeps its saved texture setting until you choose a new mode. A loaded filter can be disabled or the parent source can be muted. After three seconds without measurable input, the status returns to waiting.

Each filter publishes a single 64-bit status word on a background worker about every 230 ms. Up to 32 filter instances can report locally. The audio callback updates in-process counters only. The shared page is restricted to the current user on macOS or the local logon session on Windows. Filter removal clears the slot. A crashed or stalled writer expires after about 1.3 seconds. There is no network listener, recorded audio, device name, profile content or keyboard data in the status channel. If this channel is unavailable, the plugin still operates and the desktop reports that it cannot confirm activity.

This reflects the filter only. OBS output routing, duplicated sources, push-to-talk and the final broadcast mix are not verified. Before going live, make a short private recording and check how your voice and keyboard sound.

## macOS on Apple Silicon

Use Apple Silicon, Xcode command line tools, a Rust toolchain with the aarch64-apple-darwin target and OBS Studio 33.0.1 in /Applications. Keep this folder at `win6/plugin` beside the supplied `model5/engine` and `obs-sdk` folders.

```sh
bash ../../obs-sdk/prepare.sh
bash build-mac.sh
```

The script links against the host app's libobs, signs `dist/replayguard-mask.plugin` ad hoc and checks the on-disk signature. It loads the exact bundle executable and the Korean locale through an isolated libobs test host. No OBS profile or scene is modified. Run `bash test-mac.sh fault` for the extra fault-injection test. To check a controlled profile setup, set `KEYVEIL_EXPECT_PERSONAL=1` for an enabled personal model or `KEYVEIL_EXPECT_PERSONAL=0` for a missing or disabled model before running the host tests.

This build requires macOS 13 or later. Installing the bundle copies it to `~/Library/Application Support/obs-studio/plugins/`. Restart OBS and select the filter on the microphone track. Use a 48 kHz sample rate. Other sample rates mute this filter's output. Make a private test recording before streaming. The bundle has no Developer ID signature or Apple notarization.

## Windows x64


Keep this source in `win6/plugin` alongside `model5/engine` and `obs-sdk` relative to the same source root. The engine includes keyboard.bin, context.bin, taps.bin and voice.bin. Training details and data credits are in [Training.md](../../model5/engine/Training.md). Use Bash, Rust 1.94.0 with the x86_64-pc-windows-gnu standard library, llvm-mingw (20261215 UCRT), Python 3 and LLVM utilities on the build machine. The optional sibling `win6/env.sh` configures the local cross toolchain. With a normal Rust target installation and llvm-mingw on PATH, run without that file. The C build uses actual OBS 33.0.1 headers. For these headers obsconfig.h defines OBS_RELEASE_CANDIDATE and OBS_BETA as zero. The path constants in the Linux CMake configuration are unused.

```sh
bash ../../obs-sdk/prepare.sh
bash build.sh
```

The build output directory is `dist/replayguard-mask`. The script creates a temporary import library from obs.def. The module exports only the seven functions named in plugin.def. This build supports OBS 33.0.1 x64. Identical C and Rust sources can run in an isolated macOS host with `bash test-mac.sh`, given a Mac with OBS 33.0.1, Apple Silicon and the supplied obs-sdk/cc.sh.

For an additional check against Windows exports, point OBS_WINDOWS_DLL to the bin/64bit/obs.dll from [the official OBS 33.0.1 Windows x64 ZIP](https://github.com/obsproject/obs-studio/releases/tag/33.0.1) before running build.sh. The archive SHA-256 is `0d9436451c2d772b33428e3fdae9776f071895c335de17283176306fb72651d3`. The test reads the export table without executing that DLL.

## Scope

The native test host feeds synthetic harmonic audio into a real libobs source. It checks Korean labels, the current model status and restart instructions, texture defaults, variable block sizes, initial buffering based on packet size, nonzero output after startup, planar stereo, opposite-phase cancellation, NaN and infinity handling, reattachment, re-enabling, timestamp discontinuities and 44.1/96 kHz mute. A second test module injects failure midway through a packet and verifies that both channels of the entire packet and all subsequent output are silent. This test does not execute Windows binaries. Test the Windows DLL in OBS on a Windows x64 machine before use.

## Audio processing in 0.6.17

The desktop processor compensates for 1440 samples of buffering at 48 kHz. OBS adds 30, 40 or 50 ms according to the initial packet size. If the DeepFilterNet3 LL worker misses a deadline, the filter uses the time-aligned Keyveil output for that block. The optional KVPERS04 profile contains 32 recombined sounds derived from the keyboard take. Older apps cannot load this profile. Existing KVPERS02 and KVPERS03 profiles remain supported.
