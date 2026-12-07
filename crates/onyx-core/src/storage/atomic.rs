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

/// Recursively clears the read-only attribute on a file or directory tree (without following
/// symlinks) so Windows delete / Recycle Bin operations do not fail with `ACCESS_DENIED`.
#[allow(clippy::permissions_set_readonly_false)]
pub fn clear_readonly_recursive(path: &Path) {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return;
    };
    if meta.file_type().is_symlink() {
        return;
    }
    let mut perms = meta.permissions();
    if perms.readonly() {
        perms.set_readonly(false);
        let _ = fs::set_permissions(path, perms);
    }
    if meta.is_dir()
        && let Ok(entries) = fs::read_dir(path)
    {
        for entry in entries.flatten() {
            clear_readonly_recursive(&entry.path());
        }
    }
}

/// Removes a file or directory tree with short exponential backoff to tolerate transient
/// NTFS sharing violations (e.g. antivirus or indexer handles on Windows).
pub fn remove_path_with_retry(path: &Path) -> std::io::Result<()> {
    if !path.exists() {
        return Ok(());
    }
    clear_readonly_recursive(path);
    let mut delay_ms = 50u64;
    for attempt in 0..6 {
        let res = if path.is_dir() {
            fs::remove_dir_all(path)
        } else {
            fs::remove_file(path)
        };
        match res {
            Ok(()) => return Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(err) if attempt < 5 => {
                let _ = err;
                clear_readonly_recursive(path);
                std::thread::sleep(Duration::from_millis(delay_ms));
                delay_ms = (delay_ms * 2).min(500);
            }
            Err(err) => return Err(err),
        }
    }
    unreachable!()
}

/// Deletes a file or directory safely on Windows and Unix:
/// - Clears read-only attributes recursively first.
/// - When `move_to_trash` is `true`, retries `trash::delete` with short backoff to survive
///   transient shell/AV locks, and falls back to `remove_path_with_retry` if the OS Recycle Bin
///   (`IFileOperation`) rejects the path (e.g. `0x80270021` access denied, size/path limits, or
///   disabled Recycle Bin).
pub fn delete_path_safely(path: &Path, move_to_trash: bool) -> CoreResult<()> {
    if !path.exists() {
        return Ok(());
    }
    clear_readonly_recursive(path);

    if move_to_trash {
        let mut last_trash_err = None;
        let mut delay_ms = 80u64;
        for attempt in 0..4 {
            match trash::delete(path) {
                Ok(()) => return Ok(()),
                Err(err) => {
                    last_trash_err = Some(err);
                    if !path.exists() {
                        return Ok(());
                    }
                    if attempt < 3 {
                        clear_readonly_recursive(path);
                        std::thread::sleep(Duration::from_millis(delay_ms));
                        delay_ms = (delay_ms * 2).min(500);
                    }
                }
            }
        }

        // Windows IFileOperation can refuse directories (0x80270021, 0x80270030, etc.) even when
        // direct removal succeeds. Fall back to direct removal with retry before failing.
        if let Err(rm_err) = remove_path_with_retry(path) {
            let trash_msg = last_trash_err
                .map(|e| e.to_string())
                .unwrap_or_else(|| "unknown trash error".to_string());
            return Err(CoreError::storage(format!(
                "failed to move '{}' to recycle bin ({trash_msg}) and direct removal also failed: {rm_err}",
                path.display()
            )));
        }
        return Ok(());
    }

    remove_path_with_retry(path).map_err(|err| {
        CoreError::storage(format!("failed to remove '{}': {err}", path.display()))
    })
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

    #[test]
    fn delete_path_safely_removes_directory_with_readonly_nested_files() {
        let tmp = TempDir::new().expect("tempdir");
        let dir = tmp.path().join("inst-readonly");
        let nested = dir.join("minecraft").join("config");
        fs::create_dir_all(&nested).unwrap();
        let ro_file = nested.join("locked.toml");
        fs::write(&ro_file, b"readonly=true").unwrap();

        let mut perms = fs::metadata(&ro_file).unwrap().permissions();
        perms.set_readonly(true);
        fs::set_permissions(&ro_file, perms).unwrap();

        delete_path_safely(&dir, false).expect("delete_path_safely must clear readonly and delete");
        assert!(!dir.exists());
    }
}
