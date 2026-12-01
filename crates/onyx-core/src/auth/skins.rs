use std::io::Cursor;
use std::path::{Path, PathBuf};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64_STD;
use chrono::Utc;
use reqwest::StatusCode;
use reqwest::multipart::{Form, Part};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use specta::Type;
use tokio_util::sync::CancellationToken;
use ulid::Ulid;
use url::Url;

use crate::auth::{Account, AccountCape, AccountKind, AuthService, FetchedProfile, SkinVariant};
use crate::error::{AuthErrorKind, CoreError, CoreResult};
use crate::storage::{read_json_optional, write_bytes_atomic, write_json_atomic};

const SKIN_LIBRARY_SCHEMA_VERSION: u32 = 1;
const AVATAR_PREVIEW_SCALE: u32 = 8; // 8x8 -> 64x64
const BODY_PREVIEW_SCALE: u32 = 4; // 16x32 -> 64x128
const CAPE_PREVIEW_SCALE: u32 = 4; // 10x16 -> 40x64

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SkinPreview {
    pub texture_base64: String,
    pub avatar_base64: String,
    pub preview_front_base64: String,
    pub variant: SkinVariant,
    pub converted_from_legacy: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LocalSkinEntry {
    pub id: String,
    pub name: String,
    pub variant: SkinVariant,
    pub file_path: String,
    pub sha256: String,
    pub converted_from_legacy: bool,
    pub created_at_utc: String,
    pub avatar_base64: String,
    pub preview_front_base64: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AccountCapeVisual {
    pub id: String,
    pub alias: String,
    pub url: String,
    pub active: bool,
    pub texture_base64: Option<String>,
    pub preview_base64: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AccountProfileVisuals {
    pub account: Account,
    pub skin_preview: Option<SkinPreview>,
    pub capes: Vec<AccountCapeVisual>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredSkinEntry {
    id: String,
    name: String,
    variant: SkinVariant,
    file_name: String,
    sha256: String,
    converted_from_legacy: bool,
    created_at_utc: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SkinLibraryFile {
    schema_version: u32,
    skins: Vec<StoredSkinEntry>,
}

#[derive(Debug, Clone)]
pub struct NormalizedSkin {
    pub rgba64: Vec<u8>,
    pub png_bytes: Vec<u8>,
    pub converted_from_legacy: bool,
}

/// Decodes a PNG into RGBA8 `(width, height, pixels)`.
fn decode_png_rgba(raw_bytes: &[u8]) -> CoreResult<(u32, u32, Vec<u8>)> {
    let mut decoder = png::Decoder::new(Cursor::new(raw_bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::ALPHA);
    let mut reader = decoder.read_info().map_err(|err| {
        CoreError::validation(
            Some("skinFile".to_string()),
            format!("invalid PNG image: {err}"),
        )
    })?;

    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).map_err(|err| {
        CoreError::validation(
            Some("skinFile".to_string()),
            format!("failed to decode PNG frame: {err}"),
        )
    })?;
    let bytes = &buf[..info.buffer_size()];
    let pixel_count = (info.width as usize) * (info.height as usize);

    let rgba = match info.color_type {
        png::ColorType::Rgba => bytes.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity(pixel_count * 4);
            for chunk in bytes.as_chunks::<3>().0 {
                out.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity(pixel_count * 4);
            for chunk in bytes.as_chunks::<2>().0 {
                out.extend_from_slice(&[chunk[0], chunk[0], chunk[0], chunk[1]]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity(pixel_count * 4);
            for &g in bytes {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        other => {
            return Err(CoreError::validation(
                Some("skinFile".to_string()),
                format!("unsupported PNG color type: {other:?}"),
            ));
        }
    };

    if rgba.len() != pixel_count * 4 {
        return Err(CoreError::validation(
            Some("skinFile".to_string()),
            "decoded PNG buffer size mismatch",
        ));
    }

    Ok((info.width, info.height, rgba))
}

fn encode_png_rgba(width: u32, height: u32, rgba: &[u8]) -> CoreResult<Vec<u8>> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|err| CoreError::storage(format!("failed to encode PNG header: {err}")))?;
        writer
            .write_image_data(rgba)
            .map_err(|err| CoreError::storage(format!("failed to encode PNG data: {err}")))?;
    }
    Ok(out)
}

fn get_pixel(buf: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
    let idx = ((y * width + x) * 4) as usize;
    [buf[idx], buf[idx + 1], buf[idx + 2], buf[idx + 3]]
}

fn set_pixel(buf: &mut [u8], width: u32, x: u32, y: u32, px: [u8; 4]) {
    let idx = ((y * width + x) * 4) as usize;
    buf[idx..idx + 4].copy_from_slice(&px);
}

fn blend_pixel(dst: [u8; 4], src: [u8; 4]) -> [u8; 4] {
    let sa = src[3] as u32;
    if sa == 0 {
        return dst;
    }
    if sa == 255 || dst[3] == 0 {
        return src;
    }
    let inv = 255 - sa;
    let out_a = sa + (dst[3] as u32 * inv) / 255;
    if out_a == 0 {
        return [0, 0, 0, 0];
    }
    let blend_ch = |s: u8, d: u8| -> u8 {
        let num = (s as u32 * sa) + (d as u32 * dst[3] as u32 * inv) / 255;
        (num / out_a).min(255) as u8
    };
    [
        blend_ch(src[0], dst[0]),
        blend_ch(src[1], dst[1]),
        blend_ch(src[2], dst[2]),
        out_a.min(255) as u8,
    ]
}

#[allow(clippy::too_many_arguments)]
fn copy_rect_flipped_x(
    buf: &mut [u8],
    width: u32,
    src_x: u32,
    src_y: u32,
    dst_x: u32,
    dst_y: u32,
    w: u32,
    h: u32,
) {
    for dy in 0..h {
        for dx in 0..w {
            let px = get_pixel(buf, width, src_x + (w - 1 - dx), src_y + dy);
            set_pixel(buf, width, dst_x + dx, dst_y + dy, px);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn blit_rect(
    src: &[u8],
    src_w: u32,
    sx: u32,
    sy: u32,
    w: u32,
    h: u32,
    dst: &mut [u8],
    dst_w: u32,
    dx: u32,
    dy: u32,
    alpha_blend: bool,
) {
    for y in 0..h {
        for x in 0..w {
            let sp = get_pixel(src, src_w, sx + x, sy + y);
            if alpha_blend {
                let dp = get_pixel(dst, dst_w, dx + x, dy + y);
                set_pixel(dst, dst_w, dx + x, dy + y, blend_pixel(dp, sp));
            } else {
                set_pixel(dst, dst_w, dx + x, dy + y, sp);
            }
        }
    }
}

fn scale_nearest(src: &[u8], src_w: u32, src_h: u32, scale: u32) -> Vec<u8> {
    let dst_w = src_w * scale;
    let dst_h = src_h * scale;
    let mut dst = vec![0u8; (dst_w * dst_h * 4) as usize];
    for y in 0..src_h {
        for x in 0..src_w {
            let px = get_pixel(src, src_w, x, y);
            for oy in 0..scale {
                for ox in 0..scale {
                    set_pixel(&mut dst, dst_w, x * scale + ox, y * scale + oy, px);
                }
            }
        }
    }
    dst
}

/// Validates a Minecraft skin PNG (`64x64` or legacy `64x32`) and converts `64x32` -> `64x64`
/// by mirroring the right leg and right arm to the left leg and left arm regions.
pub fn normalize_skin_png(raw_bytes: &[u8]) -> CoreResult<NormalizedSkin> {
    let (w, h, rgba) = decode_png_rgba(raw_bytes)?;
    match (w, h) {
        (64, 64) => {
            let png_bytes = encode_png_rgba(64, 64, &rgba)?;
            Ok(NormalizedSkin {
                rgba64: rgba,
                png_bytes,
                converted_from_legacy: false,
            })
        }
        (64, 32) => {
            let mut out = vec![0u8; 64 * 64 * 4];
            // Copy top 64x32 intact.
            out[..(64 * 32 * 4)].copy_from_slice(&rgba);

            // Mirror right leg (0..16, 16..32) -> left leg (16..32, 48..64)
            copy_rect_flipped_x(&mut out, 64, 4, 16, 20, 48, 4, 4); // top
            copy_rect_flipped_x(&mut out, 64, 8, 16, 24, 48, 4, 4); // bottom
            copy_rect_flipped_x(&mut out, 64, 0, 20, 24, 52, 4, 12); // outer -> inner
            copy_rect_flipped_x(&mut out, 64, 4, 20, 20, 52, 4, 12); // front
            copy_rect_flipped_x(&mut out, 64, 8, 20, 16, 52, 4, 12); // inner -> outer
            copy_rect_flipped_x(&mut out, 64, 12, 20, 28, 52, 4, 12); // back

            // Mirror right arm (40..56, 16..32) -> left arm (32..48, 48..64)
            copy_rect_flipped_x(&mut out, 64, 44, 16, 36, 48, 4, 4); // top
            copy_rect_flipped_x(&mut out, 64, 48, 16, 40, 48, 4, 4); // bottom
            copy_rect_flipped_x(&mut out, 64, 40, 20, 40, 52, 4, 12); // outer -> inner
            copy_rect_flipped_x(&mut out, 64, 44, 20, 36, 52, 4, 12); // front
            copy_rect_flipped_x(&mut out, 64, 48, 20, 32, 52, 4, 12); // inner -> outer
            copy_rect_flipped_x(&mut out, 64, 52, 20, 44, 52, 4, 12); // back

            let png_bytes = encode_png_rgba(64, 64, &out)?;
            Ok(NormalizedSkin {
                rgba64: out,
                png_bytes,
                converted_from_legacy: true,
            })
        }
        _ => Err(CoreError::validation(
            Some("skinFile".to_string()),
            format!("skin PNG must be 64x64 or 64x32 pixels (got {w}x{h})"),
        )),
    }
}

/// Renders a 2D head avatar (`8x8` base `(8,8)` + `(40,8)` hat overlay, scaled nearest-neighbor).
pub fn render_skin_avatar_png(rgba64: &[u8], scale: u32) -> CoreResult<Vec<u8>> {
    let mut canvas = vec![0u8; 8 * 8 * 4];
    blit_rect(rgba64, 64, 8, 8, 8, 8, &mut canvas, 8, 0, 0, false);
    blit_rect(rgba64, 64, 40, 8, 8, 8, &mut canvas, 8, 0, 0, true);
    let scaled = scale_nearest(&canvas, 8, 8, scale);
    encode_png_rgba(8 * scale, 8 * scale, &scaled)
}

/// Renders a 2D front body sprite (`16x32` with base + overlay layers, scaled nearest-neighbor).
pub fn render_skin_front_body_png(
    rgba64: &[u8],
    variant: SkinVariant,
    scale: u32,
) -> CoreResult<Vec<u8>> {
    let mut canvas = vec![0u8; 16 * 32 * 4];
    let arm_w = match variant {
        SkinVariant::Classic => 4,
        SkinVariant::Slim => 3,
    };
    let right_arm_dx = 4 - arm_w;

    // Head (8x8 at x=4, y=0) + hat overlay
    blit_rect(rgba64, 64, 8, 8, 8, 8, &mut canvas, 16, 4, 0, false);
    blit_rect(rgba64, 64, 40, 8, 8, 8, &mut canvas, 16, 4, 0, true);

    // Torso (8x12 at x=4, y=8) + jacket overlay
    blit_rect(rgba64, 64, 20, 20, 8, 12, &mut canvas, 16, 4, 8, false);
    blit_rect(rgba64, 64, 20, 36, 8, 12, &mut canvas, 16, 4, 8, true);

    // Right arm (viewer left: x=0 or x=1, y=8) + sleeve overlay
    blit_rect(
        rgba64,
        64,
        44,
        20,
        arm_w,
        12,
        &mut canvas,
        16,
        right_arm_dx,
        8,
        false,
    );
    blit_rect(
        rgba64,
        64,
        44,
        36,
        arm_w,
        12,
        &mut canvas,
        16,
        right_arm_dx,
        8,
        true,
    );

    // Left arm (viewer right: x=12, y=8) + sleeve overlay
    blit_rect(rgba64, 64, 36, 52, arm_w, 12, &mut canvas, 16, 12, 8, false);
    blit_rect(rgba64, 64, 52, 52, arm_w, 12, &mut canvas, 16, 12, 8, true);

    // Right leg (viewer left: x=4, y=20) + pants overlay
    blit_rect(rgba64, 64, 4, 20, 4, 12, &mut canvas, 16, 4, 20, false);
    blit_rect(rgba64, 64, 4, 36, 4, 12, &mut canvas, 16, 4, 20, true);

    // Left leg (viewer right: x=8, y=20) + pants overlay
    blit_rect(rgba64, 64, 20, 52, 4, 12, &mut canvas, 16, 8, 20, false);
    blit_rect(rgba64, 64, 4, 52, 4, 12, &mut canvas, 16, 8, 20, true);

    let scaled = scale_nearest(&canvas, 16, 32, scale);
    encode_png_rgba(16 * scale, 32 * scale, &scaled)
}

/// Renders a 2D front preview of a Minecraft cape (`64x32` texture -> `(1,1, 10x16)` scaled).
fn render_cape_preview_png(raw_bytes: &[u8]) -> Option<Vec<u8>> {
    let (w, h, rgba) = decode_png_rgba(raw_bytes).ok()?;
    if w < 11 || h < 17 {
        return None;
    }
    let mut canvas = vec![0u8; 10 * 16 * 4];
    blit_rect(&rgba, w, 1, 1, 10, 16, &mut canvas, 10, 0, 0, false);
    let scaled = scale_nearest(&canvas, 10, 16, CAPE_PREVIEW_SCALE);
    encode_png_rgba(10 * CAPE_PREVIEW_SCALE, 16 * CAPE_PREVIEW_SCALE, &scaled).ok()
}

pub fn build_skin_preview_from_bytes(
    raw_bytes: &[u8],
    variant: SkinVariant,
) -> CoreResult<SkinPreview> {
    let normalized = normalize_skin_png(raw_bytes)?;
    let avatar_png = render_skin_avatar_png(&normalized.rgba64, AVATAR_PREVIEW_SCALE)?;
    let front_png = render_skin_front_body_png(&normalized.rgba64, variant, BODY_PREVIEW_SCALE)?;
    Ok(SkinPreview {
        texture_base64: BASE64_STD.encode(&normalized.png_bytes),
        avatar_base64: BASE64_STD.encode(&avatar_png),
        preview_front_base64: BASE64_STD.encode(&front_png),
        variant,
        converted_from_legacy: normalized.converted_from_legacy,
    })
}

fn mojang_variant_str(variant: SkinVariant) -> &'static str {
    match variant {
        SkinVariant::Classic => "classic",
        SkinVariant::Slim => "slim",
    }
}

impl AuthService {
    fn skin_library_index_file(&self) -> PathBuf {
        self.paths.skins_dir().join("library.json")
    }

    fn skin_library_files_dir(&self) -> PathBuf {
        self.paths.skins_dir().join("library")
    }

    fn load_skin_library_unlocked(&self) -> CoreResult<Vec<StoredSkinEntry>> {
        Ok(
            read_json_optional::<SkinLibraryFile>(&self.skin_library_index_file())?
                .map(|f| f.skins)
                .unwrap_or_default(),
        )
    }

    fn save_skin_library_unlocked(&self, skins: &[StoredSkinEntry]) -> CoreResult<()> {
        let file = SkinLibraryFile {
            schema_version: SKIN_LIBRARY_SCHEMA_VERSION,
            skins: skins.to_vec(),
        };
        write_json_atomic(&self.skin_library_index_file(), &file)
    }

    fn hydrate_local_skin(&self, entry: &StoredSkinEntry) -> Option<LocalSkinEntry> {
        let file_path = self.skin_library_files_dir().join(&entry.file_name);
        let raw = std::fs::read(&file_path).ok()?;
        let preview = build_skin_preview_from_bytes(&raw, entry.variant).ok()?;
        Some(LocalSkinEntry {
            id: entry.id.clone(),
            name: entry.name.clone(),
            variant: entry.variant,
            file_path: file_path.to_string_lossy().to_string(),
            sha256: entry.sha256.clone(),
            converted_from_legacy: entry.converted_from_legacy,
            created_at_utc: entry.created_at_utc.clone(),
            avatar_base64: preview.avatar_base64,
            preview_front_base64: preview.preview_front_base64,
        })
    }

    /// Lists all skins saved in `<dataDir>/skins/library/`.
    pub fn list_local_skins(&self) -> CoreResult<Vec<LocalSkinEntry>> {
        let _guard = self
            .accounts_lock
            .lock()
            .map_err(|_| CoreError::storage("accounts lock poisoned"))?;
        let entries = self.load_skin_library_unlocked()?;
        let mut out = Vec::with_capacity(entries.len());
        for entry in &entries {
            if let Some(hydrated) = self.hydrate_local_skin(entry) {
                out.push(hydrated);
            }
        }
        Ok(out)
    }

    /// Validates, normalizes (`64x32` -> `64x64`), and adds a PNG skin to the local library.
    pub fn add_local_skin(
        &self,
        name: &str,
        source_path: &Path,
        variant: SkinVariant,
    ) -> CoreResult<LocalSkinEntry> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(CoreError::validation(
                Some("name".to_string()),
                "skin name cannot be empty",
            ));
        }

        let raw = std::fs::read(source_path).map_err(|err| {
            CoreError::validation(
                Some("sourcePath".to_string()),
                format!("unable to read skin file '{}': {err}", source_path.display()),
            )
        })?;
        let normalized = normalize_skin_png(&raw)?;
        let sha256 = hex::encode(Sha256::digest(&normalized.png_bytes));
        let id = Ulid::new().to_string();
        let file_name = format!("{id}.png");
        let dest = self.skin_library_files_dir().join(&file_name);
        write_bytes_atomic(&dest, &normalized.png_bytes)?;

        let stored = StoredSkinEntry {
            id,
            name: trimmed.to_string(),
            variant,
            file_name,
            sha256,
            converted_from_legacy: normalized.converted_from_legacy,
            created_at_utc: Utc::now().to_rfc3339(),
        };

        let _guard = self
            .accounts_lock
            .lock()
            .map_err(|_| CoreError::storage("accounts lock poisoned"))?;
        let mut entries = self.load_skin_library_unlocked()?;
        entries.push(stored.clone());
        self.save_skin_library_unlocked(&entries)?;

        let avatar_png = render_skin_avatar_png(&normalized.rgba64, AVATAR_PREVIEW_SCALE)?;
        let front_png = render_skin_front_body_png(&normalized.rgba64, variant, BODY_PREVIEW_SCALE)?;

        Ok(LocalSkinEntry {
            id: stored.id,
            name: stored.name,
            variant: stored.variant,
            file_path: dest.to_string_lossy().to_string(),
            sha256: stored.sha256,
            converted_from_legacy: stored.converted_from_legacy,
            created_at_utc: stored.created_at_utc,
            avatar_base64: BASE64_STD.encode(&avatar_png),
            preview_front_base64: BASE64_STD.encode(&front_png),
        })
    }

    /// Updates a local skin's display name and/or `SkinVariant`.
    pub fn update_local_skin(
        &self,
        skin_id: &str,
        name: Option<&str>,
        variant: Option<SkinVariant>,
    ) -> CoreResult<LocalSkinEntry> {
        let _guard = self
            .accounts_lock
            .lock()
            .map_err(|_| CoreError::storage("accounts lock poisoned"))?;
        let mut entries = self.load_skin_library_unlocked()?;
        let entry = entries
            .iter_mut()
            .find(|e| e.id == skin_id)
            .ok_or_else(|| CoreError::not_found("skin", skin_id))?;

        if let Some(new_name) = name {
            let trimmed = new_name.trim();
            if trimmed.is_empty() {
                return Err(CoreError::validation(
                    Some("name".to_string()),
                    "skin name cannot be empty",
                ));
            }
            entry.name = trimmed.to_string();
        }
        if let Some(v) = variant {
            entry.variant = v;
        }
        let cloned = entry.clone();
        self.save_skin_library_unlocked(&entries)?;

        self.hydrate_local_skin(&cloned)
            .ok_or_else(|| CoreError::storage("skin file missing on disk"))
    }

    /// Removes a skin entry and its PNG file from the local library.
    pub fn remove_local_skin(&self, skin_id: &str) -> CoreResult<()> {
        let _guard = self
            .accounts_lock
            .lock()
            .map_err(|_| CoreError::storage("accounts lock poisoned"))?;
        let mut entries = self.load_skin_library_unlocked()?;
        let before = entries.len();
        let mut removed_file: Option<String> = None;
        entries.retain(|e| {
            if e.id == skin_id {
                removed_file = Some(e.file_name.clone());
                false
            } else {
                true
            }
        });
        if entries.len() == before {
            return Err(CoreError::not_found("skin", skin_id));
        }
        self.save_skin_library_unlocked(&entries)?;
        if let Some(fname) = removed_file {
            let _ = std::fs::remove_file(self.skin_library_files_dir().join(fname));
        }
        Ok(())
    }

    /// Validates a PNG file and returns normalized `textureBase64`, `avatarBase64`, and `previewFrontBase64`.
    pub fn preview_skin_file(
        &self,
        source_path: &Path,
        variant: SkinVariant,
    ) -> CoreResult<SkinPreview> {
        let raw = std::fs::read(source_path).map_err(|err| {
            CoreError::validation(
                Some("sourcePath".to_string()),
                format!("unable to read skin file '{}': {err}", source_path.display()),
            )
        })?;
        build_skin_preview_from_bytes(&raw, variant)
    }

    /// Ensures the account's currently equipped skin PNG is present in the local skin library
    /// (deduplicated by normalized SHA-256 so repeated calls never create duplicates).
    fn ensure_account_skin_in_library(&self, account: &Account, raw_bytes: &[u8]) {
        let Ok(normalized) = normalize_skin_png(raw_bytes) else {
            return;
        };
        let sha256 = hex::encode(Sha256::digest(&normalized.png_bytes));
        let Ok(_guard) = self.accounts_lock.lock() else {
            return;
        };
        let Ok(mut entries) = self.load_skin_library_unlocked() else {
            return;
        };
        if entries.iter().any(|e| {
            e.sha256 == sha256 && self.skin_library_files_dir().join(&e.file_name).is_file()
        }) {
            return;
        }
        let id = Ulid::new().to_string();
        let file_name = format!("{id}.png");
        let dest = self.skin_library_files_dir().join(&file_name);
        if write_bytes_atomic(&dest, &normalized.png_bytes).is_err() {
            return;
        }
        entries.insert(
            0,
            StoredSkinEntry {
                id,
                name: account.username.clone(),
                variant: account.skin_variant,
                file_name,
                sha256,
                converted_from_legacy: normalized.converted_from_legacy,
                created_at_utc: Utc::now().to_rfc3339(),
            },
        );
        let _ = self.save_skin_library_unlocked(&entries);
    }

    /// Updates the `variant` of any local library entry matching the normalized SHA-256 of `raw_bytes`.
    fn sync_library_variant_for_skin_bytes(&self, raw_bytes: &[u8], variant: SkinVariant) {
        let Ok(normalized) = normalize_skin_png(raw_bytes) else {
            return;
        };
        let sha256 = hex::encode(Sha256::digest(&normalized.png_bytes));
        let Ok(_guard) = self.accounts_lock.lock() else {
            return;
        };
        let Ok(mut entries) = self.load_skin_library_unlocked() else {
            return;
        };
        let mut changed = false;
        for entry in &mut entries {
            if entry.sha256 == sha256 && entry.variant != variant {
                entry.variant = variant;
                changed = true;
            }
        }
        if changed {
            let _ = self.save_skin_library_unlocked(&entries);
        }
    }

    /// Changes the active skin body model (`Classic` / `Slim`) for an account and persists
    /// the new variant to any matching skin in the local library (matched by normalized SHA-256).
    /// For MSA accounts, re-uploads the currently cached skin PNG with the new variant.
    pub async fn set_account_skin_variant(
        &self,
        account_id: &str,
        variant: SkinVariant,
        cancel: &CancellationToken,
    ) -> CoreResult<Account> {
        let mut account = self.get_account(account_id)?;
        let raw_bytes = account
            .skin_path
            .as_deref()
            .and_then(|p| std::fs::read(p).ok());

        if account.skin_variant == variant {
            if let Some(bytes) = raw_bytes.as_deref() {
                self.sync_library_variant_for_skin_bytes(bytes, variant);
            }
            return Ok(account);
        }

        match account.kind {
            AccountKind::Msa => {
                let skin_path = account.skin_path.clone().ok_or_else(|| {
                    CoreError::validation(
                        Some("skinPath".to_string()),
                        "nenhuma skin local em cache para alterar o modelo; envie ou aplique uma skin primeiro",
                    )
                })?;
                if !Path::new(&skin_path).is_file() {
                    return Err(CoreError::validation(
                        Some("skinPath".to_string()),
                        "arquivo da skin atual nao encontrado em disco",
                    ));
                }
                let updated = self
                    .upload_skin(account_id, Path::new(&skin_path), variant, cancel)
                    .await?;
                if let Some(bytes) = raw_bytes.as_deref() {
                    self.sync_library_variant_for_skin_bytes(bytes, variant);
                }
                Ok(updated)
            }
            AccountKind::Offline => {
                account.skin_variant = variant;
                let updated = self.upsert_account(account)?;
                if let Some(bytes) = raw_bytes.as_deref() {
                    self.sync_library_variant_for_skin_bytes(bytes, variant);
                }
                Ok(updated)
            }
        }
    }

    /// Returns visual preview data (`SkinPreview` + cape previews) for any MSA or Offline account.
    pub async fn get_account_visuals(
        &self,
        account_id: &str,
        cancel: &CancellationToken,
    ) -> CoreResult<AccountProfileVisuals> {
        let account = self.get_account(account_id)?;
        let skin_preview = match account.skin_path.as_deref() {
            Some(path) => std::fs::read(path).ok().and_then(|bytes| {
                self.ensure_account_skin_in_library(&account, &bytes);
                build_skin_preview_from_bytes(&bytes, account.skin_variant).ok()
            }),
            None => None,
        };

        let mut capes = Vec::with_capacity(account.capes.len());
        for cape in &account.capes {
            let bytes = if let Some(path) = cape.texture_path.as_deref() {
                std::fs::read(path).ok()
            } else {
                None
            };
            let bytes = match bytes {
                Some(b) => Some(b),
                None => self
                    .download_cape_cached(&cape.url, cancel)
                    .await
                    .ok()
                    .and_then(|p| std::fs::read(p).ok()),
            };

            let texture_base64 = bytes.as_ref().map(|b| BASE64_STD.encode(b));
            let preview_base64 = bytes
                .as_ref()
                .and_then(|b| render_cape_preview_png(b))
                .map(|p| BASE64_STD.encode(p));

            capes.push(AccountCapeVisual {
                id: cape.id.clone(),
                alias: cape.alias.clone(),
                url: cape.url.clone(),
                active: cape.active,
                texture_base64,
                preview_base64,
            });
        }

        Ok(AccountProfileVisuals {
            account,
            skin_preview,
            capes,
        })
    }

    /// Associates or clears a local visual skin on an Offline account (launcher preview only; no Mojang API call).
    pub fn set_offline_account_skin(
        &self,
        account_id: &str,
        source_path: Option<&Path>,
        variant: SkinVariant,
    ) -> CoreResult<Account> {
        let mut account = self.get_account(account_id)?;
        if account.kind != AccountKind::Offline {
            return Err(CoreError::validation(
                Some("accountId".to_string()),
                "account_set_offline_skin is only for offline accounts; use account_upload_skin for Microsoft accounts",
            ));
        }

        match source_path {
            Some(path) => {
                let raw = std::fs::read(path).map_err(|err| {
                    CoreError::validation(
                        Some("sourcePath".to_string()),
                        format!("unable to read skin file '{}': {err}", path.display()),
                    )
                })?;
                let normalized = normalize_skin_png(&raw)?;
                let digest = hex::encode(Sha256::digest(&normalized.png_bytes));
                let dest = self.paths.skins_dir().join(format!("{digest}.png"));
                if !dest.exists() {
                    write_bytes_atomic(&dest, &normalized.png_bytes)?;
                }
                account.skin_path = Some(dest.to_string_lossy().to_string());
                account.skin_variant = variant;
            }
            None => {
                account.skin_path = None;
                account.skin_variant = variant;
            }
        }

        self.upsert_account(account)
    }

    async fn ensure_fresh_mc_token(
        &self,
        account_id: &str,
        cancel: &CancellationToken,
    ) -> CoreResult<(Account, String)> {
        let account = self.get_account(account_id)?;
        if account.kind != AccountKind::Msa {
            return Err(CoreError::validation(
                Some("accountId".to_string()),
                "Mojang skin and cape API operations require a Microsoft account",
            ));
        }

        let stored = self.load_tokens(account_id)?;
        let needs_refresh = match &stored {
            None => true,
            Some(t) => t.mc_expires_at_utc <= Utc::now() + chrono::Duration::minutes(2),
        };

        if needs_refresh {
            self.refresh_account(account_id, cancel).await?;
        }

        let tokens = self.load_tokens(account_id)?.ok_or_else(|| CoreError::Auth {
            kind: AuthErrorKind::InvalidGrant,
            message: "Microsoft account tokens are missing; login again.".to_string(),
        })?;
        let refreshed_account = self.get_account(account_id)?;
        Ok((refreshed_account, tokens.mc_access_token))
    }

    async fn apply_profile_to_account(
        &self,
        mut account: Account,
        profile: FetchedProfile,
        cancel: &CancellationToken,
    ) -> CoreResult<Account> {
        let skin_path = match profile.skin_url.as_deref() {
            Some(url) => self.download_skin_cached(url, cancel).await.ok(),
            None => None,
        };
        let mut capes = Vec::with_capacity(profile.capes.len());
        for cape in profile.capes {
            let texture_path = self
                .download_cape_cached(&cape.url, cancel)
                .await
                .ok()
                .map(|p| p.to_string_lossy().to_string());
            capes.push(AccountCape {
                id: cape.id,
                alias: cape.alias,
                url: cape.url,
                active: cape.active,
                texture_path,
            });
        }
        account.username = profile.name;
        account.skin_path = skin_path.map(|p| p.to_string_lossy().to_string());
        account.skin_variant = profile.skin_variant;
        account.active_cape_id = capes.iter().find(|c| c.active).map(|c| c.id.clone());
        account.capes = capes;
        account.last_error = None;
        self.upsert_account(account)
    }

    /// Uploads a validated/normalized PNG skin (`64x64` or auto-converted `64x32`) to Mojang
    /// (`POST /minecraft/profile/skins`) and updates the local `Account` directly from the response profile.
    pub async fn upload_skin(
        &self,
        account_id: &str,
        source_path: &Path,
        variant: SkinVariant,
        cancel: &CancellationToken,
    ) -> CoreResult<Account> {
        let (account, mc_token) = self.ensure_fresh_mc_token(account_id, cancel).await?;
        let raw = std::fs::read(source_path).map_err(|err| {
            CoreError::validation(
                Some("sourcePath".to_string()),
                format!("unable to read skin file '{}': {err}", source_path.display()),
            )
        })?;
        let normalized = normalize_skin_png(&raw)?;

        let file_part = Part::bytes(normalized.png_bytes.clone())
            .file_name("skin.png")
            .mime_str("image/png")
            .map_err(|err| CoreError::storage(format!("failed to build multipart part: {err}")))?;
        let form = Form::new()
            .text("variant", mojang_variant_str(variant))
            .part("file", file_part);

        let url = format!("{}/skins", self.endpoints.mc_profile_url.trim_end_matches('/'));
        let resp = self
            .net
            .http()
            .post(&url)
            .bearer_auth(&mc_token)
            .multipart(form)
            .send()
            .await
            .map_err(|err| CoreError::network(None, format!("skin upload failed: {err}")))?;

        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(CoreError::network(
                Some(status.as_u16()),
                format!("Mojang skin upload failed (HTTP {}): {body}", status.as_u16()),
            ));
        }

        let body_bytes = resp
            .bytes()
            .await
            .map_err(|err| CoreError::network(Some(status.as_u16()), format!("failed reading skin upload response: {err}")))?;

        let profile = if !body_bytes.is_empty() {
            Self::parse_profile_json(&body_bytes)?
        } else {
            self.fetch_minecraft_profile(&mc_token).await?
        };

        self.apply_profile_to_account(account, profile, cancel).await
    }

    /// Resets the active skin to Mojang's default (`DELETE /minecraft/profile/skins/active`).
    pub async fn reset_skin(
        &self,
        account_id: &str,
        cancel: &CancellationToken,
    ) -> CoreResult<Account> {
        let (account, mc_token) = self.ensure_fresh_mc_token(account_id, cancel).await?;
        let url = format!(
            "{}/skins/active",
            self.endpoints.mc_profile_url.trim_end_matches('/')
        );
        let resp = self
            .net
            .http()
            .delete(&url)
            .bearer_auth(&mc_token)
            .send()
            .await
            .map_err(|err| CoreError::network(None, format!("skin reset failed: {err}")))?;

        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(CoreError::network(
                Some(status.as_u16()),
                format!("Mojang skin reset failed (HTTP {}): {body}", status.as_u16()),
            ));
        }

        let body_bytes = resp.bytes().await.unwrap_or_default();
        let profile = if status != StatusCode::NO_CONTENT && !body_bytes.is_empty() {
            match Self::parse_profile_json(&body_bytes) {
                Ok(p) => p,
                Err(_) => self.fetch_minecraft_profile(&mc_token).await?,
            }
        } else {
            self.fetch_minecraft_profile(&mc_token).await?
        };

        self.apply_profile_to_account(account, profile, cancel).await
    }

    /// Equips a cape (`PUT /minecraft/profile/capes/active` with `{"capeId":"..."}`)
    /// or removes the active cape (`DELETE /minecraft/profile/capes/active`) when `cape_id` is `None`.
    pub async fn set_cape(
        &self,
        account_id: &str,
        cape_id: Option<&str>,
        cancel: &CancellationToken,
    ) -> CoreResult<Account> {
        let (account, mc_token) = self.ensure_fresh_mc_token(account_id, cancel).await?;
        let url = format!(
            "{}/capes/active",
            self.endpoints.mc_profile_url.trim_end_matches('/')
        );

        let resp = if let Some(cid) = cape_id.map(str::trim).filter(|s| !s.is_empty()) {
            self.net
                .http()
                .put(&url)
                .bearer_auth(&mc_token)
                .header(reqwest::header::CONTENT_TYPE, "application/json")
                .json(&serde_json::json!({ "capeId": cid }))
                .send()
                .await
                .map_err(|err| CoreError::network(None, format!("equip cape failed: {err}")))?
        } else {
            self.net
                .http()
                .delete(&url)
                .bearer_auth(&mc_token)
                .send()
                .await
                .map_err(|err| CoreError::network(None, format!("remove cape failed: {err}")))?
        };

        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(CoreError::network(
                Some(status.as_u16()),
                format!("Mojang cape update failed (HTTP {}): {body}", status.as_u16()),
            ));
        }

        let body_bytes = resp.bytes().await.unwrap_or_default();
        let profile = if status != StatusCode::NO_CONTENT && !body_bytes.is_empty() {
            match Self::parse_profile_json(&body_bytes) {
                Ok(p) => p,
                Err(_) => self.fetch_minecraft_profile(&mc_token).await?,
            }
        } else {
            self.fetch_minecraft_profile(&mc_token).await?
        };

        self.apply_profile_to_account(account, profile, cancel).await
    }

    // --- Online Skins (MineSkin v2 Catalog, Mojang Player Lookup, Direct HTTPS URL) ---

    fn online_skin_cache_path(&self, url: &str) -> PathBuf {
        let digest = hex::encode(Sha256::digest(url.as_bytes()));
        self.paths
            .skins_dir()
            .join("online-cache")
            .join(format!("{digest}.png"))
    }

    async fn download_and_normalize_online_skin(
        &self,
        raw_url: &str,
        cancel: &CancellationToken,
    ) -> CoreResult<NormalizedSkin> {
        let parsed =
            validate_online_skin_url(raw_url, self.endpoints.allow_http_skin_urls_for_tests)?;
        let cache_path = self.online_skin_cache_path(parsed.as_str());
        if cache_path.is_file()
            && let Ok(cached_bytes) = std::fs::read(&cache_path)
            && let Ok(norm) = normalize_skin_png(&cached_bytes)
        {
            return Ok(norm);
        }

        let bytes = self.net.get_bytes(parsed.as_str(), cancel).await?;
        if bytes.len() > MAX_ONLINE_SKIN_BYTES {
            return Err(CoreError::validation(
                Some("textureUrl".to_string()),
                format!(
                    "skin file exceeds maximum allowed size of {} MB",
                    MAX_ONLINE_SKIN_BYTES / (1024 * 1024)
                ),
            ));
        }
        let normalized = normalize_skin_png(&bytes)?;
        let _ = write_bytes_atomic(&cache_path, &normalized.png_bytes);
        Ok(normalized)
    }

    /// Searches the public MineSkin v2 skin catalog (`popular` or `latest`, with optional text filter,
    /// `namedOnly` filter, and cursor pagination for infinite scroll).
    pub async fn search_online_skins(
        &self,
        query: &OnlineSkinSearchQuery,
        cancel: &CancellationToken,
    ) -> CoreResult<OnlineSkinSearchResponse> {
        let size = query.limit.clamp(1, 100);
        let base = self.endpoints.mineskin_base_url.trim_end_matches('/');
        let endpoint = match query.sort {
            OnlineSkinSort::Popular => format!("{base}/skins/popular"),
            OnlineSkinSort::Latest => format!("{base}/skins"),
        };
        let mut url = Url::parse(&endpoint)
            .map_err(|err| CoreError::storage(format!("invalid MineSkin URL: {err}")))?;
        {
            let mut pairs = url.query_pairs_mut();
            pairs.append_pair("size", &size.to_string());
            if let Some(q) = query
                .query
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                pairs.append_pair("filter", q);
            }
            if let Some(after) = query
                .after
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                pairs.append_pair("after", after);
            }
        }

        #[derive(Deserialize)]
        struct ApiSkinItem {
            uuid: String,
            #[serde(rename = "shortId")]
            short_id: Option<String>,
            name: Option<String>,
            texture: String,
            #[serde(default)]
            timestamp: u64,
        }
        #[derive(Deserialize)]
        struct ApiPaginationNext {
            after: Option<String>,
        }
        #[derive(Deserialize)]
        struct ApiPagination {
            next: Option<ApiPaginationNext>,
        }
        #[derive(Deserialize)]
        struct ApiListResp {
            #[serde(default)]
            skins: Vec<ApiSkinItem>,
            pagination: Option<ApiPagination>,
        }

        let raw: ApiListResp = self.net.get_json(url.as_str(), cancel).await?;
        let next_cursor = raw.pagination.and_then(|p| p.next).and_then(|n| n.after);

        let skins = raw
            .skins
            .into_iter()
            .filter(|s| !s.texture.trim().is_empty())
            .filter(|s| {
                if !query.named_only {
                    return true;
                }
                s.name
                    .as_deref()
                    .map(str::trim)
                    .map(|n| !n.is_empty())
                    .unwrap_or(false)
            })
            .map(|s| {
                let hash = s.texture.trim().to_string();
                let texture_url = format!("https://textures.minecraft.net/texture/{hash}");
                OnlineSkinSummary {
                    uuid: s.uuid,
                    short_id: s.short_id,
                    name: s.name.filter(|n| !n.trim().is_empty()),
                    texture_hash: hash,
                    texture_url,
                    timestamp_ms: s.timestamp,
                }
            })
            .collect();

        Ok(OnlineSkinSearchResponse { skins, next_cursor })
    }

    /// Fetches full details for a MineSkin v2 skin (`variant`, `tags`, `views`) and generates its `SkinPreview`.
    pub async fn get_online_skin_detail(
        &self,
        uuid: &str,
        cancel: &CancellationToken,
    ) -> CoreResult<OnlineSkinDetail> {
        let trimmed = uuid.trim();
        if trimmed.is_empty() {
            return Err(CoreError::validation(
                Some("uuid".to_string()),
                "skin uuid cannot be empty",
            ));
        }
        let url = format!(
            "{}/skins/{trimmed}",
            self.endpoints.mineskin_base_url.trim_end_matches('/')
        );

        #[derive(Deserialize)]
        struct ApiTag {
            tag: String,
        }
        #[derive(Deserialize)]
        struct ApiTextureHash {
            skin: Option<String>,
        }
        #[derive(Deserialize)]
        struct ApiTextureUrl {
            skin: Option<String>,
        }
        #[derive(Deserialize)]
        struct ApiTexture {
            hash: Option<ApiTextureHash>,
            url: Option<ApiTextureUrl>,
        }
        #[derive(Deserialize)]
        struct ApiSkinDetail {
            uuid: String,
            #[serde(rename = "shortId")]
            short_id: Option<String>,
            name: Option<String>,
            variant: Option<String>,
            texture: Option<ApiTexture>,
            #[serde(default)]
            tags: Vec<ApiTag>,
            #[serde(default)]
            views: u64,
        }
        #[derive(Deserialize)]
        struct ApiDetailResp {
            skin: Option<ApiSkinDetail>,
        }

        let raw: ApiDetailResp = self.net.get_json(&url, cancel).await?;
        let skin = raw
            .skin
            .ok_or_else(|| CoreError::not_found("online_skin", trimmed))?;

        let variant = match skin
            .variant
            .as_deref()
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("slim") => SkinVariant::Slim,
            _ => SkinVariant::Classic,
        };

        let texture_hash = skin
            .texture
            .as_ref()
            .and_then(|t| t.hash.as_ref())
            .and_then(|h| h.skin.clone())
            .unwrap_or_default();
        let texture_url = skin
            .texture
            .as_ref()
            .and_then(|t| t.url.as_ref())
            .and_then(|u| u.skin.clone())
            .map(|u| {
                u.replace(
                    "http://textures.minecraft.net",
                    "https://textures.minecraft.net",
                )
            })
            .filter(|u| !u.is_empty())
            .unwrap_or_else(|| format!("https://textures.minecraft.net/texture/{texture_hash}"));

        let normalized = self
            .download_and_normalize_online_skin(&texture_url, cancel)
            .await?;
        let avatar_png = render_skin_avatar_png(&normalized.rgba64, AVATAR_PREVIEW_SCALE)?;
        let front_png = render_skin_front_body_png(&normalized.rgba64, variant, BODY_PREVIEW_SCALE)?;
        let preview = SkinPreview {
            texture_base64: BASE64_STD.encode(&normalized.png_bytes),
            avatar_base64: BASE64_STD.encode(&avatar_png),
            preview_front_base64: BASE64_STD.encode(&front_png),
            variant,
            converted_from_legacy: normalized.converted_from_legacy,
        };

        Ok(OnlineSkinDetail {
            uuid: skin.uuid,
            short_id: skin.short_id,
            name: skin.name.filter(|n| !n.trim().is_empty()),
            variant,
            texture_hash,
            texture_url,
            tags: skin.tags.into_iter().map(|t| t.tag).collect(),
            views: skin.views,
            preview,
        })
    }

    /// Resolves any official Minecraft player username or UUID via Mojang's official API
    /// (`api.mojang.com` + `sessionserver.mojang.com`) and returns their active skin and preview.
    pub async fn lookup_player_skin(
        &self,
        username_or_uuid: &str,
        cancel: &CancellationToken,
    ) -> CoreResult<PlayerSkinLookupResult> {
        let query = username_or_uuid.trim();
        if query.is_empty() {
            return Err(CoreError::validation(
                Some("usernameOrUuid".to_string()),
                "username or UUID cannot be empty",
            ));
        }

        let compact_uuid = query.replace('-', "");
        let is_uuid =
            compact_uuid.len() == 32 && compact_uuid.chars().all(|c| c.is_ascii_hexdigit());

        let uuid = if is_uuid {
            compact_uuid.to_ascii_lowercase()
        } else {
            if query.len() > 16 || !query.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                return Err(CoreError::validation(
                    Some("usernameOrUuid".to_string()),
                    "invalid Minecraft username or UUID",
                ));
            }
            #[derive(Deserialize)]
            struct MojangUserResp {
                id: String,
            }
            let user_url = format!(
                "{}/users/profiles/minecraft/{query}",
                self.endpoints.mojang_api_base_url.trim_end_matches('/')
            );
            let resp = self
                .net
                .http()
                .get(&user_url)
                .send()
                .await
                .map_err(|err| CoreError::network(None, format!("Mojang username lookup failed: {err}")))?;
            let status = resp.status();
            if status == StatusCode::NOT_FOUND || status == StatusCode::NO_CONTENT {
                return Err(CoreError::not_found("minecraft_player", query));
            }
            if !status.is_success() {
                return Err(CoreError::network(
                    Some(status.as_u16()),
                    format!("Mojang username lookup returned HTTP {}", status.as_u16()),
                ));
            }
            let parsed: MojangUserResp = resp.json().await.map_err(|err| {
                CoreError::network(Some(status.as_u16()), format!("invalid Mojang user JSON: {err}"))
            })?;
            parsed.id
        };

        #[derive(Deserialize)]
        struct SessionProperty {
            name: String,
            value: String,
        }
        #[derive(Deserialize)]
        struct SessionProfileResp {
            id: String,
            name: String,
            #[serde(default)]
            properties: Vec<SessionProperty>,
        }
        #[derive(Deserialize)]
        struct TextureMeta {
            model: Option<String>,
        }
        #[derive(Deserialize)]
        struct TextureEntry {
            url: String,
            metadata: Option<TextureMeta>,
        }
        #[derive(Deserialize)]
        struct TexturePayloadTextures {
            #[serde(rename = "SKIN")]
            skin: Option<TextureEntry>,
            #[serde(rename = "CAPE")]
            cape: Option<TextureEntry>,
        }
        #[derive(Deserialize)]
        struct TexturePayload {
            textures: TexturePayloadTextures,
        }

        let session_url = format!(
            "{}/session/minecraft/profile/{uuid}",
            self.endpoints.mojang_session_base_url.trim_end_matches('/')
        );
        let resp = self
            .net
            .http()
            .get(&session_url)
            .send()
            .await
            .map_err(|err| CoreError::network(None, format!("Mojang session lookup failed: {err}")))?;
        let status = resp.status();
        if status == StatusCode::NOT_FOUND || status == StatusCode::NO_CONTENT {
            return Err(CoreError::not_found("minecraft_player", &uuid));
        }
        if !status.is_success() {
            return Err(CoreError::network(
                Some(status.as_u16()),
                format!("Mojang session lookup returned HTTP {}", status.as_u16()),
            ));
        }

        let session: SessionProfileResp = resp.json().await.map_err(|err| {
            CoreError::network(
                Some(status.as_u16()),
                format!("invalid Mojang session JSON: {err}"),
            )
        })?;

        let textures_prop = session
            .properties
            .into_iter()
            .find(|p| p.name == "textures")
            .ok_or_else(|| CoreError::not_found("player_skin", &session.name))?;
        let decoded = BASE64_STD
            .decode(textures_prop.value.trim())
            .map_err(|err| CoreError::storage(format!("invalid base64 textures payload: {err}")))?;
        let payload: TexturePayload = serde_json::from_slice(&decoded)
            .map_err(|err| CoreError::storage(format!("invalid textures payload JSON: {err}")))?;

        let skin_entry = payload
            .textures
            .skin
            .ok_or_else(|| CoreError::not_found("player_skin", &session.name))?;
        let skin_url = skin_entry.url.replace(
            "http://textures.minecraft.net",
            "https://textures.minecraft.net",
        );
        let cape_url = payload.textures.cape.map(|c| {
            c.url.replace(
                "http://textures.minecraft.net",
                "https://textures.minecraft.net",
            )
        });
        let variant = match skin_entry
            .metadata
            .and_then(|m| m.model)
            .as_deref()
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("slim") => SkinVariant::Slim,
            _ => SkinVariant::Classic,
        };

        let normalized = self
            .download_and_normalize_online_skin(&skin_url, cancel)
            .await?;
        let avatar_png = render_skin_avatar_png(&normalized.rgba64, AVATAR_PREVIEW_SCALE)?;
        let front_png = render_skin_front_body_png(&normalized.rgba64, variant, BODY_PREVIEW_SCALE)?;
        let preview = SkinPreview {
            texture_base64: BASE64_STD.encode(&normalized.png_bytes),
            avatar_base64: BASE64_STD.encode(&avatar_png),
            preview_front_base64: BASE64_STD.encode(&front_png),
            variant,
            converted_from_legacy: normalized.converted_from_legacy,
        };

        Ok(PlayerSkinLookupResult {
            uuid: session.id,
            username: session.name,
            variant,
            skin_url,
            cape_url,
            preview,
        })
    }

    /// Downloads and validates a direct HTTPS skin PNG URL and returns its normalized `SkinPreview`.
    pub async fn preview_online_skin_url(
        &self,
        texture_url: &str,
        variant: SkinVariant,
        cancel: &CancellationToken,
    ) -> CoreResult<SkinPreview> {
        let normalized = self
            .download_and_normalize_online_skin(texture_url, cancel)
            .await?;
        let avatar_png = render_skin_avatar_png(&normalized.rgba64, AVATAR_PREVIEW_SCALE)?;
        let front_png = render_skin_front_body_png(&normalized.rgba64, variant, BODY_PREVIEW_SCALE)?;
        Ok(SkinPreview {
            texture_base64: BASE64_STD.encode(&normalized.png_bytes),
            avatar_base64: BASE64_STD.encode(&avatar_png),
            preview_front_base64: BASE64_STD.encode(&front_png),
            variant,
            converted_from_legacy: normalized.converted_from_legacy,
        })
    }

    /// Downloads an online skin PNG (HTTPS, <= 2 MB, 64x64 or auto-converted 64x32) and saves it into the local library.
    pub async fn import_online_skin_to_library(
        &self,
        name: &str,
        texture_url: &str,
        variant: SkinVariant,
        cancel: &CancellationToken,
    ) -> CoreResult<LocalSkinEntry> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(CoreError::validation(
                Some("name".to_string()),
                "skin name cannot be empty",
            ));
        }
        let normalized = self
            .download_and_normalize_online_skin(texture_url, cancel)
            .await?;
        self.save_normalized_skin_to_library(trimmed, &normalized, variant)
    }

    /// Downloads an online skin PNG, applies it directly to an MSA (Mojang upload) or Offline (local visual)
    /// account, and optionally saves a copy into the local skin library in a single operation.
    pub async fn apply_online_skin_to_account(
        &self,
        account_id: &str,
        texture_url: &str,
        variant: SkinVariant,
        save_to_library: bool,
        name: Option<&str>,
        cancel: &CancellationToken,
    ) -> CoreResult<OnlineSkinApplyResult> {
        let account = self.get_account(account_id)?;
        let normalized = self
            .download_and_normalize_online_skin(texture_url, cancel)
            .await?;

        let digest = hex::encode(Sha256::digest(&normalized.png_bytes));
        let staged_path = self.paths.skins_dir().join(format!("{digest}.png"));
        if !staged_path.exists() {
            write_bytes_atomic(&staged_path, &normalized.png_bytes)?;
        }

        let updated_account = match account.kind {
            AccountKind::Msa => {
                self.upload_skin(account_id, &staged_path, variant, cancel)
                    .await?
            }
            AccountKind::Offline => {
                self.set_offline_account_skin(account_id, Some(&staged_path), variant)?
            }
        };

        let saved_skin = if save_to_library {
            let label = name
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("Online Skin");
            Some(self.save_normalized_skin_to_library(label, &normalized, variant)?)
        } else {
            None
        };

        Ok(OnlineSkinApplyResult {
            account: updated_account,
            saved_skin,
        })
    }

    fn save_normalized_skin_to_library(
        &self,
        name: &str,
        normalized: &NormalizedSkin,
        variant: SkinVariant,
    ) -> CoreResult<LocalSkinEntry> {
        let sha256 = hex::encode(Sha256::digest(&normalized.png_bytes));
        let id = Ulid::new().to_string();
        let file_name = format!("{id}.png");
        let dest = self.skin_library_files_dir().join(&file_name);
        write_bytes_atomic(&dest, &normalized.png_bytes)?;

        let stored = StoredSkinEntry {
            id,
            name: name.to_string(),
            variant,
            file_name,
            sha256,
            converted_from_legacy: normalized.converted_from_legacy,
            created_at_utc: Utc::now().to_rfc3339(),
        };

        let _guard = self
            .accounts_lock
            .lock()
            .map_err(|_| CoreError::storage("accounts lock poisoned"))?;
        let mut entries = self.load_skin_library_unlocked()?;
        entries.push(stored.clone());
        self.save_skin_library_unlocked(&entries)?;

        let avatar_png = render_skin_avatar_png(&normalized.rgba64, AVATAR_PREVIEW_SCALE)?;
        let front_png = render_skin_front_body_png(&normalized.rgba64, variant, BODY_PREVIEW_SCALE)?;

        Ok(LocalSkinEntry {
            id: stored.id,
            name: stored.name,
            variant: stored.variant,
            file_path: dest.to_string_lossy().to_string(),
            sha256: stored.sha256,
            converted_from_legacy: stored.converted_from_legacy,
            created_at_utc: stored.created_at_utc,
            avatar_base64: BASE64_STD.encode(&avatar_png),
            preview_front_base64: BASE64_STD.encode(&front_png),
        })
    }
}

const MAX_ONLINE_SKIN_BYTES: usize = 2 * 1024 * 1024;

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum OnlineSkinSort {
    #[default]
    Popular,
    Latest,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct OnlineSkinSearchQuery {
    pub query: Option<String>,
    #[serde(default)]
    pub sort: OnlineSkinSort,
    pub after: Option<String>,
    pub limit: u32,
    #[serde(default = "default_true")]
    pub named_only: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct OnlineSkinSummary {
    pub uuid: String,
    pub short_id: Option<String>,
    pub name: Option<String>,
    pub texture_hash: String,
    pub texture_url: String,
    #[specta(type = f64)]
    pub timestamp_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct OnlineSkinSearchResponse {
    pub skins: Vec<OnlineSkinSummary>,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct OnlineSkinDetail {
    pub uuid: String,
    pub short_id: Option<String>,
    pub name: Option<String>,
    pub variant: SkinVariant,
    pub texture_hash: String,
    pub texture_url: String,
    pub tags: Vec<String>,
    #[specta(type = f64)]
    pub views: u64,
    pub preview: SkinPreview,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PlayerSkinLookupResult {
    pub uuid: String,
    pub username: String,
    pub variant: SkinVariant,
    pub skin_url: String,
    pub cape_url: Option<String>,
    pub preview: SkinPreview,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct OnlineSkinApplyResult {
    pub account: Account,
    pub saved_skin: Option<LocalSkinEntry>,
}

/// Validates an external skin download URL, strictly requiring `https://` in production.
pub fn validate_online_skin_url(raw_url: &str, allow_http_for_tests: bool) -> CoreResult<Url> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return Err(CoreError::validation(
            Some("textureUrl".to_string()),
            "skin URL cannot be empty",
        ));
    }
    let parsed = Url::parse(trimmed).map_err(|err| {
        CoreError::validation(
            Some("textureUrl".to_string()),
            format!("invalid skin URL '{trimmed}': {err}"),
        )
    })?;
    if parsed.host_str().is_none() {
        return Err(CoreError::validation(
            Some("textureUrl".to_string()),
            "skin URL must contain a valid host",
        ));
    }
    let allowed = if allow_http_for_tests {
        matches!(parsed.scheme(), "https" | "http")
    } else {
        parsed.scheme() == "https"
    };
    if !allowed {
        return Err(CoreError::validation(
            Some("textureUrl".to_string()),
            format!("skin URL must use https: {trimmed}"),
        ));
    }
    Ok(parsed)
}
