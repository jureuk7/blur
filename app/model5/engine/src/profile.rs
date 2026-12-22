//! Shared per-user storage. Read a single immutable snapshot when starting an
//! export, opening an A/B comparison or creating an OBS filter. No audio I/O.
use crate::personal::PersonalModel;
use std::{env, io::Read, path::PathBuf};

pub const MAX_FILE: usize = 32767 + super::texture::BANK_BYTES;

pub fn path() -> Result<PathBuf, String> {
    #[cfg(windows)]
    let root = env::var_os("LOCALAPPDATA").map(PathBuf::from);
    #[cfg(target_os = "macos")]
    let root = env::var_os("HOME").map(|x| PathBuf::from(x).join("Library/Application Support"));
    #[cfg(not(any(windows, target_os = "macos")))]
    let root = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|x| PathBuf::from(x).join(".local/share")));
    root.filter(|p| p.is_absolute())
        .map(|p| p.join("Keyveil").join("personal.kvp"))
        .ok_or_else(|| "개인 모델을 저장할 폴더를 찾을 수 없어요.".into())
}

fn parse(bytes: &[u8]) -> Option<PersonalModel> {
    if bytes.get(..5)? != b"KVP1\x01" {
        return None;
    }
    let n = *bytes.get(5)? as usize;
    let name = std::str::from_utf8(bytes.get(6..6 + n)?).ok()?;
    if name.trim().is_empty() || name.chars().count() > 32 {
        return None;
    }
    PersonalModel::decode(bytes.get(6 + n..)?).ok()
}

pub(crate) fn active() -> Option<PersonalModel> {
    let mut buf = vec![0u8; MAX_FILE + 1];
    let mut reader = std::fs::File::open(path().ok()?).ok()?;
    let mut pos = 0;
    while pos < buf.len() {
        match reader.read(&mut buf[pos..]).ok()? {
            0 => return parse(&buf[..pos]),
            len => pos += len,
        }
    }
    None
}
#[cfg(test)]
mod tests {
    #[test]
    fn truncated_or_inactive_fail_closed() {
        for bytes in [
            b"".as_slice(),
            b"KVP1",
            b"KVP1\x01\x80",
            b"KVP1\x00\x01a",
            b"KVP1\x01\x01a",
        ] {
            assert!(super::parse(bytes).is_none())
        }
    }
}
