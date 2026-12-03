use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use specta::Type;

use crate::OnyxCore;
use crate::error::{CoreError, CoreResult};
use crate::java::{JavaSource, inspect_release_file};
use crate::storage::GlobalSettings;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum StorageCategoryKind {
    Instances,
    Libraries,
    Assets,
    Java,
    Backups,
    Updates,
    Skins,
    Meta,
    Database,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct StorageCategoryUsage {
    pub kind: StorageCategoryKind,
    pub label: String,
    pub path: String,
    #[specta(type = f64)]
    pub size_bytes: u64,
    pub files_count: u32,
    #[specta(type = f64)]
    pub cleanable_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct UnusedJavaRuntime {
    pub major: u32,
    pub folder_name: String,
    pub path: String,
    #[specta(type = f64)]
    pub size_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct StorageUsageReport {
    pub data_dir: String,
    #[specta(type = f64)]
    pub total_size_bytes: u64,
    pub categories: Vec<StorageCategoryUsage>,
    pub http_cache_total_entries: u32,
    pub http_cache_expired_entries: u32,
    pub unused_java_runtimes: Vec<UnusedJavaRuntime>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum StorageCleanupTarget {
    Updates,
    HttpCache,
    SkinOnlineCache,
    UnusedJava,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct StorageCleanupResult {
    pub target: StorageCleanupTarget,
    pub removed_items: u32,
    #[specta(type = f64)]
    pub freed_bytes: u64,
}

fn dir_stats(dir: &Path) -> (u64, u32) {
    if !dir.exists() {
        return (0, 0);
    }
    if dir.is_file() {
        let len = std::fs::metadata(dir).map(|m| m.len()).unwrap_or(0);
        return (len, 1);
    }
    let mut total_bytes = 0u64;
    let mut files_count = 0u32;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(cur) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&cur) else {
            continue;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_dir() {
                stack.push(p);
            } else if let Ok(meta) = entry.metadata() {
                total_bytes = total_bytes.saturating_add(meta.len());
                files_count = files_count.saturating_add(1);
            }
        }
    }
    (total_bytes, files_count)
}

fn db_total_size(db_path: &Path) -> (u64, u32) {
    let mut total = 0u64;
    let mut count = 0u32;
    let candidates = [
        db_path.to_path_buf(),
        PathBuf::from(format!("{}-wal", db_path.display())),
        PathBuf::from(format!("{}-shm", db_path.display())),
    ];
    for p in candidates {
        if let Ok(meta) = std::fs::metadata(&p) {
            total = total.saturating_add(meta.len());
            count = count.saturating_add(1);
        }
    }
    (total, count)
}

fn required_java_major_for_mc(mc_version: &str) -> u32 {
    let v = mc_version.trim();
    let parts: Vec<&str> = v.split('.').collect();
    if parts.len() >= 2
        && let (Ok(major), Ok(minor)) = (parts[0].parse::<u32>(), parts[1].parse::<u32>())
    {
        if major > 1 {
            return 21;
        }
        if minor >= 21 {
            return 21;
        }
        if minor == 20 {
            let patch = parts
                .get(2)
                .and_then(|p| p.parse::<u32>().ok())
                .unwrap_or(0);
            return if patch >= 5 { 21 } else { 17 };
        }
        if minor >= 18 {
            return 17;
        }
        if minor == 17 {
            return 17;
        }
        return 8;
    }
    21
}

fn infer_managed_java_major(runtime_dir: &Path) -> Option<u32> {
    // Try release file first
    for bin_name in ["javaw.exe", "java.exe", "java"] {
        let candidate = runtime_dir.join("bin").join(bin_name);
        if let Some(info) = inspect_release_file(&candidate, JavaSource::Managed) {
            return Some(info.major);
        }
    }
    // Check nested single-folder JDK layout (e.g., <dir>/jdk-21.0.5+11/bin/javaw.exe)
    if let Ok(rd) = std::fs::read_dir(runtime_dir) {
        for entry in rd.flatten() {
            let sub = entry.path();
            if sub.is_dir() {
                for bin_name in ["javaw.exe", "java.exe", "java"] {
                    let candidate = sub.join("bin").join(bin_name);
                    if let Some(info) = inspect_release_file(&candidate, JavaSource::Managed) {
                        return Some(info.major);
                    }
                }
            }
        }
    }
    // Fallback: parse digits from folder name (e.g., "temurin-21", "java-17", "jre-8")
    let name = runtime_dir.file_name()?.to_str()?;
    for tok in name.split(|c: char| !c.is_ascii_digit()) {
        if let Ok(n) = tok.parse::<u32>()
            && matches!(n, 8 | 11 | 16 | 17 | 21 | 22 | 23 | 24 | 25)
        {
            return Some(n);
        }
    }
    None
}

fn normalize_path_lower(p: &Path) -> String {
    p.to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}

fn detect_unused_managed_java(
    core: &OnyxCore,
    settings: &GlobalSettings,
) -> Vec<UnusedJavaRuntime> {
    let java_root = core.paths.java_dir();
    if !java_root.is_dir() {
        return Vec::new();
    }

    let mut needed_majors: HashSet<u32> = HashSet::new();
    let mut referenced_paths: Vec<String> = Vec::new();

    if let Some(p) = settings.java.default_path.as_deref()
        && !p.trim().is_empty()
    {
        referenced_paths.push(normalize_path_lower(Path::new(p)));
    }
    for (&major, path) in &settings.java.pinned_by_major {
        needed_majors.insert(major);
        if !path.trim().is_empty() {
            referenced_paths.push(normalize_path_lower(Path::new(path)));
        }
    }

    if let Ok(summaries) = core.instances.list() {
        for summary in summaries {
            needed_majors.insert(required_java_major_for_mc(&summary.minecraft_version));
            if let Ok(manifest) = core.instances.get(&summary.id)
                && let Some(jp) = manifest.overrides.java_path.as_deref()
                && !jp.trim().is_empty()
            {
                referenced_paths.push(normalize_path_lower(Path::new(jp)));
            }
        }
    }

    let mut unused = Vec::new();
    let Ok(rd) = std::fs::read_dir(&java_root) else {
        return unused;
    };
    for entry in rd.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let Some(folder_name) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        if folder_name.starts_with('.') {
            continue;
        }
        let dir_norm = normalize_path_lower(&dir);
        let directly_referenced = referenced_paths
            .iter()
            .any(|ref_p| ref_p == &dir_norm || ref_p.starts_with(&format!("{dir_norm}\\")));
        if directly_referenced {
            continue;
        }
        let major = infer_managed_java_major(&dir).unwrap_or(0);
        if major != 0 && needed_majors.contains(&major) {
            continue;
        }
        let (size_bytes, _) = dir_stats(&dir);
        unused.push(UnusedJavaRuntime {
            major,
            folder_name,
            path: dir.to_string_lossy().into_owned(),
            size_bytes,
        });
    }

    unused.sort_by_key(|a| std::cmp::Reverse(a.size_bytes));
    unused
}

impl OnyxCore {
    pub fn storage_get_usage(&self) -> CoreResult<StorageUsageReport> {
        let settings = self.get_settings().unwrap_or_default();
        let (http_cache_total_entries, http_cache_expired_entries) =
            self.db.http_cache_stats().unwrap_or((0, 0));
        let unused_java_runtimes = detect_unused_managed_java(self, &settings);
        let unused_java_bytes: u64 = unused_java_runtimes.iter().map(|r| r.size_bytes).sum();

        let (instances_bytes, instances_files) = dir_stats(&self.paths.instances_dir());
        let (libraries_bytes, libraries_files) = dir_stats(&self.paths.libraries_dir());
        let (assets_bytes, assets_files) = dir_stats(&self.paths.assets_dir());
        let (java_bytes, java_files) = dir_stats(&self.paths.java_dir());
        let (backups_bytes, backups_files) = dir_stats(&self.paths.backups_dir());
        let (updates_bytes, updates_files) = dir_stats(&self.paths.updates_dir());
        let (skins_bytes, skins_files) = dir_stats(&self.paths.skins_dir());
        let (skins_online_bytes, _) = dir_stats(&self.paths.skins_dir().join("online-cache"));
        let (meta_bytes, meta_files) = dir_stats(&self.paths.meta_dir());
        let (db_bytes, db_files) = db_total_size(&self.paths.database_file());

        let mut categories = vec![
            StorageCategoryUsage {
                kind: StorageCategoryKind::Instances,
                label: "Instancias".to_string(),
                path: self.paths.instances_dir().to_string_lossy().into_owned(),
                size_bytes: instances_bytes,
                files_count: instances_files,
                cleanable_bytes: 0,
            },
            StorageCategoryUsage {
                kind: StorageCategoryKind::Libraries,
                label: "Bibliotecas".to_string(),
                path: self.paths.libraries_dir().to_string_lossy().into_owned(),
                size_bytes: libraries_bytes,
                files_count: libraries_files,
                cleanable_bytes: 0,
            },
            StorageCategoryUsage {
                kind: StorageCategoryKind::Assets,
                label: "Assets do Minecraft".to_string(),
                path: self.paths.assets_dir().to_string_lossy().into_owned(),
                size_bytes: assets_bytes,
                files_count: assets_files,
                cleanable_bytes: 0,
            },
            StorageCategoryUsage {
                kind: StorageCategoryKind::Java,
                label: "Runtimes Java".to_string(),
                path: self.paths.java_dir().to_string_lossy().into_owned(),
                size_bytes: java_bytes,
                files_count: java_files,
                cleanable_bytes: unused_java_bytes,
            },
            StorageCategoryUsage {
                kind: StorageCategoryKind::Backups,
                label: "Snapshots e Backups".to_string(),
                path: self.paths.backups_dir().to_string_lossy().into_owned(),
                size_bytes: backups_bytes,
                files_count: backups_files,
                cleanable_bytes: 0,
            },
            StorageCategoryUsage {
                kind: StorageCategoryKind::Updates,
                label: "Instaladores de Update".to_string(),
                path: self.paths.updates_dir().to_string_lossy().into_owned(),
                size_bytes: updates_bytes,
                files_count: updates_files,
                cleanable_bytes: updates_bytes,
            },
            StorageCategoryUsage {
                kind: StorageCategoryKind::Skins,
                label: "Skins e Cache Online".to_string(),
                path: self.paths.skins_dir().to_string_lossy().into_owned(),
                size_bytes: skins_bytes,
                files_count: skins_files,
                cleanable_bytes: skins_online_bytes,
            },
            StorageCategoryUsage {
                kind: StorageCategoryKind::Meta,
                label: "Metadados de Versoes".to_string(),
                path: self.paths.meta_dir().to_string_lossy().into_owned(),
                size_bytes: meta_bytes,
                files_count: meta_files,
                cleanable_bytes: 0,
            },
            StorageCategoryUsage {
                kind: StorageCategoryKind::Database,
                label: "Banco SQLite / Cache HTTP".to_string(),
                path: self.paths.database_file().to_string_lossy().into_owned(),
                size_bytes: db_bytes,
                files_count: db_files,
                cleanable_bytes: 0,
            },
        ];

        categories.sort_by_key(|a| std::cmp::Reverse(a.size_bytes));
        let total_size_bytes: u64 = categories.iter().map(|c| c.size_bytes).sum();

        Ok(StorageUsageReport {
            data_dir: self.paths.root().to_string_lossy().into_owned(),
            total_size_bytes,
            categories,
            http_cache_total_entries,
            http_cache_expired_entries,
            unused_java_runtimes,
        })
    }

    pub fn storage_cleanup(&self, target: StorageCleanupTarget) -> CoreResult<StorageCleanupResult> {
        match target {
            StorageCleanupTarget::Updates => {
                let dir = self.paths.updates_dir();
                let (removed_items, freed_bytes) = clear_directory_contents(&dir);
                Ok(StorageCleanupResult {
                    target,
                    removed_items,
                    freed_bytes,
                })
            }
            StorageCleanupTarget::HttpCache => {
                let (before_bytes, _) = db_total_size(&self.paths.database_file());
                let removed_items = self.db.purge_expired_http_cache()?;
                let (after_bytes, _) = db_total_size(&self.paths.database_file());
                Ok(StorageCleanupResult {
                    target,
                    removed_items,
                    freed_bytes: before_bytes.saturating_sub(after_bytes),
                })
            }
            StorageCleanupTarget::SkinOnlineCache => {
                let dir = self.paths.skins_dir().join("online-cache");
                let (removed_items, freed_bytes) = clear_directory_contents(&dir);
                Ok(StorageCleanupResult {
                    target,
                    removed_items,
                    freed_bytes,
                })
            }
            StorageCleanupTarget::UnusedJava => {
                if self.instances.has_running_instance() {
                    return Err(CoreError::Conflict {
                        message: "cannot remove managed Java runtimes while an instance is running"
                            .to_string(),
                    });
                }
                let settings = self.get_settings().unwrap_or_default();
                let unused = detect_unused_managed_java(self, &settings);
                let mut removed_items = 0u32;
                let mut freed_bytes = 0u64;
                for rt in unused {
                    let p = PathBuf::from(&rt.path);
                    if p.is_dir() && std::fs::remove_dir_all(&p).is_ok() {
                        removed_items = removed_items.saturating_add(1);
                        freed_bytes = freed_bytes.saturating_add(rt.size_bytes);
                    }
                }
                Ok(StorageCleanupResult {
                    target,
                    removed_items,
                    freed_bytes,
                })
            }
        }
    }
}

fn clear_directory_contents(dir: &Path) -> (u32, u64) {
    if !dir.is_dir() {
        return (0, 0);
    }
    let mut removed = 0u32;
    let mut freed = 0u64;
    let Ok(rd) = std::fs::read_dir(dir) else {
        return (0, 0);
    };
    for entry in rd.flatten() {
        let p = entry.path();
        let (bytes, files) = dir_stats(&p);
        let ok = if p.is_dir() {
            std::fs::remove_dir_all(&p).is_ok()
        } else {
            std::fs::remove_file(&p).is_ok()
        };
        if ok {
            removed = removed.saturating_add(files.max(1));
            freed = freed.saturating_add(bytes);
        }
    }
    (removed, freed)
}
