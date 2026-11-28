use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::error::{CoreError, CoreResult};

pub const TEMP_SUFFIX: &str = ".onyx.tmp";

pub fn temp_path_for(target: &Path) -> PathBuf {
    let mut os = target.as_os_str().to_os_string();
    let suffix = format!(".{}{TEMP_SUFFIX}", std::process::id());
    os.push(suffix);
    PathBuf::from(os)
}

pub fn write_bytes_atomic(target: &Path, bytes: &[u8]) -> CoreResult<()> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }

    let tmp = temp_path_for(target);
    let write_res = (|| -> std::io::Result<()> {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(err.into());
    }

    rename_with_retry(&tmp, target).map_err(|err| {
        let _ = fs::remove_file(&tmp);
        CoreError::storage(format!(
            "failed to commit atomic write to {}: {err}",
            target.display()
        ))
    })
}

pub fn write_json_atomic<T: Serialize>(target: &Path, value: &T) -> CoreResult<()> {
    let bytes = serde_json::to_vec_pretty(value)?;
    write_bytes_atomic(target, &bytes)
}

pub fn read_json_optional<T: DeserializeOwned>(path: &Path) -> CoreResult<Option<T>> {
    if !path.exists() {
        return Ok(None);
    }
    let bytes = fs::read(path)?;
    let parsed = serde_json::from_slice(&bytes).map_err(|err| {
        CoreError::storage(format!("failed to parse JSON at {}: {err}", path.display()))
    })?;
    Ok(Some(parsed))
}

/// Renames `from` to `to` with short exponential backoff to tolerate transient
/// NTFS sharing violations (e.g. antivirus scanners on Windows).
pub fn rename_with_retry(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut delay_ms = 20u64;
    for attempt in 0..8 {
        match replace_file(from, to) {
            Ok(()) => return Ok(()),
            Err(err) if attempt < 7 => {
                let _ = err;
                std::thread::sleep(Duration::from_millis(delay_ms));
                delay_ms = (delay_ms * 2).min(500);
            }
            Err(err) => return Err(err),
        }
    }
    unreachable!()
}

fn replace_file(from: &Path, to: &Path) -> std::io::Result<()> {
    match fs::rename(from, to) {
        Ok(()) => Ok(()),
        Err(err) => {
            #[cfg(windows)]
            {
                if to.exists() {
                    let _ = fs::remove_file(to);
                    return fs::rename(from, to);
                }
            }
            Err(err)
        }
    }
}
