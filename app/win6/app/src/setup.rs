//! Optional OBS filter installation. Neither IPC command accepts filesystem paths.
mod process;
use super::{acquire, binaries, Answer};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
};
use tauri::AppHandle;

#[cfg(target_os = "macos")]
const PLUGIN_NAME: &str = "replayguard-mask.plugin";
#[cfg(not(target_os = "macos"))]
const PLUGIN_NAME: &str = "replayguard-mask";

#[cfg(target_os = "macos")]
macro_rules! asset {
    ($file:literal) => {
        (
            $file,
            include_bytes!(concat!("../../plugin/dist/replayguard-mask.plugin/", $file)),
        )
    };
}
#[cfg(windows)]
macro_rules! asset {
    ($file:literal) => {
        (
            $file,
            include_bytes!(concat!("../../plugin/dist/replayguard-mask/", $file)),
        )
    };
}

// Embed the signed bundle verbatim. No downloads or user-supplied binaries.
#[cfg(target_os = "macos")]
const FILES: &[(&str, &[u8])] = &[
    asset!("Contents/Info.plist"),
    asset!("Contents/MacOS/replayguard-mask"),
    asset!("Contents/Resources/locale/en-US.ini"),
    asset!("Contents/Resources/locale/ko-KR.ini"),
    asset!("Contents/_CodeSignature/CodeResources"),
];
#[cfg(windows)]
const FILES: &[(&str, &[u8])] = &[
    asset!("bin/64bit/replayguard-mask.dll"),
    asset!("data/locale/en-US.ini"),
    asset!("data/locale/ko-KR.ini"),
];
#[cfg(not(any(windows, target_os = "macos")))]
const FILES: &[(&str, &[u8])] = &[];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Plugin {
    Available,
    Installed,
    Upgrade,
    Conflict,
    Unsupported,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SetupStatus {
    plugin: Plugin,
    ffmpeg: bool,
    plugin_version: Option<&'static str>,
    obs_running: Option<bool>,
}

// The desktop version can advance without changing the bundled OBS filter.
const BUNDLED_VERSION: &str = "0.6.17";
const LEGACY_VERSIONS: [&str; 10] = ["0.6.4", "0.6.5", "0.6.6", "0.6.8", "0.6.9", "0.6.10", "0.6.11", "0.6.12", "0.6.13", "0.6.14"];

fn plugin_dir(app: &AppHandle) -> Option<PathBuf> {
    #[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
    let _ = app;
    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        use tauri::Manager;
        return Some(
            app.path()
                .home_dir()
                .ok()?
                .join("Library/Application Support/obs-studio/plugins")
                .join(PLUGIN_NAME),
        );
    }
    #[cfg(all(windows, target_arch = "x86_64"))]
    {
        use std::path::{Component, Prefix};
        let root = PathBuf::from(std::env::var_os("ProgramData")?);
        if !root.is_absolute()
            || !matches!(root.components().next(), Some(Component::Prefix(c)) if matches!(c.kind(), Prefix::Disk(_)))
            || root.components().any(|c| c == Component::ParentDir)
        {
            return None;
        }
        return Some(root.join("obs-studio/plugins").join(PLUGIN_NAME));
    }
    #[cfg(not(any(
        all(target_os = "macos", target_arch = "aarch64"),
        all(windows, target_arch = "x86_64")
    )))]
    None
}

fn is_link(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Includes junctions as well as ordinary symbolic links.
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    meta.is_symlink()
}

// Check each ancestor before traversing it. Status queries never create folders.
fn directories(path: &Path, create: bool) -> io::Result<bool> {
    if !path.is_absolute() {
        return Err(ErrorKind::InvalidInput.into());
    }
    let chain: Vec<_> = path.ancestors().filter(|p| p.is_absolute()).collect();
    for part in chain.into_iter().rev() {
        let meta = match fs::symlink_metadata(part) {
            Err(e) if e.kind() == ErrorKind::NotFound => {
                if !create {
                    return Ok(false);
                }
                if let Err(e) = fs::create_dir(part) {
                    if e.kind() != ErrorKind::AlreadyExists {
                        return Err(e);
                    }
                }
                fs::symlink_metadata(part)?
            }
            other => other?,
        };
        if is_link(&meta) || !meta.is_dir() {
            return Err(ErrorKind::AlreadyExists.into());
        }
    }
    Ok(true)
}

// Each column represents one complete distributed bundle, indexed by LEGACY_VERSIONS.
// Sizes may differ between releases. No mix of otherwise valid files is accepted.
type LegacyAsset = [(u64, &'static [u8; 32]); LEGACY_VERSIONS.len()];
fn previous_asset(path: &str) -> Option<LegacyAsset> {
    match path {
        #[cfg(target_os = "macos")]
        "Contents/Info.plist" => Some([
            (865, b"\x43\x20\x74\x00\x3d\xc0\xde\x7a\x1a\xea\x4d\x7c\xd1\xe2\x87\x91\x7d\x1e\xfe\x95\xd2\x32\x41\x9f\x81\xe2\x0f\x18\xf7\x34\x7e\x8e"),
            (865, b"\xef\x42\x0f\x28\x4b\x11\xd0\xb5\x8b\xc0\x92\xad\x12\xcc\xcf\x87\x56\x69\x86\xca\x8a\xeb\x25\x0a\x31\x9b\x6d\x3d\x83\x63\xd0\x3a"),
            (865, b"\x01\x65\x2c\x8f\x69\x5b\x20\x8f\xe5\x96\x8c\x5d\xbb\xb7\x0b\x64\x2e\x5e\xe2\x3d\x0c\xc5\xc2\xaa\x76\x29\xc7\xba\x08\x25\xee\xca"),
            (865, b"\xbd\xba\xaa\xf8\x9e\xfd\xef\xd3\x98\x2e\x77\x5d\xfb\x0c\xa7\x76\x16\x2b\xb3\x58\x9e\x3f\x90\x62\xca\xa1\xcb\x6e\x1d\x5f\xf3\xb3"),
            (865, b"\x54\x46\xc3\xc2\x81\xaa\x69\xd7\x83\xd5\x65\xdc\x9f\xda\x21\xea\xd1\x7d\x9c\xc4\x78\x6e\x27\xcb\xbc\x70\x2b\xab\x62\xa2\x30\xc4"),
            (866, b"\x42\xd7\x61\xf0\x46\x89\x0e\xc6\x6a\xe9\x68\xce\x09\x53\xca\xa0\xf1\x00\xe3\x94\xb8\x1b\xae\xe3\x04\x61\x7d\x22\x0e\x66\xbc\x43"),
            (866, b"\xc7\xbe\x69\x93\xec\x22\x60\xfc\x3d\x2a\x25\x9c\x11\x1c\x6d\xfc\x00\x48\x58\x37\x2e\xe1\x3f\xb4\x85\x3a\x71\x31\x99\xfc\x50\x59"),
            (866, b"\x46\x1f\xa1\x1b\x6f\x53\x5e\x76\xdc\xfb\xe0\x1a\x4b\x83\xdc\xd3\x16\xb5\x51\x02\x70\xe0\x78\xd1\xb4\x7c\x88\x4f\x65\x02\x12\x34"),
            (866, b"\x14\xb5\x76\xc8\x9c\xc7\xd4\x3c\x85\x8a\x54\x34\xc2\x4b\x3e\x4e\x80\xbd\xd7\x4a\x45\x24\xb1\xa3\x55\xcb\xef\xde\xba\x34\x2b\x52"),
            (866, b"\xfb\x2a\xf6\x64\x68\x6d\x78\x31\x38\xbe\x13\x5b\xc8\xea\x29\x79\xdb\x51\x1d\xf5\x51\xc3\x1d\xeb\x55\x7d\x16\xc3\xc3\xbe\xa7\xb1"),
        ]),
        #[cfg(target_os = "macos")]
        "Contents/MacOS/replayguard-mask" => Some([
            (3518080, b"\x43\xbc\xcb\xc1\xf7\x4a\xe4\xa2\x2a\x19\x61\x75\x8f\x98\x64\x08\x4a\xf2\x14\x44\x7b\x61\x45\xe9\x8c\x37\x6f\x57\x89\xb3\xfd\x80"),
            (3518080, b"\x66\x50\x88\xe9\xfb\x4b\x2e\x7a\xb1\x5b\x65\x61\xf4\x38\x94\x83\x48\x17\xc0\xc6\xdb\xc8\x56\x53\xd2\x0c\x04\x7d\x4f\x2d\x90\x14"),
            (3535488, b"\x2b\x99\xb9\x75\xfd\xd7\x1f\x93\xdc\xed\x95\x21\xd0\x58\xbc\xa7\x2b\x67\x12\x17\x82\xcc\x47\x98\x89\x8c\xd8\xe6\x26\x3e\x43\x1a"),
            (3535488, b"\x27\x25\x22\x7a\x55\xcb\x80\x69\xba\x7b\xd2\x04\x7a\xe1\xe4\x72\x2e\xa0\xe5\x85\x6b\xb2\x9f\x0d\xe2\x04\xac\xd2\x20\x42\xaa\xd2"),
            (3551936, b"\x6b\xc3\xc4\x66\xa7\xbf\x49\xde\x0b\x9f\x4e\x81\xb5\x33\x52\x97\x11\xbd\x11\xe4\x57\x65\x73\xcf\x35\xa7\x86\xa8\x7f\x9e\x52\xc2"),
            (3552032, b"\xf1\x95\xd7\x33\x23\x37\x69\x00\xc9\xb2\xba\x14\xa8\x34\xd0\xb8\x05\x29\x9a\x39\x1c\x38\x1b\x99\xd1\x49\xd5\x5e\xb2\x73\xd8\xaf"),
            (3568448, b"\xec\x6e\xed\x99\xd7\xf7\x68\x64\x98\xc3\x7a\xf7\xaf\xae\x51\x4d\x95\x10\x09\x29\x86\xf7\x13\x4f\xfa\x06\x36\x0b\x29\xdd\x82\x50"),
            (3568448, b"\x03\x2b\x27\x0a\xf3\xbe\x5a\x90\xaf\x27\x3f\x25\x65\x7b\xc8\x7c\xf5\x32\x26\xb3\x67\x17\xea\x70\x66\x84\xac\x7e\x94\x08\x0f\x61"),
            (56913200, b"\x12\x23\xcb\xa3\x48\x50\xdc\xc9\x1e\x09\x81\xd2\xda\x53\x02\x18\xb7\x00\x6f\x86\xc6\xed\xfd\x6b\xc0\x32\xf5\xaf\xd3\xc8\xb3\x7a"),
            (56913200, b"\xd2\xe5\x3f\x4e\xb3\xe1\xd2\x7d\xb1\x6f\xaf\xcf\xa2\xae\x65\x35\xbd\x22\x3b\x1a\x1a\x64\x68\x64\x2b\xa8\x04\x69\xfd\xab\xc9\x83"),
        ]),
        #[cfg(target_os = "macos")]
        "Contents/Resources/locale/en-US.ini" => Some([
            (760, b"\x73\x77\x03\x21\xba\x06\x1f\xd5\x8d\x8d\x3c\xb9\x3a\x79\x2f\x44\x2a\xc4\x34\x6e\x2d\x70\xb3\x83\x30\x77\xff\xa1\x90\x1d\x87\x7a"),
            (760, b"\x4b\xf7\x79\x1f\x93\x8a\x47\x74\x09\x54\x06\xad\xa2\x0e\xe1\xdb\x77\x36\x63\xab\x72\x8c\x12\x0b\xa3\xc5\xa0\xe3\x30\xe2\xee\x9a"),
            (755, b"\x36\x8d\x88\xbd\xd1\x9b\x22\xe2\x52\x08\xd4\x8a\x8d\x1d\x0f\x48\x17\xec\xe4\x1f\x2c\x2d\x57\x07\x84\x21\x61\x4f\x5d\xfb\x7f\x09"),
            (755, b"\x6c\xa9\x20\x22\x71\x74\x10\x30\xc6\x3f\x9c\x72\xdd\xe5\x5e\x84\xf7\x69\x00\x90\xac\x79\x63\x25\xce\x32\x8d\xd2\xab\x4d\x3d\x14"),
            (755, b"\xc1\x4f\x5a\x51\xba\x5b\x71\xb6\x99\x51\x5a\xe9\x05\xb1\x22\x9d\x2b\x8b\xf4\x81\xac\xba\xb5\x81\x69\xc1\x04\x6c\xee\x52\xb8\xda"),
            (822, b"\x01\x37\x33\x20\x3e\x35\xf3\x2b\x4f\x51\x24\x7c\x20\x5a\xfc\xa8\xf2\x72\xe1\x1a\x5e\x47\x3b\x31\xe6\x4c\xfe\x20\xb4\x00\x9b\xe7"),
            (822, b"\x11\xf2\x4c\x2d\xd6\xd0\x4d\x17\xf0\xa0\xf9\x9b\x7f\x14\x56\x00\xe0\x52\xa5\xa5\xd2\xd9\xa8\x3f\x2d\x46\x09\x2f\x06\x48\xfe\x3c"),
            (822, b"\x4a\xc3\x6d\x96\x3a\x81\x18\x8a\x59\x91\xa7\xae\xb5\x19\x8b\xd9\xab\xed\x67\xc6\xa3\x9e\x55\xaa\x82\x09\x8b\x32\xed\x3b\x95\x82"),
            (832, b"\x49\xd7\x90\xa8\x2d\xd9\x99\x38\xd9\x9b\xa0\x33\xba\x40\x10\x35\x48\x28\x38\xac\xba\x05\xfa\x93\x76\x42\x39\xa2\xf7\xc4\xe1\x05"),
            (832, b"\x62\x94\x20\x23\x46\x06\xa2\xbd\x1b\xa0\x44\x27\xd0\xe8\x34\xbb\x86\x26\x41\xea\xef\xee\x73\x67\x1b\x4a\x86\x88\xfe\x5c\xf6\x68"),
        ]),
        #[cfg(target_os = "macos")]
        "Contents/Resources/locale/ko-KR.ini" => Some([
            (1014, b"\x3b\xe9\x1a\x95\x33\xf1\xa8\xdc\xd2\x9b\xda\x81\xd1\x56\x13\xb7\x38\xf5\x32\xd4\x21\xee\x29\x8f\xa0\xe2\x62\x53\xdb\xb2\x00\x90"),
            (1014, b"\x4d\x66\x7a\xee\x93\x7b\xb3\x90\x0d\x1d\xd7\x73\x0a\x3a\xb8\x5d\x94\x33\xb9\x36\x7b\x93\x44\x52\x05\xe7\xc4\x0d\xd3\x4c\xdf\xe7"),
            (1039, b"\xbe\x0c\xe6\x9e\xe4\x59\x59\xe2\x2b\x84\xb4\xea\x74\xaf\x4e\x74\x72\x04\x37\x9a\x49\xc4\x45\x97\x26\xcb\x0c\xfe\xab\xd0\x67\xb1"),
            (1039, b"\xd2\x08\x05\x21\x2a\x22\xb6\x8c\x78\x6c\x67\xf2\x0e\x2b\xd8\xec\x1b\x85\x5b\xb5\xe5\x09\xc4\x30\x13\xc3\x5e\xc6\x98\xf4\xca\xa1"),
            (1039, b"\xa1\x4a\x94\xf1\x59\x33\x02\xa2\x36\x94\x6d\xaf\xd7\xeb\xf9\x82\x47\x48\x84\x35\x05\x5d\x38\xbe\xb9\x2c\x72\x4e\x82\x5e\x20\xad"),
            (1146, b"\xa5\xc5\x1e\x51\x87\x79\x7b\x5d\x22\xbd\xa8\xaa\xa8\xa5\x70\xf5\x44\x9d\xd8\x5d\x8c\x7d\x41\x90\x25\x53\x87\xd5\xb7\x3e\xfe\x88"),
            (1146, b"\xd8\xbb\xa9\xaa\xf4\xd7\xb0\x1e\x51\x0e\xee\x09\xc4\xf3\xa1\x76\x8b\x98\xc1\x31\xdb\xa7\x53\xe9\xfe\xd3\x52\xf4\xc6\x09\x7f\xa0"),
            (1146, b"\x72\x1a\x66\x37\xfd\xad\x2e\x2a\x70\x08\x7c\x4a\x98\xeb\xbd\x58\xe8\x31\x3f\x30\x8b\xf7\x50\x08\xb7\x57\xba\x2b\x7d\xf3\xb0\x55"),
            (1156, b"\x59\x4a\x21\x27\x1c\x1d\x98\x8c\x70\x9a\xda\x03\x0e\x81\xc2\xb8\x21\xb6\x71\xde\xbe\x61\xa1\xec\xfd\x62\x96\x0b\x25\x37\x25\x81"),
            (1156, b"\xbd\xa7\x91\x43\x34\xca\x97\xe9\xdb\x72\xfb\x93\xbd\x30\x30\x71\xd5\x9a\x04\x38\xbc\xd2\x38\x71\x88\x67\x74\x21\xe2\x53\xcf\x53"),
        ]),
        #[cfg(target_os = "macos")]
        "Contents/_CodeSignature/CodeResources" => Some([
            (2692, b"\xae\xd1\xb7\x32\xf0\x55\x6c\x8e\x44\x0a\x29\xa7\xbc\x0d\x46\x94\xa8\xd3\xc5\x10\xb5\x56\x80\x36\xe6\x97\x30\x07\xed\xc9\xbd\x91"),
            (2692, b"\x33\x92\x2e\xc3\x8b\x22\x77\xd3\xf2\x9c\xd6\xdd\x7d\x93\x57\xdc\x4b\x80\xca\x86\xcf\x06\x89\x4d\x85\x2d\x65\x7e\xf4\x1c\x41\x59"),
            (2692, b"\xfc\x94\x26\x3d\x55\x42\x47\x9f\xf4\xe0\x7d\x19\x36\x17\x48\x5f\x51\xdb\xc2\x16\x3f\x16\x14\x70\xa6\x73\x66\xd8\x95\x4b\xf2\x12"),
            (2692, b"\xfa\x1f\x3a\x97\xad\x20\x89\xd7\x6e\xaa\xb0\xb0\x01\x2c\x7e\x0b\x46\x4a\x16\xd3\x3c\x14\x2a\xf1\x33\xb4\x96\xfa\x45\x5c\x8c\xf4"),
            (2692, b"\x96\x9d\x08\x1d\x75\x56\x48\x63\x45\xd9\x8d\x1a\xfe\xfd\x45\xe4\xca\xbe\xdb\x61\xfe\x0d\xc5\x94\x1a\x84\x50\x05\xf0\x8b\xbc\x17"),
            (2692, b"\x3f\x05\xcf\x63\x59\x40\xee\xdf\xeb\x3e\x9a\xcb\xd8\x0d\xcc\xa4\xbd\xe1\x4b\x24\x2d\x78\x15\xf2\x33\xca\x30\xc2\xba\xb2\x4e\x40"),
            (2692, b"\xb8\x90\x4c\xf0\x86\x0a\xf9\xd4\x3a\x3b\x01\x1a\x71\x6a\x0a\x59\x1b\x1f\x40\x27\x86\xfa\x3a\xc3\xe7\x2b\xe9\xa3\x84\x10\xfe\x4e"),
            (2692, b"\x72\x6e\x00\x9f\xa4\xc4\x1f\x79\x79\x74\xbd\x00\xdf\xaf\xd1\x42\xe4\x4d\x9f\x19\xd7\x99\xd0\x44\x07\x32\x82\x6d\x9a\x08\xe4\x46"),
            (2692, b"\x0f\x15\xac\x7d\xbd\x16\x30\xa4\x05\xc4\x14\xcb\xa0\xc7\xa3\xc6\xfa\xcb\xca\x85\xf4\xd5\xc1\x97\xcb\xd1\x29\x91\x00\x5d\xb8\xee"),
            (2692, b"\x0a\x2a\x89\xe7\x82\x3e\x69\xbd\x42\x69\xdd\x59\x0e\xd9\x69\x1c\x63\x73\xad\x3a\xf1\x2d\x21\x21\xe8\x44\x30\x1c\x0e\x03\x1e\x65"),
        ]),
        #[cfg(windows)]
        "bin/64bit/replayguard-mask.dll" => Some([
            (3866624, b"\x0b\x56\xd5\x9f\x34\x80\xee\x74\x99\x7a\x75\xc9\x23\xc0\xf8\xda\x1d\xac\x87\x19\x3e\xfb\x62\x8c\x57\x94\x94\xaf\xd0\xa1\x70\x2b"),
            (3866624, b"\xa7\x72\x5b\x7b\xf6\x0d\xdd\x87\x84\xd1\x4e\x5b\x12\xf6\x7a\xa1\x99\xbb\xf8\x0b\xc2\x32\xec\x0d\x4f\xa6\x9c\x0e\x08\x4b\x4b\x8c"),
            (3880960, b"\x13\x3e\xb5\x94\x68\xef\x71\x49\x91\x07\xb7\xb0\xfd\x3d\x36\x60\xa6\x57\x72\x64\x57\xa9\xef\x83\xb3\x76\x1c\xb7\xf6\x38\x24\x12"),
            (3886080, b"\x91\x3d\xd4\x5e\xc5\x75\x25\x60\x08\x3c\xb5\x3c\xbb\x27\xcb\x36\x57\x99\x32\x94\xf2\x5c\x65\x5c\xd0\x25\x9c\x72\x8c\x02\x9c\x0e"),
            (3901952, b"\x94\xd0\xd4\x54\x65\xfe\xc4\x71\x91\x3e\x5d\x1a\x26\x84\x67\xed\x1c\xc1\x92\x38\x09\xfd\x68\xa7\x05\x9e\x6a\xb8\x97\xfa\xe4\xa5"),
            (3904000, b"\x21\x21\xb6\x3f\xa2\xb7\xb4\x4b\xd4\x6e\x8d\x98\x15\x2b\x29\xa0\x79\x35\xfc\x7f\x1a\x54\x9d\xa9\x75\xca\x50\x07\x50\x32\x74\x45"),
            (3915776, b"\x8d\x4c\xeb\x9a\x8a\xd7\xea\xf5\x3e\x8e\x06\xf9\x3a\x9e\xf5\x81\x21\x52\x34\xcd\xd7\xf9\x69\xdd\xbd\x81\x5e\x3f\xe0\x73\x4b\x13"),
            (3915264, b"\xa0\xa1\xcc\xc2\x96\xc8\x97\xaf\x4b\xec\x31\xfb\x38\xe0\x72\x9c\xf3\x42\x13\xf8\xb0\x6f\x13\x1c\xb4\xe8\x3b\x69\x46\x83\x14\x60"),
            (61716480, b"\xea\xcb\xfa\x3e\x40\xb7\x48\x7d\x13\x63\x2e\x32\x29\x2b\x1c\xfa\x72\x4b\xcc\x41\x65\x58\x5b\xf0\x8f\xac\xe1\xf7\x88\x7b\x62\x3b"),
            (61717504, b"\x01\xe6\x83\xe6\xc8\xf8\xf2\xbb\x6e\x8e\xab\x5b\xc7\xd9\x61\x7d\x76\xd7\x1d\xe6\xbf\xb8\x1c\xe3\xcb\xa6\x71\xa6\x59\x36\x5e\xc0"),
        ]),
        #[cfg(windows)]
        "data/locale/en-US.ini" => Some([
            (760, b"\x73\x77\x03\x21\xba\x06\x1f\xd5\x8d\x8d\x3c\xb9\x3a\x79\x2f\x44\x2a\xc4\x34\x6e\x2d\x70\xb3\x83\x30\x77\xff\xa1\x90\x1d\x87\x7a"),
            (760, b"\x4b\xf7\x79\x1f\x93\x8a\x47\x74\x09\x54\x06\xad\xa2\x0e\xe1\xdb\x77\x36\x63\xab\x72\x8c\x12\x0b\xa3\xc5\xa0\xe3\x30\xe2\xee\x9a"),
            (755, b"\x36\x8d\x88\xbd\xd1\x9b\x22\xe2\x52\x08\xd4\x8a\x8d\x1d\x0f\x48\x17\xec\xe4\x1f\x2c\x2d\x57\x07\x84\x21\x61\x4f\x5d\xfb\x7f\x09"),
            (755, b"\x6c\xa9\x20\x22\x71\x74\x10\x30\xc6\x3f\x9c\x72\xdd\xe5\x5e\x84\xf7\x69\x00\x90\xac\x79\x63\x25\xce\x32\x8d\xd2\xab\x4d\x3d\x14"),
            (755, b"\xc1\x4f\x5a\x51\xba\x5b\x71\xb6\x99\x51\x5a\xe9\x05\xb1\x22\x9d\x2b\x8b\xf4\x81\xac\xba\xb5\x81\x69\xc1\x04\x6c\xee\x52\xb8\xda"),
            (822, b"\x01\x37\x33\x20\x3e\x35\xf3\x2b\x4f\x51\x24\x7c\x20\x5a\xfc\xa8\xf2\x72\xe1\x1a\x5e\x47\x3b\x31\xe6\x4c\xfe\x20\xb4\x00\x9b\xe7"),
            (822, b"\x11\xf2\x4c\x2d\xd6\xd0\x4d\x17\xf0\xa0\xf9\x9b\x7f\x14\x56\x00\xe0\x52\xa5\xa5\xd2\xd9\xa8\x3f\x2d\x46\x09\x2f\x06\x48\xfe\x3c"),
            (822, b"\x4a\xc3\x6d\x96\x3a\x81\x18\x8a\x59\x91\xa7\xae\xb5\x19\x8b\xd9\xab\xed\x67\xc6\xa3\x9e\x55\xaa\x82\x09\x8b\x32\xed\x3b\x95\x82"),
            (832, b"\x49\xd7\x90\xa8\x2d\xd9\x99\x38\xd9\x9b\xa0\x33\xba\x40\x10\x35\x48\x28\x38\xac\xba\x05\xfa\x93\x76\x42\x39\xa2\xf7\xc4\xe1\x05"),
            (832, b"\x62\x94\x20\x23\x46\x06\xa2\xbd\x1b\xa0\x44\x27\xd0\xe8\x34\xbb\x86\x26\x41\xea\xef\xee\x73\x67\x1b\x4a\x86\x88\xfe\x5c\xf6\x68"),
        ]),
        #[cfg(windows)]
        "data/locale/ko-KR.ini" => Some([
            (1014, b"\x3b\xe9\x1a\x95\x33\xf1\xa8\xdc\xd2\x9b\xda\x81\xd1\x56\x13\xb7\x38\xf5\x32\xd4\x21\xee\x29\x8f\xa0\xe2\x62\x53\xdb\xb2\x00\x90"),
            (1014, b"\x4d\x66\x7a\xee\x93\x7b\xb3\x90\x0d\x1d\xd7\x73\x0a\x3a\xb8\x5d\x94\x33\xb9\x36\x7b\x93\x44\x52\x05\xe7\xc4\x0d\xd3\x4c\xdf\xe7"),
            (1039, b"\xbe\x0c\xe6\x9e\xe4\x59\x59\xe2\x2b\x84\xb4\xea\x74\xaf\x4e\x74\x72\x04\x37\x9a\x49\xc4\x45\x97\x26\xcb\x0c\xfe\xab\xd0\x67\xb1"),
            (1039, b"\xd2\x08\x05\x21\x2a\x22\xb6\x8c\x78\x6c\x67\xf2\x0e\x2b\xd8\xec\x1b\x85\x5b\xb5\xe5\x09\xc4\x30\x13\xc3\x5e\xc6\x98\xf4\xca\xa1"),
            (1039, b"\xa1\x4a\x94\xf1\x59\x33\x02\xa2\x36\x94\x6d\xaf\xd7\xeb\xf9\x82\x47\x48\x84\x35\x05\x5d\x38\xbe\xb9\x2c\x72\x4e\x82\x5e\x20\xad"),
            (1146, b"\xa5\xc5\x1e\x51\x87\x79\x7b\x5d\x22\xbd\xa8\xaa\xa8\xa5\x70\xf5\x44\x9d\xd8\x5d\x8c\x7d\x41\x90\x25\x53\x87\xd5\xb7\x3e\xfe\x88"),
            (1146, b"\xd8\xbb\xa9\xaa\xf4\xd7\xb0\x1e\x51\x0e\xee\x09\xc4\xf3\xa1\x76\x8b\x98\xc1\x31\xdb\xa7\x53\xe9\xfe\xd3\x52\xf4\xc6\x09\x7f\xa0"),
            (1146, b"\x72\x1a\x66\x37\xfd\xad\x2e\x2a\x70\x08\x7c\x4a\x98\xeb\xbd\x58\xe8\x31\x3f\x30\x8b\xf7\x50\x08\xb7\x57\xba\x2b\x7d\xf3\xb0\x55"),
            (1156, b"\x59\x4a\x21\x27\x1c\x1d\x98\x8c\x70\x9a\xda\x03\x0e\x81\xc2\xb8\x21\xb6\x71\xde\xbe\x61\xa1\xec\xfd\x62\x96\x0b\x25\x37\x25\x81"),
            (1156, b"\xbd\xa7\x91\x43\x34\xca\x97\xe9\xdb\x72\xfb\x93\xbd\x30\x30\x71\xd5\x9a\x04\x38\xbc\xd2\x38\x71\x88\x67\x74\x21\xe2\x53\xcf\x53"),
        ]),
        _ => None,
    }
}

// Do not traverse unknown directories or accept hidden files, alternate
// casing, links, junctions or non-regular entries in an upgrade candidate.
fn inventory(root: &Path, sub: &Path) -> io::Result<Option<usize>> {
    let mut count = 0;
    for item in fs::read_dir(root.join(sub))? {
        let rel = sub.join(item?.file_name());
        let meta = fs::symlink_metadata(root.join(&rel))?;
        if is_link(&meta) {
            return Ok(None);
        }
        if meta.is_dir()
            && FILES
                .iter()
                .any(|(f, _)| Path::new(f).starts_with(&rel) && Path::new(f) != rel)
        {
            let Some(n) = inventory(root, &rel)? else {
                return Ok(None);
            };
            count += n;
        } else if meta.is_file() && FILES.iter().any(|(f, _)| Path::new(f) == rel) {
            count += 1;
        } else {
            return Ok(None);
        }
    }
    Ok(Some(count))
}

fn inspect(target: &Path) -> io::Result<Plugin> {
    inspect_version(target).map(|(state, _)| state)
}

fn inspect_version(target: &Path) -> io::Result<(Plugin, Option<&'static str>)> {
    if !directories(target, false)? {
        return Ok((Plugin::Available, None));
    }
    if inventory(target, Path::new(""))? != Some(FILES.len()) {
        return Ok((Plugin::Conflict, None));
    }
    let (mut current, mut previous) = (true, [true; LEGACY_VERSIONS.len()]);
    for &(relative, bytes) in FILES {
        let p = target.join(relative);
        if !directories(p.parent().unwrap(), false)? {
            return Ok((Plugin::Conflict, None));
        }
        let meta = fs::symlink_metadata(&p)?;
        let old = previous_asset(relative);
        if is_link(&meta)
            || !meta.is_file()
            || (meta.len() != bytes.len() as u64
                && !old.is_some_and(|assets| assets.iter().any(|(len, _)| *len == meta.len())))
        {
            return Ok((Plugin::Conflict, None));
        }
        #[cfg(target_os = "macos")]
        if relative.starts_with("Contents/MacOS/") {
            use std::os::unix::fs::PermissionsExt;
            if meta.permissions().mode() & 0o100 == 0 {
                return Ok((Plugin::Conflict, None));
            }
        }
        let actual = fs::read(&p)?;
        current &= actual == bytes;
        if let Some(assets) = old {
            let digest = Sha256::digest(&actual);
            for (matched, (len, hash)) in previous.iter_mut().zip(assets) {
                *matched &= len == actual.len() as u64 && digest.as_slice() == hash;
            }
        } else {
            previous.fill(false);
        }
        if !current && !previous.contains(&true) {
            return Ok((Plugin::Conflict, None));
        }
    }
    Ok(if current {
        (Plugin::Installed, Some(BUNDLED_VERSION))
    } else if let Some(i) = previous.iter().position(|&matched| matched) {
        (Plugin::Upgrade, Some(LEGACY_VERSIONS[i]))
    } else {
        (Plugin::Conflict, None)
    })
}

// Publish the entire folder at once. Never replace a competing installation,
// including an empty folder created between the initial check and this call.
#[cfg(target_os = "macos")]
fn publish(from: &Path, to: &Path) -> io::Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    extern "C" {
        fn renamex_np(from: *const i8, to: *const i8, flags: u32) -> i32;
    }
    const RENAME_EXCL: u32 = 4;
    const RENAME_NOFOLLOW_ANY: u32 = 16;
    let from = CString::new(from.as_os_str().as_bytes())?;
    let to = CString::new(to.as_os_str().as_bytes())?;
    // SAFETY: both NUL-terminated path buffers remain live throughout the call.
    if unsafe {
        renamex_np(
            from.as_ptr(),
            to.as_ptr(),
            RENAME_EXCL | RENAME_NOFOLLOW_ANY,
        )
    } != 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(windows)]
fn publish(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    extern "system" {
        fn MoveFileW(from: *const u16, to: *const u16) -> i32;
    }
    let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    let from = wide(from);
    let to = wide(to);
    // SAFETY: the fixed paths have no interior NUL and both buffers outlive the call.
    if unsafe { MoveFileW(from.as_ptr(), to.as_ptr()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(not(any(windows, target_os = "macos")))]
fn publish(_: &Path, _: &Path) -> io::Result<()> {
    Err(ErrorKind::Unsupported.into())
}

// The old installation stays outside OBS's plugins tree after a successful
// update. Never give a TempDir destructor ownership of files moved from it.
fn upgrade_bundle(
    target: &Path,
    stage: &Path,
    query: &mut impl FnMut() -> Option<bool>,
) -> io::Result<()> {
    let obs = target
        .parent()
        .and_then(Path::parent)
        .ok_or(ErrorKind::InvalidInput)?;
    let backups = obs.join("Keyveil-backups");
    directories(&backups, true)?;
    let backup_dir = tempfile::Builder::new()
        .prefix("previous-")
        .tempdir_in(&backups)?;
    if inspect(target)? != Plugin::Upgrade || !directories(backup_dir.path(), false)? {
        return Err(ErrorKind::AlreadyExists.into());
    }
    require_stopped(query())?;
    let backup_dir = backup_dir.keep();
    let backup = backup_dir.join(PLUGIN_NAME);
    if let Err(err) = publish(target, &backup) {
        let _ = fs::remove_dir(&backup_dir);
        return Err(err);
    }
    // Recheck the exact tree after the move. No-clobber publication applies
    // to rollback as well, even if a competing installer appeared.
    let result = inspect(&backup).and_then(|status| {
        if status != Plugin::Upgrade || !directories(target.parent().unwrap(), false)? {
            return Err(ErrorKind::AlreadyExists.into());
        }
        require_stopped(query())?;
        publish(stage, target)
    });
    if let Err(err) = result {
        if !matches!(directories(target.parent().unwrap(), false), Ok(true))
            || publish(&backup, target).is_err()
        {
            return Err(io::Error::other(RestoreFailed));
        }
        let _ = fs::remove_dir(backup_dir);
        return Err(err);
    }
    Ok(())
}

#[derive(Debug)]
struct RestoreFailed;
impl std::fmt::Display for RestoreFailed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("manual restore required")
    }
}
impl std::error::Error for RestoreFailed {}

#[derive(Debug, PartialEq, Eq)]
enum ObsBlock {
    Running,
    Unknown,
}
impl ObsBlock {
    fn code(&self) -> &'static str {
        match self {
            Self::Running => "obs_running",
            Self::Unknown => "obs_unknown",
        }
    }
}
impl std::fmt::Display for ObsBlock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.code())
    }
}
impl std::error::Error for ObsBlock {}

fn require_stopped(running: Option<bool>) -> io::Result<()> {
    match running {
        Some(false) => Ok(()),
        Some(true) => Err(io::Error::other(ObsBlock::Running)),
        None => Err(io::Error::other(ObsBlock::Unknown)),
    }
}

fn install(
    target: &Path,
    upgrade: bool,
    mut query: impl FnMut() -> Option<bool>,
) -> io::Result<()> {
    match inspect(target)? {
        Plugin::Installed => return Ok(()),
        Plugin::Available if !upgrade => {}
        Plugin::Upgrade if upgrade => {}
        _ => return Err(ErrorKind::AlreadyExists.into()),
    }
    // Never trust the status returned before confirmation. A newly started
    // OBS instance also prevents publication even if staging has completed.
    require_stopped(query())?;
    let parent = target.parent().ok_or(ErrorKind::InvalidInput)?;
    directories(parent, true)?;
    let stage = tempfile::Builder::new()
        .prefix(".replayguard-")
        .tempdir_in(parent)?;
    for &(relative, bytes) in FILES {
        let p = stage.path().join(relative);
        fs::create_dir_all(p.parent().unwrap())?;
        fs::write(&p, bytes)?;
        #[cfg(target_os = "macos")]
        if relative.starts_with("Contents/MacOS/") {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&p, fs::Permissions::from_mode(0o755))?;
        }
    }
    if upgrade {
        upgrade_bundle(target, stage.path(), &mut query)?;
    } else {
        require_stopped(query())?;
        publish(stage.path(), target)?;
    }
    // The old temporary path is now absent. Never clean up the published tree.
    let _ = stage.keep();
    Ok(())
}

fn status(app: &AppHandle) -> SetupStatus {
    let (plugin, plugin_version) = plugin_dir(app).map_or((Plugin::Unsupported, None), |dir| {
        inspect_version(&dir).unwrap_or((Plugin::Conflict, None))
    });
    SetupStatus {
        plugin,
        ffmpeg: binaries().is_ok(),
        plugin_version,
        obs_running: process::running(),
    }
}

#[tauri::command]
pub(super) async fn obs_running() -> Option<bool> {
    tauri::async_runtime::spawn_blocking(process::running)
        .await
        .ok()
        .flatten()
}

#[tauri::command]
pub(super) async fn typing_example() -> Answer<tauri::ipc::Response> {
    tauri::async_runtime::spawn_blocking(rg_media::typing_example)
        .await
        .map(tauri::ipc::Response::new)
        .map_err(|_| "예시 소리를 불러오지 못했어요. 다시 시도해 주세요.".into())
}

#[tauri::command]
pub(super) async fn setup_status(app: AppHandle) -> Answer<SetupStatus> {
    tauri::async_runtime::spawn_blocking(move || status(&app))
        .await
        .map_err(|_| "설치 상태를 확인하지 못했어요. 다시 시도해 주세요.".into())
}

#[tauri::command]
pub(super) async fn install_obs(app: AppHandle, upgrade: Option<bool>) -> Answer<SetupStatus> {
    let lease = acquire(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        let _lease = lease;
        let target = plugin_dir(&app).ok_or("이 컴퓨터에서 OBS 플러그인 설치 위치를 찾지 못했어요.")?;
        install(&target, upgrade==Some(true), process::running).map_err(|err| {
            if let Some(blocked) = err.get_ref().and_then(|cause|cause.downcast_ref::<ObsBlock>()) {
                return blocked.code();
            }
            match err.kind() {
            _ if err.get_ref().is_some_and(|cause| cause.is::<RestoreFailed>()) =>
                "이전 플러그인을 자동으로 복원하지 못했어요. OBS를 종료하고 obs-studio 폴더의 Keyveil-backups에서 이전 버전을 확인해 주세요.",
            ErrorKind::AlreadyExists | ErrorKind::NotFound => "기존 파일은 그대로 뒀어요. OBS 플러그인 폴더에 같은 이름의 파일이 있는지 확인해 주세요.",
            #[cfg(windows)]
            ErrorKind::PermissionDenied => "플러그인 설치 권한이 없어요. OBS를 종료한 뒤 설치 폴더의 안내에 따라 직접 설치해 주세요.\n%LocalAppData%\\Programs\\Keyveil\\app\\00-Start-KO.txt",
            #[cfg(not(windows))]
            ErrorKind::PermissionDenied => "OBS 플러그인 폴더에 쓸 수 없어요. 폴더의 쓰기 권한을 확인해 주세요.",
            _ => "플러그인을 설치하지 못했어요. OBS를 종료하고 저장 공간을 확인한 뒤 다시 시도해 주세요.",
            }
        })?;
        Ok(status(&app))
    })
    .await
    .map_err(|_| "설치가 중단됐어요. 설치 상태를 다시 확인해 주세요.".to_string())?
}

#[cfg(all(test, any(windows, target_os = "macos")))]
mod tests {
    use super::*;

    fn temp() -> (tempfile::TempDir, PathBuf) {
        let root = tempfile::tempdir().unwrap();
        let path = root
            .path()
            .canonicalize()
            .unwrap()
            .join("plugins")
            .join(PLUGIN_NAME);
        (root, path)
    }

    #[test]
    fn running_or_unknown_never_writes_or_publishes() {
        for (state, code) in [(Some(true), "obs_running"), (None, "obs_unknown")] {
            let (_root, target) = temp();
            let blocked = install(&target, false, || state).unwrap_err();
            assert_eq!(blocked.to_string(), code);
            assert!(!target.parent().unwrap().exists());
            let mut checks = [Some(false), state].into_iter();
            let blocked = install(&target, false, || checks.next().unwrap()).unwrap_err();
            assert_eq!(blocked.to_string(), code);
            assert!(!target.exists());
            assert_eq!(fs::read_dir(target.parent().unwrap()).unwrap().count(), 0);
        }
    }

    #[test]
    fn installed_bundle_can_be_read_while_running() {
        let (_root, target) = temp();
        install(&target, false, || Some(false)).unwrap();
        assert_eq!(
            inspect_version(&target).unwrap(),
            (Plugin::Installed, Some(BUNDLED_VERSION))
        );
        install(&target, false, || {
            panic!("read-only already-installed check queried OBS")
        })
        .unwrap();
    }

    #[test]
    fn first_check_is_read_only_and_install_is_repeatable() {
        let (_root, target) = temp();
        assert_eq!(inspect(&target).unwrap(), Plugin::Available);
        assert!(!target.parent().unwrap().exists());
        install(&target, false, || Some(false)).unwrap();
        assert_eq!(inspect(&target).unwrap(), Plugin::Installed);
        let binary = target.join(FILES[0].0);
        let time = binary.metadata().unwrap().modified().unwrap();
        install(&target, false, || Some(false)).unwrap();
        assert_eq!(binary.metadata().unwrap().modified().unwrap(), time);
        assert_eq!(fs::read_dir(target.parent().unwrap()).unwrap().count(), 1);
        fs::write(&binary, b"keep").unwrap();
        assert!(install(&target, false, || Some(false)).is_err());
        assert_eq!(fs::read(&binary).unwrap(), b"keep");
    }

    #[test]
    fn refuses_existing_directory_or_racing_publication() {
        let (_root, target) = temp();
        fs::create_dir_all(&target).unwrap();
        assert!(install(&target, false, || Some(false)).is_err());
        let other = target.with_file_name("other");
        fs::create_dir(&other).unwrap();
        assert!(publish(&other, &target).is_err());
        assert!(other.exists() && target.exists());
    }

    #[test]
    fn no_upgrade_of_an_unknown_bundle_or_an_absent_target() {
        let (_root, target) = temp();
        assert!(install(&target, true, || Some(false)).is_err());
        assert!(!target.exists());
        install(&target, false, || Some(false)).unwrap();
        let extra = target.join("my-presets");
        fs::create_dir(&extra).unwrap();
        assert_eq!(inspect(&target).unwrap(), Plugin::Conflict);
        fs::write(extra.join("user.ini"), b"keep").unwrap();
        assert!(install(&target, true, || Some(false)).is_err());
        assert_eq!(fs::read(extra.join("user.ini")).unwrap(), b"keep");
        assert!(!target
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join("Keyveil-backups")
            .exists());
    }

    #[cfg(unix)]
    #[test]
    fn valid_bytes_through_a_symlink_are_not_an_installed_plugin() {
        let (root, target) = temp();
        install(&target, false, || Some(false)).unwrap();
        let p = target.join(FILES[0].0);
        let other = root.path().join("outside");
        fs::rename(&p, &other).unwrap();
        std::os::unix::fs::symlink(&other, &p).unwrap();
        assert_eq!(inspect(&target).unwrap(), Plugin::Conflict);
        assert!(install(&target, true, || Some(false)).is_err());
        assert_eq!(fs::read(other).unwrap(), FILES[0].1);
    }

    #[cfg(unix)]
    #[test]
    fn refuses_symlink_parent_and_symlink_target() {
        use std::os::unix::fs::symlink;
        let (root, target) = temp();
        let outside = root.path().join("other");
        fs::create_dir(&outside).unwrap();
        let parent = target.parent().unwrap();
        symlink(&outside, parent).unwrap();
        assert!(install(&target, false, || Some(false)).is_err());
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
        fs::remove_file(parent).unwrap();
        fs::create_dir(parent).unwrap();
        symlink(&outside, &target).unwrap();
        assert!(install(&target, false, || Some(false)).is_err());
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
    }
}
