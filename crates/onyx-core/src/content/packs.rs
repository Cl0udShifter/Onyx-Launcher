use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;

use base64::Engine;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use specta::Type;

use crate::content::{ContentKind, ContentService};
use crate::error::{CoreError, CoreResult};
use crate::instance::assets::{dir_size_bytes, validate_single_segment};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LocalPackItem {
    pub instance_id: String,
    pub kind: ContentKind,
    pub file_name: String,
    pub name: String,
    pub description: Option<String>,
    pub pack_format: Option<i32>,
    pub icon_base64: Option<String>,
    #[specta(type = f64)]
    pub size_bytes: u64,
    pub is_directory: bool,
    pub enabled: bool,
    pub project_id: Option<String>,
    pub version_id: Option<String>,
    pub version: Option<String>,
    pub modified_at_utc: String,
}

impl ContentService {
    pub fn list_local_packs(
        &self,
        instance_id: &str,
        kind: ContentKind,
    ) -> CoreResult<Vec<LocalPackItem>> {
        if kind == ContentKind::Mod {
            return Err(CoreError::validation(
                Some("kind".to_string()),
                "use content_list_installed_mods for mods",
            ));
        }
        let _ = self.instances.get(instance_id)?;
        let dir = self.paths.instance_game_root(instance_id).join(kind.subdir());
        if !dir.is_dir() {
            return Ok(Vec::new());
        }

        let indexed = self.db.list_content(instance_id, kind.as_db_str())?;
        let mut by_file: HashMap<String, crate::storage::ContentIndexRecord> = HashMap::new();
        for rec in indexed {
            by_file.insert(rec.filename.to_ascii_lowercase(), rec);
        }

        let mut items = Vec::new();
        for entry in std::fs::read_dir(&dir)?.flatten() {
            let path = entry.path();
            let Some(raw_name) = entry.file_name().to_str().map(str::to_string) else {
                continue;
            };
            if raw_name.starts_with('.') || raw_name.ends_with(".onyx.tmp") {
                continue;
            }
            let is_dir = path.is_dir();
            let lower = raw_name.to_ascii_lowercase();
            let (base_name, enabled) = if lower.ends_with(".disabled") {
                (&raw_name[..raw_name.len() - ".disabled".len()], false)
            } else if is_dir || lower.ends_with(".zip") {
                (raw_name.as_str(), true)
            } else {
                continue;
            };

            if !is_dir && !base_name.to_ascii_lowercase().ends_with(".zip") {
                continue;
            }

            let meta = entry.metadata()?;
            let size_bytes = if is_dir {
                dir_size_bytes(&path)
            } else {
                meta.len()
            };
            let modified_at_utc = meta
                .modified()
                .map(|t| {
                    let dt: DateTime<Utc> = t.into();
                    dt.to_rfc3339()
                })
                .unwrap_or_else(|_| Utc::now().to_rfc3339());

            let (description, pack_format, icon_base64) = if kind == ContentKind::Resourcepack {
                inspect_resourcepack_meta(&path, is_dir)
            } else {
                (None, None, None)
            };

            let rec = by_file.get(&base_name.to_ascii_lowercase());
            let display_name = rec
                .map(|r| r.name.clone())
                .unwrap_or_else(|| strip_zip_ext(base_name));

            items.push(LocalPackItem {
                instance_id: instance_id.to_string(),
                kind,
                file_name: base_name.to_string(),
                name: display_name,
                description,
                pack_format,
                icon_base64,
                size_bytes,
                is_directory: is_dir,
                enabled,
                project_id: rec.and_then(|r| r.project_id.clone()),
                version_id: rec.and_then(|r| r.version_id.clone()),
                version: rec.and_then(|r| r.version.clone()),
                modified_at_utc,
            });
        }

        items.sort_by_key(|a| a.name.to_lowercase());
        Ok(items)
    }

    pub fn toggle_local_pack(
        &self,
        instance_id: &str,
        kind: ContentKind,
        file_name: &str,
        enabled: bool,
    ) -> CoreResult<LocalPackItem> {
        if kind == ContentKind::Mod {
            return Err(CoreError::validation(
                Some("kind".to_string()),
                "use content_toggle_mod for mods",
            ));
        }
        let _ = self.instances.get(instance_id)?;
        let safe = validate_single_segment(file_name, "fileName")?;
        let base = safe
            .strip_suffix(".disabled")
            .unwrap_or(&safe)
            .to_string();
        let dir = self.paths.instance_game_root(instance_id).join(kind.subdir());
        let enabled_path = dir.join(&base);
        let disabled_path = dir.join(format!("{base}.disabled"));

        if enabled {
            if disabled_path.exists() {
                crate::storage::atomic::rename_with_retry(&disabled_path, &enabled_path)?;
            } else if !enabled_path.exists() {
                return Err(CoreError::not_found(kind.as_db_str(), base));
            }
        } else if enabled_path.exists() {
            crate::storage::atomic::rename_with_retry(&enabled_path, &disabled_path)?;
        } else if !disabled_path.exists() {
            return Err(CoreError::not_found(kind.as_db_str(), base));
        }

        // Keep SQLite content_index in sync if this pack came from Modrinth.
        if let Ok(records) = self.db.list_content(instance_id, kind.as_db_str())
            && let Some(mut rec) = records
                .into_iter()
                .find(|r| r.filename.eq_ignore_ascii_case(&base))
        {
            rec.enabled = enabled;
            let _ = self.db.upsert_content(&rec);
        }

        self.list_local_packs(instance_id, kind)?
            .into_iter()
            .find(|p| p.file_name.eq_ignore_ascii_case(&base))
            .ok_or_else(|| CoreError::not_found(kind.as_db_str(), base))
    }

    pub fn remove_local_pack(
        &self,
        instance_id: &str,
        kind: ContentKind,
        file_name: &str,
        move_to_trash: bool,
    ) -> CoreResult<()> {
        if kind == ContentKind::Mod {
            return Err(CoreError::validation(
                Some("kind".to_string()),
                "use content_remove_mod for mods",
            ));
        }
        let _ = self.instances.get(instance_id)?;
        let safe = validate_single_segment(file_name, "fileName")?;
        let base = safe.strip_suffix(".disabled").unwrap_or(&safe);
        let dir = self.paths.instance_game_root(instance_id).join(kind.subdir());
        let enabled_path = dir.join(base);
        let disabled_path = dir.join(format!("{base}.disabled"));

        let target = if enabled_path.exists() {
            enabled_path
        } else if disabled_path.exists() {
            disabled_path
        } else {
            return Err(CoreError::not_found(kind.as_db_str(), base));
        };

        if move_to_trash {
            trash::delete(&target).map_err(|err| {
                CoreError::storage(format!("failed to move pack to recycle bin: {err}"))
            })?;
        } else if target.is_dir() {
            std::fs::remove_dir_all(&target)?;
        } else {
            std::fs::remove_file(&target)?;
        }

        if let Ok(records) = self.db.list_content(instance_id, kind.as_db_str()) {
            for rec in records {
                if rec.filename.eq_ignore_ascii_case(base) {
                    let _ = self.db.delete_content(instance_id, &rec.id);
                }
            }
        }

        Ok(())
    }

    pub fn import_local_pack(
        &self,
        instance_id: &str,
        kind: ContentKind,
        source_path: &Path,
    ) -> CoreResult<LocalPackItem> {
        if kind == ContentKind::Mod {
            return Err(CoreError::validation(
                Some("kind".to_string()),
                "import_local_pack supports resourcepack and shader",
            ));
        }
        let _ = self.instances.get(instance_id)?;
        if !source_path.is_file() {
            return Err(CoreError::not_found(
                "file",
                source_path.to_string_lossy().into_owned(),
            ));
        }
        let raw_name = source_path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| CoreError::validation(Some("sourcePath".to_string()), "invalid filename"))?;
        let safe = validate_single_segment(raw_name, "sourcePath")?;
        if !safe.to_ascii_lowercase().ends_with(".zip") {
            return Err(CoreError::validation(
                Some("sourcePath".to_string()),
                "pack file must be a .zip archive",
            ));
        }
        let dir = self.paths.instance_game_root(instance_id).join(kind.subdir());
        std::fs::create_dir_all(&dir)?;
        let dst = dir.join(&safe);
        std::fs::copy(source_path, &dst)?;

        self.list_local_packs(instance_id, kind)?
            .into_iter()
            .find(|p| p.file_name.eq_ignore_ascii_case(&safe))
            .ok_or_else(|| CoreError::not_found(kind.as_db_str(), safe))
    }

    pub fn open_content_folder(&self, instance_id: &str, kind: ContentKind) -> CoreResult<()> {
        let _ = self.instances.get(instance_id)?;
        let dir = self.paths.instance_game_root(instance_id).join(kind.subdir());
        std::fs::create_dir_all(&dir)?;
        #[cfg(windows)]
        {
            std::process::Command::new("explorer")
                .arg(&dir)
                .spawn()
                .map_err(|err| CoreError::storage(format!("failed to open Explorer: {err}")))?;
        }
        Ok(())
    }
}

fn strip_zip_ext(name: &str) -> String {
    if name.to_ascii_lowercase().ends_with(".zip") {
        name[..name.len() - 4].to_string()
    } else {
        name.to_string()
    }
}

fn inspect_resourcepack_meta(path: &Path, is_dir: bool) -> (Option<String>, Option<i32>, Option<String>) {
    let (mcmeta_bytes, icon_bytes) = if is_dir {
        (
            std::fs::read(path.join("pack.mcmeta")).ok(),
            std::fs::read(path.join("pack.png")).ok(),
        )
    } else {
        let Ok(file) = File::open(path) else {
            return (None, None, None);
        };
        let Ok(mut archive) = zip::ZipArchive::new(file) else {
            return (None, None, None);
        };
        let mcmeta = archive.by_name("pack.mcmeta").ok().and_then(|f| {
            let mut buf = Vec::new();
            f.take(64 * 1024).read_to_end(&mut buf).ok()?;
            Some(buf)
        });
        let icon = archive.by_name("pack.png").ok().and_then(|f| {
            let mut buf = Vec::new();
            f.take(256 * 1024).read_to_end(&mut buf).ok()?;
            Some(buf)
        });
        (mcmeta, icon)
    };

    let (description, pack_format) = mcmeta_bytes
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .map(|val| {
            let pack = val.get("pack");
            let fmt = pack
                .and_then(|p| p.get("pack_format"))
                .and_then(|v| v.as_i64())
                .map(|n| n as i32);
            let desc = pack.and_then(|p| p.get("description")).and_then(extract_mc_text);
            (desc, fmt)
        })
        .unwrap_or((None, None));

    let icon_base64 = icon_bytes
        .filter(|b| !b.is_empty())
        .map(|b| base64::engine::general_purpose::STANDARD.encode(b));

    (description, pack_format, icon_base64)
}

fn extract_mc_text(v: &serde_json::Value) -> Option<String> {
    if let Some(s) = v.as_str() {
        return Some(strip_mc_formatting(s));
    }
    if let Some(obj) = v.as_object() {
        let mut out = String::new();
        if let Some(t) = obj.get("text").and_then(|x| x.as_str()) {
            out.push_str(t);
        }
        if let Some(extra) = obj.get("extra").and_then(|x| x.as_array()) {
            for item in extra {
                if let Some(part) = extract_mc_text(item) {
                    out.push_str(&part);
                }
            }
        }
        let cleaned = strip_mc_formatting(&out);
        if !cleaned.is_empty() {
            return Some(cleaned);
        }
    }
    None
}

fn strip_mc_formatting(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '§' {
            let _ = chars.next();
            continue;
        }
        out.push(c);
    }
    out.trim().to_string()
}
