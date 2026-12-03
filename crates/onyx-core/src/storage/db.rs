use std::path::Path;
use std::sync::{Arc, Mutex};

use rusqlite::{Connection, OptionalExtension, params};

use crate::error::{CoreError, CoreResult};

#[derive(Debug, Clone)]
pub struct HttpCacheEntry {
    pub url: String,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub sha256: Option<String>,
    pub path: String,
    pub expires_at: Option<i64>,
    pub eternal: bool,
}

#[derive(Debug, Clone)]
pub struct ContentIndexRecord {
    pub id: String,
    pub instance_id: String,
    pub kind: String,
    pub provider: String,
    pub project_id: Option<String>,
    pub version_id: Option<String>,
    pub name: String,
    pub version: Option<String>,
    pub filename: String,
    pub sha512: String,
    pub enabled: bool,
    pub installed_at: String,
}

#[derive(Debug, Clone)]
pub struct PlaytimeSessionRecord {
    pub id: String,
    pub instance_id: String,
    pub started_at: i64,
    pub ended_at: i64,
    pub duration_secs: i64,
}

#[derive(Clone)]
pub struct Database {
    conn: Arc<Mutex<Connection>>,
}

#[derive(Debug, Clone, Copy)]
pub struct CloneMetadataFilter {
    pub mods: bool,
    pub resourcepacks: bool,
    pub shaderpacks: bool,
    pub datapacks: bool,
    pub saves: bool,
}

impl Database {
    pub fn open(path: &Path) -> CoreResult<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            PRAGMA foreign_keys = ON;
            PRAGMA busy_timeout = 5000;

            CREATE TABLE IF NOT EXISTS http_cache (
                url TEXT PRIMARY KEY,
                etag TEXT,
                last_modified TEXT,
                sha256 TEXT,
                path TEXT NOT NULL,
                expires_at INTEGER,
                eternal INTEGER NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS content_index (
                id TEXT PRIMARY KEY,
                instance_id TEXT NOT NULL,
                kind TEXT NOT NULL,
                provider TEXT NOT NULL,
                project_id TEXT,
                version_id TEXT,
                name TEXT NOT NULL,
                version TEXT,
                filename TEXT NOT NULL,
                sha512 TEXT NOT NULL,
                enabled INTEGER NOT NULL DEFAULT 1,
                installed_at TEXT NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_content_instance
                ON content_index(instance_id, kind);

            CREATE TABLE IF NOT EXISTS playtime_sessions (
                id TEXT PRIMARY KEY,
                instance_id TEXT NOT NULL,
                started_at INTEGER NOT NULL,
                ended_at INTEGER NOT NULL,
                duration_secs INTEGER NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_playtime_instance
                ON playtime_sessions(instance_id);

            UPDATE content_index
                SET provider = 'modrinth'
                WHERE provider = 'local'
                  AND project_id IS NOT NULL
                  AND project_id != '';
            ",
        )?;

        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    fn lock(&self) -> CoreResult<std::sync::MutexGuard<'_, Connection>> {
        self.conn
            .lock()
            .map_err(|_| CoreError::storage("database mutex poisoned"))
    }

    pub fn get_http_cache(&self, url: &str) -> CoreResult<Option<HttpCacheEntry>> {
        let conn = self.lock()?;
        let row = conn
            .query_row(
                "SELECT url, etag, last_modified, sha256, path, expires_at, eternal
                 FROM http_cache WHERE url = ?1",
                params![url],
                |r| {
                    Ok(HttpCacheEntry {
                        url: r.get(0)?,
                        etag: r.get(1)?,
                        last_modified: r.get(2)?,
                        sha256: r.get(3)?,
                        path: r.get(4)?,
                        expires_at: r.get(5)?,
                        eternal: r.get::<_, i64>(6)? != 0,
                    })
                },
            )
            .optional()?;
        Ok(row)
    }

    pub fn upsert_http_cache(&self, entry: &HttpCacheEntry) -> CoreResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO http_cache (url, etag, last_modified, sha256, path, expires_at, eternal)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(url) DO UPDATE SET
                etag = excluded.etag,
                last_modified = excluded.last_modified,
                sha256 = excluded.sha256,
                path = excluded.path,
                expires_at = excluded.expires_at,
                eternal = excluded.eternal",
            params![
                entry.url,
                entry.etag,
                entry.last_modified,
                entry.sha256,
                entry.path,
                entry.expires_at,
                if entry.eternal { 1 } else { 0 },
            ],
        )?;
        Ok(())
    }

    pub fn http_cache_stats(&self) -> CoreResult<(u32, u32)> {
        let conn = self.lock()?;
        let now = chrono::Utc::now().timestamp();
        let total: i64 = conn.query_row("SELECT COUNT(*) FROM http_cache", [], |r| r.get(0))?;
        let expired: i64 = conn.query_row(
            "SELECT COUNT(*) FROM http_cache
             WHERE eternal = 0 AND expires_at IS NOT NULL AND expires_at < ?1",
            params![now],
            |r| r.get(0),
        )?;
        Ok((total.max(0) as u32, expired.max(0) as u32))
    }

    pub fn purge_expired_http_cache(&self) -> CoreResult<u32> {
        let conn = self.lock()?;
        let now = chrono::Utc::now().timestamp();
        let deleted = conn.execute(
            "DELETE FROM http_cache
             WHERE eternal = 0 AND expires_at IS NOT NULL AND expires_at < ?1",
            params![now],
        )?;
        let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE); VACUUM;");
        Ok(deleted as u32)
    }

    pub fn upsert_content(&self, rec: &ContentIndexRecord) -> CoreResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO content_index
                (id, instance_id, kind, provider, project_id, version_id, name, version, filename, sha512, enabled, installed_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
             ON CONFLICT(id) DO UPDATE SET
                provider = excluded.provider,
                project_id = excluded.project_id,
                version_id = excluded.version_id,
                name = excluded.name,
                version = excluded.version,
                filename = excluded.filename,
                sha512 = excluded.sha512,
                enabled = excluded.enabled,
                installed_at = excluded.installed_at",
            params![
                rec.id,
                rec.instance_id,
                rec.kind,
                rec.provider,
                rec.project_id,
                rec.version_id,
                rec.name,
                rec.version,
                rec.filename,
                rec.sha512,
                if rec.enabled { 1 } else { 0 },
                rec.installed_at,
            ],
        )?;
        Ok(())
    }

    pub fn list_content(&self, instance_id: &str, kind: &str) -> CoreResult<Vec<ContentIndexRecord>> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT id, instance_id, kind, provider, project_id, version_id, name, version, filename, sha512, enabled, installed_at
             FROM content_index
             WHERE instance_id = ?1 AND kind = ?2
             ORDER BY LOWER(name) ASC",
        )?;
        let rows = stmt
            .query_map(params![instance_id, kind], |r| {
                Ok(ContentIndexRecord {
                    id: r.get(0)?,
                    instance_id: r.get(1)?,
                    kind: r.get(2)?,
                    provider: r.get(3)?,
                    project_id: r.get(4)?,
                    version_id: r.get(5)?,
                    name: r.get(6)?,
                    version: r.get(7)?,
                    filename: r.get(8)?,
                    sha512: r.get(9)?,
                    enabled: r.get::<_, i64>(10)? != 0,
                    installed_at: r.get(11)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn get_content(&self, instance_id: &str, id: &str) -> CoreResult<Option<ContentIndexRecord>> {
        let conn = self.lock()?;
        let row = conn
            .query_row(
                "SELECT id, instance_id, kind, provider, project_id, version_id, name, version, filename, sha512, enabled, installed_at
                 FROM content_index
                 WHERE instance_id = ?1 AND id = ?2",
                params![instance_id, id],
                |r| {
                    Ok(ContentIndexRecord {
                        id: r.get(0)?,
                        instance_id: r.get(1)?,
                        kind: r.get(2)?,
                        provider: r.get(3)?,
                        project_id: r.get(4)?,
                        version_id: r.get(5)?,
                        name: r.get(6)?,
                        version: r.get(7)?,
                        filename: r.get(8)?,
                        sha512: r.get(9)?,
                        enabled: r.get::<_, i64>(10)? != 0,
                        installed_at: r.get(11)?,
                    })
                },
            )
            .optional()?;
        Ok(row)
    }

    pub fn delete_content(&self, instance_id: &str, id: &str) -> CoreResult<bool> {
        let conn = self.lock()?;
        let affected = conn.execute(
            "DELETE FROM content_index WHERE instance_id = ?1 AND id = ?2",
            params![instance_id, id],
        )?;
        Ok(affected > 0)
    }

    pub fn delete_content_for_instance(&self, instance_id: &str) -> CoreResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "DELETE FROM content_index WHERE instance_id = ?1",
            params![instance_id],
        )?;
        Ok(())
    }

    pub fn record_playtime(&self, rec: &PlaytimeSessionRecord) -> CoreResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO playtime_sessions (id, instance_id, started_at, ended_at, duration_secs)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                rec.id,
                rec.instance_id,
                rec.started_at,
                rec.ended_at,
                rec.duration_secs,
            ],
        )?;
        Ok(())
    }

    pub fn total_playtime_secs(&self, instance_id: &str) -> CoreResult<u64> {
        let conn = self.lock()?;
        let total: i64 = conn.query_row(
            "SELECT COALESCE(SUM(duration_secs), 0) FROM playtime_sessions WHERE instance_id = ?1",
            params![instance_id],
            |r| r.get(0),
        )?;
        Ok(total.max(0) as u64)
    }

    pub fn list_recent_playtime_sessions(
        &self,
        instance_id: &str,
        limit: usize,
    ) -> CoreResult<Vec<PlaytimeSessionRecord>> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT id, instance_id, started_at, ended_at, duration_secs
             FROM playtime_sessions
             WHERE instance_id = ?1
             ORDER BY ended_at DESC
             LIMIT ?2",
        )?;
        let rows = stmt
            .query_map(params![instance_id, limit as i64], |r| {
                Ok(PlaytimeSessionRecord {
                    id: r.get(0)?,
                    instance_id: r.get(1)?,
                    started_at: r.get(2)?,
                    ended_at: r.get(3)?,
                    duration_secs: r.get(4)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn delete_playtime_for_instance(&self, instance_id: &str) -> CoreResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "DELETE FROM playtime_sessions WHERE instance_id = ?1",
            params![instance_id],
        )?;
        Ok(())
    }

    pub fn clone_instance_metadata(
        &self,
        source_instance_id: &str,
        target_instance_id: &str,
        filter: CloneMetadataFilter,
    ) -> CoreResult<()> {
        let conn = self.lock()?;

        // 1. Copy matching content_index rows with fresh ULIDs
        let mut content_rows: Vec<ContentIndexRecord> = Vec::new();
        {
            let mut stmt = conn.prepare(
                "SELECT id, instance_id, kind, provider, project_id, version_id, name, version, filename, sha512, enabled, installed_at
                 FROM content_index
                 WHERE instance_id = ?1",
            )?;
            let iter = stmt.query_map(params![source_instance_id], |r| {
                Ok(ContentIndexRecord {
                    id: r.get(0)?,
                    instance_id: r.get(1)?,
                    kind: r.get(2)?,
                    provider: r.get(3)?,
                    project_id: r.get(4)?,
                    version_id: r.get(5)?,
                    name: r.get(6)?,
                    version: r.get(7)?,
                    filename: r.get(8)?,
                    sha512: r.get(9)?,
                    enabled: r.get::<_, i64>(10)? != 0,
                    installed_at: r.get(11)?,
                })
            })?;
            for row in iter {
                let rec = row?;
                let include = match rec.kind.as_str() {
                    "mod" => filter.mods,
                    "resourcepack" => filter.resourcepacks,
                    "shader" => filter.shaderpacks,
                    "datapack:global" => filter.datapacks,
                    k if k.starts_with("datapack:world:") => filter.saves,
                    _ => false,
                };
                if include {
                    content_rows.push(rec);
                }
            }
        }
        for rec in content_rows {
            let new_id = ulid::Ulid::new().to_string();
            conn.execute(
                "INSERT INTO content_index (id, instance_id, kind, provider, project_id, version_id, name, version, filename, sha512, enabled, installed_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                params![
                    new_id,
                    target_instance_id,
                    rec.kind,
                    rec.provider,
                    rec.project_id,
                    rec.version_id,
                    rec.name,
                    rec.version,
                    rec.filename,
                    rec.sha512,
                    i64::from(rec.enabled),
                    rec.installed_at,
                ],
            )?;
        }

        // 2. Copy playtime_sessions rows with fresh ULIDs
        let mut sessions: Vec<PlaytimeSessionRecord> = Vec::new();
        {
            let mut stmt = conn.prepare(
                "SELECT id, instance_id, started_at, ended_at, duration_secs
                 FROM playtime_sessions
                 WHERE instance_id = ?1",
            )?;
            let iter = stmt.query_map(params![source_instance_id], |r| {
                Ok(PlaytimeSessionRecord {
                    id: r.get(0)?,
                    instance_id: r.get(1)?,
                    started_at: r.get(2)?,
                    ended_at: r.get(3)?,
                    duration_secs: r.get(4)?,
                })
            })?;
            for row in iter {
                sessions.push(row?);
            }
        }
        for s in sessions {
            let new_id = ulid::Ulid::new().to_string();
            conn.execute(
                "INSERT INTO playtime_sessions (id, instance_id, started_at, ended_at, duration_secs)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    new_id,
                    target_instance_id,
                    s.started_at,
                    s.ended_at,
                    s.duration_secs,
                ],
            )?;
        }

        Ok(())
    }
}
