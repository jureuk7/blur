// SPDX-License-Identifier: GPL-2.0-or-later
//! The installer and editor trust the same GyanD FFmpeg 9.1 Essentials pair.
//! Called by the blocking media/setup workers, never on the audio thread.
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, Metadata},
    io::{self, Read},
    path::{Component, Path, PathBuf},
    sync::Mutex,
    time::SystemTime,
};

const TOOLS: [(&str, u64, &str); 2] = [
    (
        "ffmpeg.exe",
        110_590_976,
        "ed8f66cb877087a96f5bbb40a2944f0e764f2ad8870d5cb647360d912e62bc07",
    ),
    (
        "ffprobe.exe",
        110_374_912,
        "df0199f606faa88e9ad192732a7c3987acfb647663534c297772e17730611a08",
    ),
];

#[derive(PartialEq)]
struct Stamp {
    len: u64,
    created: SystemTime,
    modified: SystemTime,
    #[cfg(unix)]
    identity: (u64, u64, i64, i64),
}

#[derive(PartialEq)]
struct Pair {
    directory: PathBuf,
    stamps: [Stamp; 2],
}

// Keep one positive result for this process only. Opening a different pair,
// a missing file, or a change to either file invalidates the entire entry.
static CACHE: Mutex<Option<Pair>> = Mutex::new(None);

fn linked(m: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        m.file_attributes() & 0x400 != 0 // includes junctions
    }
    #[cfg(not(windows))]
    m.is_symlink()
}

fn stamp(m: Metadata, expected: u64) -> io::Result<Stamp> {
    if linked(&m) || !m.is_file() || m.len() != expected {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(Stamp {
        len: m.len(),
        created: m.created()?,
        modified: m.modified()?,
        #[cfg(unix)]
        identity: {
            use std::os::unix::fs::MetadataExt;
            (m.dev(), m.ino(), m.ctime(), m.ctime_nsec())
        },
    })
}

fn inspect(root: &Path) -> io::Result<Pair> {
    if !root.is_absolute() || root.components().any(|p| matches!(p, Component::ParentDir)) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    // Check before canonicalizing so links and junctions cannot be hidden.
    let dirs: Vec<_> = root.ancestors().filter(|p| p.is_absolute()).collect();
    for folder in dirs.into_iter().rev() {
        let meta = fs::symlink_metadata(folder)?;
        if linked(&meta) || !meta.is_dir() {
            return Err(io::ErrorKind::InvalidData.into());
        }
    }
    let directory = root.canonicalize()?;
    let entry =
        |(name, len, _): (&str, u64, &str)| stamp(fs::symlink_metadata(directory.join(name))?, len);
    let stamps = [entry(TOOLS[0])?, entry(TOOLS[1])?];
    Ok(Pair { directory, stamps })
}

fn check(root: &Path, previous: Option<&Pair>) -> io::Result<Pair> {
    let current = inspect(root)?;
    if previous == Some(&current) {
        return Ok(current);
    }
    let mut buf = [0u8; 64 * 1024];
    for ((name, len, expected), record) in TOOLS.iter().zip(&current.stamps) {
        let mut options = File::options();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // Deny concurrent writes/deletes during the hash and open a
            // reparse point itself if a file was swapped after inspection.
            options.share_mode(1).custom_flags(0x0020_0000);
        }
        let mut file = options.open(current.directory.join(name))?;
        if stamp(file.metadata()?, *len)? != *record {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut digest = Sha256::new();
        let mut data = (&mut file).take(*len);
        while data.limit() != 0 {
            let n = data.read(&mut buf)?;
            if n == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            digest.update(&buf[..n]);
        }
        let hash = digest.finalize();
        if hash
            .iter()
            .enumerate()
            .any(|(i, byte)| u8::from_str_radix(&expected[2 * i..2 * i + 2], 16) != Ok(*byte))
            || stamp(file.metadata()?, *len)? != *record
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
    }
    if inspect(root)? != current {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(current)
}

pub(crate) fn verified(root: &Path) -> bool {
    let Ok(mut entry) = CACHE.lock() else {
        return false;
    };
    *entry = check(root, entry.as_ref()).ok();
    entry.is_some()
}
