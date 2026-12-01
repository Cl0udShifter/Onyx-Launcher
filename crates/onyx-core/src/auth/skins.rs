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

    /// Returns visual preview data (`SkinPreview` + cape previews) for any MSA or Offline account.
    pub async fn get_account_visuals(
        &self,
        account_id: &str,
        cancel: &CancellationToken,
    ) -> CoreResult<AccountProfileVisuals> {
        let account = self.get_account(account_id)?;
        let skin_preview = match account.skin_path.as_deref() {
            Some(path) => std::fs::read(path)
                .ok()
                .and_then(|bytes| build_skin_preview_from_bytes(&bytes, account.skin_variant).ok()),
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
}
