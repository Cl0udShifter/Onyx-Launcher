use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::error::{CoreError, CoreResult};

pub const TEMP_SUFFIX: &str = ".onyx.tmp";

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

pub fn temp_path_for(target: &Path) -> PathBuf {
    let mut os = target.as_os_str().to_os_string();
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let suffix = format!(".{}.{seq}{TEMP_SUFFIX}", std::process::id());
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
    if let Some(parent) = to.parent() {
        let _ = fs::create_dir_all(parent);
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Barrier};
    use tempfile::TempDir;

    #[test]
    fn temp_path_for_is_unique_per_call_and_keeps_suffix() {
        let target = PathBuf::from("mods/voxy-0.2.20-beta.jar");
        let a = temp_path_for(&target);
        let b = temp_path_for(&target);
        assert_ne!(a, b);
        assert!(a.to_string_lossy().ends_with(TEMP_SUFFIX));
        assert!(b.to_string_lossy().ends_with(TEMP_SUFFIX));
    }

    #[test]
    fn concurrent_atomic_writes_to_same_target_do_not_collide() {
        let tmp = TempDir::new().expect("tempdir");
        let target = tmp.path().join("mods").join("voxy-0.2.20-beta.jar");
        let threads = 8usize;
        let barrier = Arc::new(Barrier::new(threads));

        let handles: Vec<_> = (0..threads)
            .map(|i| {
                let target = target.clone();
                let barrier = barrier.clone();
                std::thread::spawn(move || {
                    barrier.wait();
                    for round in 0..5 {
                        let payload = format!("payload-{i}-{round}").repeat(256);
                        write_bytes_atomic(&target, payload.as_bytes())
                            .expect("concurrent atomic write must succeed without os error 2");
                    }
                })
            })
            .collect();

        for h in handles {
            h.join().expect("thread panicked");
        }
        assert!(target.is_file());
    }
}
