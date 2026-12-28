//! Artifact Repository — 受控媒体落盘、去重和读取。

use monolith_domain::Artifact;
use sha2::{Digest, Sha256};
use sqlx::{sqlite::SqlitePool, Row};
use std::path::{Path, PathBuf};
use uuid::Uuid;

const MAX_ARTIFACT_BYTES: u64 = 25 * 1024 * 1024;
const MAX_MEDIA_PIXELS: u64 = 100_000_000;
const MAX_AUDIO_DURATION_MS: u64 = 2 * 60 * 60 * 1000;

#[derive(Clone)]
pub struct ArtifactRepository {
    pool: SqlitePool,
    root: PathBuf,
}

impl ArtifactRepository {
    pub fn new(pool: SqlitePool, root: impl Into<PathBuf>) -> Self {
        Self {
            pool,
            root: root.into(),
        }
    }

    pub async fn ingest_file(
        &self,
        path: &Path,
        workspace_id: Option<Uuid>,
    ) -> anyhow::Result<Artifact> {
        self.ingest_file_with_retention(path, workspace_id, None)
            .await
    }

    pub async fn ingest_file_with_retention(
        &self,
        path: &Path,
        workspace_id: Option<Uuid>,
        retention_until_ms: Option<i64>,
    ) -> anyhow::Result<Artifact> {
        let metadata = std::fs::metadata(path)?;
        if !metadata.is_file() {
            anyhow::bail!("artifact path is not a regular file");
        }
        if metadata.len() > MAX_ARTIFACT_BYTES {
            anyhow::bail!(
                "artifact exceeds the {} MiB limit",
                MAX_ARTIFACT_BYTES / 1024 / 1024
            );
        }
        let bytes = std::fs::read(path)?;
        self.ingest_bytes_with_retention(
            &bytes,
            workspace_id,
            path.file_name().and_then(|v| v.to_str()),
            None,
            retention_until_ms,
        )
        .await
    }

    pub async fn ingest_bytes(
        &self,
        bytes: &[u8],
        workspace_id: Option<Uuid>,
        filename: Option<&str>,
        mime_hint: Option<&str>,
    ) -> anyhow::Result<Artifact> {
        self.ingest_bytes_with_retention(bytes, workspace_id, filename, mime_hint, None)
            .await
    }

    pub async fn ingest_bytes_with_retention(
        &self,
        bytes: &[u8],
        workspace_id: Option<Uuid>,
        filename: Option<&str>,
        mime_hint: Option<&str>,
        retention_until_ms: Option<i64>,
    ) -> anyhow::Result<Artifact> {
        if bytes.is_empty() {
            anyhow::bail!("artifact is empty");
        }
        if bytes.len() as u64 > MAX_ARTIFACT_BYTES {
            anyhow::bail!(
                "artifact exceeds the {} MiB limit",
                MAX_ARTIFACT_BYTES / 1024 / 1024
            );
        }

        let mime_type = sniff_mime(bytes, filename, mime_hint);
        validate_media_limits(bytes, &mime_type)?;
        let mut hasher = Sha256::new();
        hasher.update(bytes);
        let sha256 = format!("{:x}", hasher.finalize());

        if let Some(existing) =
            sqlx::query("SELECT * FROM artifacts WHERE sha256 = ? AND size_bytes = ? LIMIT 1")
                .bind(&sha256)
                .bind(bytes.len() as i64)
                .fetch_optional(&self.pool)
                .await?
        {
            if retention_until_ms.is_some() {
                let existing_id = existing.try_get::<String, _>("id")?;
                sqlx::query(
                    "UPDATE artifacts SET retention_until_ms = CASE\n                     WHEN retention_until_ms IS NULL THEN ?\n                     WHEN ? < retention_until_ms THEN ?\n                     ELSE retention_until_ms END\n                     WHERE id = ?",
                )
                .bind(retention_until_ms)
                .bind(retention_until_ms)
                .bind(retention_until_ms)
                .bind(&existing_id)
                .execute(&self.pool)
                .await?;
                return self
                    .get(Uuid::parse_str(&existing_id)?)
                    .await?
                    .ok_or_else(|| anyhow::anyhow!("deduplicated artifact disappeared"));
            }
            return row_to_artifact(&existing);
        }

        std::fs::create_dir_all(&self.root)?;
        let id = Uuid::now_v7();
        let storage_path = self.root.join(format!("{}.bin", id));
        std::fs::write(&storage_path, bytes)?;
        let now = chrono::Utc::now().timestamp_millis();

        let result = sqlx::query(
            "INSERT INTO artifacts (id, workspace_id, sha256, mime_type, size_bytes, storage_path, created_at_ms, retention_until_ms) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(id.to_string())
        .bind(workspace_id.map(|v| v.to_string()))
        .bind(&sha256)
        .bind(&mime_type)
        .bind(bytes.len() as i64)
        .bind(storage_path.to_string_lossy().to_string())
        .bind(now)
        .bind(retention_until_ms)
        .execute(&self.pool)
        .await;

        if let Err(error) = result {
            let _ = std::fs::remove_file(&storage_path);
            return Err(error.into());
        }

        Ok(Artifact {
            id,
            workspace_id,
            sha256,
            mime_type,
            size_bytes: bytes.len() as u64,
            storage_path: storage_path.to_string_lossy().to_string(),
            created_at_ms: now,
            retention_until_ms,
        })
    }

    pub async fn get(&self, id: Uuid) -> anyhow::Result<Option<Artifact>> {
        let row = sqlx::query("SELECT * FROM artifacts WHERE id = ?")
            .bind(id.to_string())
            .fetch_optional(&self.pool)
            .await?;
        row.map(|r| row_to_artifact(&r)).transpose()
    }

    pub async fn read_bytes(&self, id: Uuid) -> anyhow::Result<(Artifact, Vec<u8>)> {
        let artifact = self
            .get(id)
            .await?
            .ok_or_else(|| anyhow::anyhow!("artifact not found"))?;
        let root = std::fs::canonicalize(&self.root)?;
        let path = std::fs::canonicalize(&artifact.storage_path)?;
        if !path.starts_with(&root) {
            anyhow::bail!("artifact storage path escaped the artifact directory");
        }
        let bytes = std::fs::read(path)?;
        if bytes.len() as u64 > MAX_ARTIFACT_BYTES {
            anyhow::bail!("stored artifact exceeds the size limit");
        }
        if bytes.len() as u64 != artifact.size_bytes {
            anyhow::bail!("stored artifact size does not match its metadata");
        }
        let mut hasher = Sha256::new();
        hasher.update(&bytes);
        let actual_sha256 = format!("{:x}", hasher.finalize());
        if actual_sha256 != artifact.sha256 {
            anyhow::bail!("stored artifact integrity check failed");
        }
        Ok((artifact, bytes))
    }

    pub async fn delete(&self, id: Uuid) -> anyhow::Result<()> {
        if let Some(artifact) = self.get(id).await? {
            let _ = std::fs::remove_file(&artifact.storage_path);
            sqlx::query("DELETE FROM artifacts WHERE id = ?")
                .bind(id.to_string())
                .execute(&self.pool)
                .await?;
        }
        Ok(())
    }

    pub async fn set_retention(
        &self,
        id: Uuid,
        retention_until_ms: Option<i64>,
    ) -> anyhow::Result<()> {
        sqlx::query("UPDATE artifacts SET retention_until_ms = ? WHERE id = ?")
            .bind(retention_until_ms)
            .bind(id.to_string())
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Remove expired artifacts which are no longer referenced by message parts.
    /// Explicit deletion remains available for referenced artifacts through `delete`.
    pub async fn cleanup_expired(&self, now_ms: i64) -> anyhow::Result<u64> {
        let rows = sqlx::query(
            "SELECT id, storage_path FROM artifacts\n             WHERE retention_until_ms IS NOT NULL AND retention_until_ms <= ?\n               AND NOT EXISTS (SELECT 1 FROM item_parts WHERE item_parts.artifact_id = artifacts.id)",
        )
        .bind(now_ms)
        .fetch_all(&self.pool)
        .await?;
        let mut deleted = 0_u64;
        for row in rows {
            let id: String = row.try_get("id")?;
            let path: String = row.try_get("storage_path")?;
            let _ = std::fs::remove_file(path);
            deleted += sqlx::query("DELETE FROM artifacts WHERE id = ?")
                .bind(id)
                .execute(&self.pool)
                .await?
                .rows_affected();
        }
        Ok(deleted)
    }
}

fn row_to_artifact(row: &sqlx::sqlite::SqliteRow) -> anyhow::Result<Artifact> {
    Ok(Artifact {
        id: Uuid::parse_str(row.try_get::<String, _>("id")?.as_str())?,
        workspace_id: row
            .try_get::<Option<String>, _>("workspace_id")?
            .map(|v| Uuid::parse_str(&v))
            .transpose()?,
        sha256: row.try_get("sha256")?,
        mime_type: row.try_get("mime_type")?,
        size_bytes: row.try_get::<i64, _>("size_bytes")? as u64,
        storage_path: row.try_get("storage_path")?,
        created_at_ms: row.try_get("created_at_ms")?,
        retention_until_ms: row.try_get("retention_until_ms").unwrap_or(None),
    })
}

fn sniff_mime(bytes: &[u8], filename: Option<&str>, hint: Option<&str>) -> String {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return "image/png".to_string();
    }
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        return "image/jpeg".to_string();
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return "image/gif".to_string();
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return "image/webp".to_string();
    }
    if bytes.starts_with(b"%PDF-") {
        return "application/pdf".to_string();
    }
    if bytes.starts_with(b"RIFF") && bytes.len() >= 12 && &bytes[8..12] == b"WAVE" {
        return "audio/wav".to_string();
    }
    if bytes.starts_with(b"ID3") || bytes.starts_with(&[0xff, 0xfb]) {
        return "audio/mpeg".to_string();
    }
    if bytes.starts_with(b"OggS") {
        return "audio/ogg".to_string();
    }
    if bytes.starts_with(b"fLaC") {
        return "audio/flac".to_string();
    }
    if bytes.len() >= 4 && bytes.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]) {
        return "audio/webm".to_string();
    }
    if let Some(hint) = hint.filter(|v| !v.trim().is_empty()) {
        let normalized = hint
            .split(';')
            .next()
            .unwrap_or(hint)
            .trim()
            .to_ascii_lowercase();
        // A caller-supplied hint may label opaque files, but it must not
        // promote bytes into an image/audio provider payload without a known
        // media signature.
        if normalized.starts_with("image/") || normalized.starts_with("audio/") {
            return "application/octet-stream".to_string();
        }
        return normalized;
    }
    let extension = filename
        .and_then(|v| Path::new(v).extension())
        .and_then(|v| v.to_str())
        .map(|v| v.to_ascii_lowercase());
    match extension.as_deref() {
        Some("png") => return "image/png".to_string(),
        Some("jpg") | Some("jpeg") => return "image/jpeg".to_string(),
        Some("gif") => return "image/gif".to_string(),
        Some("webp") => return "image/webp".to_string(),
        Some("wav") => return "audio/wav".to_string(),
        Some("mp3") => return "audio/mpeg".to_string(),
        Some("m4a") => return "audio/mp4".to_string(),
        _ => {}
    }
    // 文本附件不能退化成 octet-stream，否则模型会以「二进制不可读」拒绝
    // 处理。内容嗅探是决定性条件（防止二进制改名 .txt），扩展名只细分类型。
    if looks_like_utf8_text(bytes) {
        return text_mime_for_extension(extension.as_deref()).to_string();
    }
    "application/octet-stream".to_string()
}

/// UTF-8 BOM（U+FEFF 的 UTF-8 编码）。
pub const UTF8_BOM: &[u8] = &[0xEF, 0xBB, 0xBF];

/// 剥除开头的 UTF-8 BOM（若存在）。
pub fn strip_utf8_bom(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(UTF8_BOM).unwrap_or(bytes)
}

/// 轻量文本嗅探：整体是合法 UTF-8（允许带 BOM）且不含 NUL 字节。
/// 真实二进制几乎必然含 NUL 或非法 UTF-8 序列，不会被误判为文本。
pub fn looks_like_utf8_text(bytes: &[u8]) -> bool {
    !bytes.contains(&0) && std::str::from_utf8(strip_utf8_bom(bytes)).is_ok()
}

/// 已通过文本嗅探的内容按扩展名细分 mime；未知或缺失扩展名回退 text/plain
/// （覆盖 txt/rs/ts/tsx/js/jsx/py/toml/yaml/yml/log/sh/ps1 等所有代码/配置类）。
fn text_mime_for_extension(extension: Option<&str>) -> &'static str {
    match extension {
        Some("json") => "application/json",
        Some("md" | "markdown") => "text/markdown",
        Some("html" | "htm") => "text/html",
        Some("css") => "text/css",
        Some("csv") => "text/csv",
        Some("xml") => "text/xml",
        _ => "text/plain",
    }
}

fn validate_media_limits(bytes: &[u8], mime_type: &str) -> anyhow::Result<()> {
    // Do not ingest compressed containers whose expansion ratio cannot be
    // bounded by this lightweight artifact store. Media must be decoded by a
    // dedicated sandboxed worker instead of the desktop process.
    if bytes.starts_with(b"PK\x03\x04")
        || bytes.starts_with(&[0x1f, 0x8b])
        || bytes.starts_with(&[0x37, 0x7a, 0xbc, 0xaf, 0x27, 0x1c])
        || bytes.starts_with(b"Rar!\x1a\x07")
    {
        anyhow::bail!("compressed archives are not accepted as media artifacts");
    }

    if mime_type.starts_with("image/") {
        if let Some((width, height)) = image_dimensions(bytes, mime_type) {
            let pixels = (width as u64).saturating_mul(height as u64);
            if pixels > MAX_MEDIA_PIXELS {
                anyhow::bail!("image exceeds the {} pixel limit", MAX_MEDIA_PIXELS);
            }
        }
    }
    if mime_type == "audio/wav" {
        if let Some(duration_ms) = wav_duration_ms(bytes) {
            if duration_ms > MAX_AUDIO_DURATION_MS {
                anyhow::bail!(
                    "audio exceeds the {} minute duration limit",
                    MAX_AUDIO_DURATION_MS / 60_000
                );
            }
        }
    }
    Ok(())
}

fn image_dimensions(bytes: &[u8], mime_type: &str) -> Option<(u32, u32)> {
    match mime_type {
        "image/png" if bytes.len() >= 24 => Some((
            u32::from_be_bytes(bytes[16..20].try_into().ok()?),
            u32::from_be_bytes(bytes[20..24].try_into().ok()?),
        )),
        "image/gif" if bytes.len() >= 10 => Some((
            u16::from_le_bytes(bytes[6..8].try_into().ok()?) as u32,
            u16::from_le_bytes(bytes[8..10].try_into().ok()?) as u32,
        )),
        "image/webp" if bytes.len() >= 30 && &bytes[12..16] == b"VP8X" => Some((
            1 + u32::from_le_bytes([bytes[24], bytes[25], bytes[26], 0]),
            1 + u32::from_le_bytes([bytes[27], bytes[28], bytes[29], 0]),
        )),
        "image/jpeg" => jpeg_dimensions(bytes),
        _ => None,
    }
}

fn jpeg_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 4 || !bytes.starts_with(&[0xff, 0xd8]) {
        return None;
    }
    let mut offset = 2usize;
    while offset + 3 < bytes.len() {
        if bytes[offset] != 0xff {
            offset += 1;
            continue;
        }
        while offset < bytes.len() && bytes[offset] == 0xff {
            offset += 1;
        }
        let marker = *bytes.get(offset)?;
        offset += 1;
        if matches!(marker, 0xd8 | 0xd9 | 0x01) || (0xd0..=0xd7).contains(&marker) {
            continue;
        }
        let length = u16::from_be_bytes([*bytes.get(offset)?, *bytes.get(offset + 1)?]) as usize;
        if length < 2 || offset + length > bytes.len() {
            return None;
        }
        let is_sof = matches!(
            marker,
            0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf
        );
        if is_sof && length >= 7 {
            let height = u16::from_be_bytes([bytes[offset + 3], bytes[offset + 4]]) as u32;
            let width = u16::from_be_bytes([bytes[offset + 5], bytes[offset + 6]]) as u32;
            return Some((width, height));
        }
        offset += length;
    }
    None
}

fn wav_duration_ms(bytes: &[u8]) -> Option<u64> {
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return None;
    }
    let byte_rate = u32::from_le_bytes(bytes[28..32].try_into().ok()?) as u64;
    if byte_rate == 0 {
        return None;
    }
    let mut offset = 12usize;
    while offset + 8 <= bytes.len() {
        let size = u32::from_le_bytes(bytes[offset + 4..offset + 8].try_into().ok()?) as usize;
        if &bytes[offset..offset + 4] == b"data" {
            return Some((size as u64).saturating_mul(1000) / byte_rate);
        }
        offset = offset.saturating_add(8 + size + (size % 2));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::migration::MIGRATOR;
    use sqlx::sqlite::SqlitePoolOptions;

    #[tokio::test]
    async fn artifact_round_trip_verifies_hash_and_size() {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        MIGRATOR.run(&pool).await.unwrap();
        let root = std::env::temp_dir().join(format!("monolith-artifact-test-{}", Uuid::now_v7()));
        let repository = ArtifactRepository::new(pool, &root);
        let bytes = b"\x89PNG\r\n\x1a\nmonolith";
        let artifact = repository
            .ingest_bytes(bytes, None, Some("screen.png"), None)
            .await
            .unwrap();
        let (_, round_trip) = repository.read_bytes(artifact.id).await.unwrap();
        assert_eq!(round_trip, bytes);
        repository.delete(artifact.id).await.unwrap();
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn artifact_tampering_is_rejected_on_read() {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        MIGRATOR.run(&pool).await.unwrap();
        let root =
            std::env::temp_dir().join(format!("monolith-artifact-tamper-{}", Uuid::now_v7()));
        let repository = ArtifactRepository::new(pool, &root);
        let artifact = repository
            .ingest_bytes(b"original", None, Some("note.txt"), None)
            .await
            .unwrap();
        std::fs::write(&artifact.storage_path, b"tampered").unwrap();
        assert!(repository.read_bytes(artifact.id).await.is_err());
        let oversized = vec![0_u8; (MAX_ARTIFACT_BYTES + 1) as usize];
        assert!(repository
            .ingest_bytes(&oversized, None, Some("large.bin"), None)
            .await
            .is_err());
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn storage_write_failure_does_not_leave_a_database_row() {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        MIGRATOR.run(&pool).await.unwrap();
        let root = std::env::temp_dir().join(format!("monolith-artifact-file-{}", Uuid::now_v7()));
        std::fs::write(&root, b"a file, not a directory").unwrap();
        let repository = ArtifactRepository::new(pool.clone(), &root);
        assert!(repository
            .ingest_bytes(b"payload", None, Some("payload.txt"), None)
            .await
            .is_err());
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM artifacts")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 0);
        let _ = std::fs::remove_file(root);
    }

    #[test]
    fn sniff_mime_promotes_text_content_instead_of_octet_stream() {
        // 真机缺陷场景：带 UTF-8 BOM 的普通 txt
        assert_eq!(
            sniff_mime(b"\xEF\xBB\xBFhello attachment", Some("hello.txt"), None),
            "text/plain"
        );
        // 代码/配置类扩展名
        assert_eq!(
            sniff_mime(b"fn main() {}", Some("main.rs"), None),
            "text/plain"
        );
        assert_eq!(
            sniff_mime(b"key = \"value\"", Some("Cargo.toml"), None),
            "text/plain"
        );
        // json 细分为 application/json
        assert_eq!(
            sniff_mime(br#"{"a":1}"#, Some("data.json"), None),
            "application/json"
        );
        // 无扩展名但内容是 UTF-8 文本
        assert_eq!(
            sniff_mime("构建说明 build notes".as_bytes(), Some("Makefile"), None),
            "text/plain"
        );
    }

    #[test]
    fn sniff_mime_keeps_real_binaries_as_octet_stream() {
        // 含 NUL 的真实二进制
        assert_eq!(
            sniff_mime(&[0x00, 0x01, 0x02, 0x03], Some("data.bin"), None),
            "application/octet-stream"
        );
        // 二进制改名 .txt 不被误判（UTF-16LE BOM 内容含 NUL）
        assert_eq!(
            sniff_mime(&[0xFF, 0xFE, 0x41, 0x00], Some("fake.txt"), None),
            "application/octet-stream"
        );
        // 非法 UTF-8 序列同样保持二进制
        assert_eq!(
            sniff_mime(&[0xC3, 0x28, 0xA0, 0xA1], Some("junk.dat"), None),
            "application/octet-stream"
        );
        // 媒体签名与媒体扩展名优先级不受文本嗅探影响
        assert_eq!(
            sniff_mime(b"\x89PNG\r\n\x1a\nrest", Some("shot.txt"), None),
            "image/png"
        );
    }

    #[test]
    fn media_limits_reject_archives_and_oversized_png_dimensions() {
        assert!(validate_media_limits(b"PK\x03\x04archive", "application/zip").is_err());
        let mut png = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
        png.extend_from_slice(&[0, 0, 0, 13, b'I', b'H', b'D', b'R']);
        png.extend_from_slice(&100_001u32.to_be_bytes());
        png.extend_from_slice(&100_001u32.to_be_bytes());
        assert!(validate_media_limits(&png, "image/png").is_err());

        let mut jpeg = vec![0xff, 0xd8, 0xff, 0xc0, 0, 7, 8];
        jpeg.extend_from_slice(&65_000u16.to_be_bytes());
        jpeg.extend_from_slice(&65_000u16.to_be_bytes());
        jpeg.push(1);
        assert!(validate_media_limits(&jpeg, "image/jpeg").is_err());
    }
}
