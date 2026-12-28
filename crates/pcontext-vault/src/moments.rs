//! Episodic memory stays in the encrypted vault database. Work instructions,
//! public search, ordinary review queues and conversation cursors never see it.
use super::VaultStore;
use crate::{
    crypto::{decrypt_aead, encrypt_aead},
    Result, VaultError,
};
use chrono::{DateTime, NaiveDate, Utc};
use image::{imageops::FilterType, metadata::Orientation, ImageFormat, ImageReader};
use pcontext_core::{validate_id, VaultAccess};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, io::Cursor};
use uuid::Uuid;
use zeroize::Zeroizing;

pub const PHOTO_LIMIT: usize = 8;
pub const PHOTO_BYTES: usize = 12 * 1024 * 1024;
pub const UPLOAD_BYTES: usize = 24 * 1024 * 1024;

pub(super) fn init(conn: &Connection) -> Result<()> {
    conn.execute_batch("
        PRAGMA foreign_keys=ON;
        CREATE TABLE IF NOT EXISTS personal_moments(
            id TEXT PRIMARY KEY, revision TEXT NOT NULL, scene TEXT NOT NULL,
            policy TEXT NOT NULL, status TEXT NOT NULL, sealed BLOB NOT NULL
        );
        CREATE TABLE IF NOT EXISTS moment_photos(
            id TEXT PRIMARY KEY, moment_id TEXT NOT NULL REFERENCES personal_moments(id) ON DELETE CASCADE,
            original BLOB NOT NULL, preview BLOB NOT NULL
        );
        CREATE INDEX IF NOT EXISTS photo_owner ON moment_photos(moment_id);")?;
    Ok(())
}

fn invalid(message: &str) -> VaultError {
    VaultError::InvalidInput(message.into())
}

#[derive(Default, Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum MomentKind {
    #[default]
    Everyday,
    Travel,
    Milestone,
    Photo,
    Recap,
}
#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct MomentBody {
    pub kind: MomentKind,
    pub title: String,
    /// Calendar precision is preserved, including an entirely unknown date.
    pub date: String,
    pub place: String,
    pub people: String,
    pub story: String,
    pub tags: Vec<String>,
}

pub fn valid_date(raw: &str) -> bool {
    if raw.is_empty() {
        return true;
    }
    if !raw.is_ascii() || raw.starts_with("0000") {
        return false;
    }
    let value = match raw.len() {
        4 => format!("{raw}-01-01"),
        7 => format!("{raw}-01"),
        10 => raw.to_owned(),
        _ => return false,
    };
    NaiveDate::parse_from_str(&value, "%Y-%m-%d").is_ok_and(|d| d.to_string() == value)
}

fn check(s: &str, n: usize) -> bool {
    s.chars().count() <= n
        && !s
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
}

impl MomentBody {
    pub fn normalize(&mut self) -> Result<()> {
        for field in [
            &mut self.title,
            &mut self.date,
            &mut self.place,
            &mut self.people,
            &mut self.story,
        ] {
            *field = field.trim().to_owned();
        }
        if !valid_date(&self.date) {
            return Err(invalid(
                "日期可留空，或填写有效的年、年月、年月日 / Use YYYY, YYYY-MM or YYYY-MM-DD.",
            ));
        }
        if self.title.is_empty()
            || !check(&self.title, 100)
            || !check(&self.place, 160)
            || !check(&self.people, 200)
            || !check(&self.story, 8000)
            || self.title.contains(['\n', '\r'])
            || self.place.contains(['\n', '\r'])
            || self.people.contains(['\n', '\r'])
        {
            return Err(invalid("请填写简短的标题，正文最多 8000 字 / Provide a short title. Keep the story under 8,000 characters."));
        }
        let mut tags = HashSet::new();
        for t in &mut self.tags {
            *t = t.trim().to_owned()
        }
        self.tags
            .retain(|t| !t.is_empty() && tags.insert(t.clone()));
        if self.tags.len() > 12
            || self
                .tags
                .iter()
                .any(|t| !check(t, 36) || t.contains(['\n', '\r']))
        {
            return Err(invalid(
                "标签最多 12 个，每个 36 字以内 / Use up to 12 short tags.",
            ));
        }
        Ok(())
    }
    pub fn matches(&self, query: &str) -> bool {
        let q = query.trim().to_lowercase();
        [
            &self.title,
            &self.date,
            &self.place,
            &self.people,
            &self.story,
        ]
        .into_iter()
        .chain(&self.tags)
        .any(|s| s.to_lowercase().contains(&q))
    }
}

#[derive(Default, Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct MomentOrigin {
    /// Set by the server. It is never a file path or model credential.
    pub source: String,
    pub model: String,
    pub quote: String,
    pub verified: bool,
    /// Local IDs of the memories that went into a saved retrospective.
    pub references: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Moment {
    pub id: String,
    pub revision: String,
    pub scene: String,
    pub policy: VaultAccess,
    pub pending: bool,
    pub body: MomentBody,
    pub origin: MomentOrigin,
    pub photos: Vec<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl Moment {
    pub fn new(scene: String, body: MomentBody, origin: MomentOrigin) -> Self {
        let now = Utc::now();
        Self {
            id: format!("life-{}", Uuid::new_v4().simple()),
            revision: String::new(),
            scene,
            policy: VaultAccess::Deny,
            pending: false,
            body,
            origin,
            photos: vec![],
            created_at: now,
            updated_at: now,
        }
    }
    fn status(&self) -> &'static str {
        if self.pending {
            "pending"
        } else {
            "saved"
        }
    }
    fn aad(&self) -> String {
        format!(
            "moment:v1:{}:{}:{}:{}:{}",
            self.id,
            self.revision,
            self.scene,
            self.policy,
            self.status()
        )
    }
}

pub struct PreparedPhoto {
    original: Zeroizing<Vec<u8>>,
    thumbnail: Zeroizing<Vec<u8>>,
    pub date: Option<String>,
}
pub fn photo_mime(data: &[u8]) -> Result<&'static str> {
    match image::guess_format(data) {
        Ok(ImageFormat::Png) => Ok("image/png"),
        Ok(ImageFormat::Jpeg) => Ok("image/jpeg"),
        Ok(ImageFormat::WebP) => Ok("image/webp"),
        _ => Err(invalid(
            "请选择 JPEG、PNG 或 WebP 照片 / Select a JPEG, PNG or WebP photo.",
        )),
    }
}

fn exif(data: &[u8]) -> (Option<String>, Option<Orientation>) {
    let Ok(exif) = exif::Reader::new().read_from_container(&mut Cursor::new(data)) else {
        return (None, None);
    };
    let orientation = exif
        .get_field(exif::Tag::Orientation, exif::In::PRIMARY)
        .and_then(|f| f.value.get_uint(0))
        .and_then(|v| Orientation::from_exif(u8::try_from(v).ok()?));
    let date = exif
        .get_field(exif::Tag::DateTimeOriginal, exif::In::PRIMARY)
        .and_then(|f| {
            let exif::Value::Ascii(values) = &f.value else {
                return None;
            };
            let day = std::str::from_utf8(values.first()?.get(..10)?)
                .ok()?
                .replace(':', "-");
            valid_date(&day).then_some(day)
        });
    (date, orientation)
}

pub fn capture_date(bytes: &[u8]) -> Result<Option<String>> {
    if bytes.len() > PHOTO_BYTES {
        return Err(invalid(
            "每张照片最多 12 MiB / Maximum photo size is 12 MiB.",
        ));
    }
    photo_mime(bytes)?;
    Ok(exif(bytes).0)
}

impl PreparedPhoto {
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self> {
        let original = Zeroizing::new(bytes);
        if original.len() > PHOTO_BYTES {
            return Err(invalid(
                "每张照片最多 12 MiB / Maximum photo size is 12 MiB.",
            ));
        }
        photo_mime(&original)?;
        let reader = || ImageReader::new(Cursor::new(original.as_slice())).with_guessed_format();
        let bad = || invalid("照片无法读取或尺寸过大 / Invalid or oversized photo.");
        let (w, h) = reader()?.into_dimensions().map_err(|_| bad())?;
        if w == 0 || h == 0 || w > 16384 || h > 16384 || u64::from(w) * u64::from(h) > 50_000_000 {
            return Err(bad());
        }
        let (date, orientation) = exif(&original);
        let mut image = reader()?.decode().map_err(|_| bad())?;
        if let Some(orientation) = orientation {
            image.apply_orientation(orientation);
        }
        let preview = if w.max(h) > 640 {
            image.resize(640, 640, FilterType::Triangle)
        } else {
            image
        };
        let mut thumbnail = Zeroizing::new(Vec::new());
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut *thumbnail, 83)
            .encode_image(&preview.to_rgb8())
            .map_err(|_| bad())?;
        Ok(Self {
            original,
            thumbnail,
            date,
        })
    }
}

type RawMoment = (String, String, String, String, String, Vec<u8>);
fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<RawMoment> {
    Ok((
        r.get(0)?,
        r.get(1)?,
        r.get(2)?,
        r.get(3)?,
        r.get(4)?,
        r.get(5)?,
    ))
}

impl VaultStore {
    fn decode_moment(&self, raw: RawMoment) -> Result<Moment> {
        let (id, rev, scene, policy, status, sealed) = raw;
        let aad = format!("moment:v1:{id}:{rev}:{scene}:{policy}:{status}");
        let plain = Zeroizing::new(decrypt_aead(&self.key, aad.as_bytes(), &sealed)?);
        let moment: Moment = serde_json::from_slice(&plain)?;
        if moment.aad() != aad || moment.id != id {
            return Err(VaultError::Changed);
        }
        Ok(moment)
    }
    pub fn moment(&self, id: &str) -> Result<Moment> {
        validate_id(id)?;
        let raw=self.conn.query_row(
            "SELECT id, revision, scene, policy, status, sealed FROM personal_moments WHERE id=?1",
            [id],row).optional()?.ok_or_else(||VaultError::ItemNotFound(id.into()))?;
        self.decode_moment(raw)
    }
    pub fn moments(&self) -> Result<Vec<Moment>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, revision, scene, policy, status, sealed FROM personal_moments")?;
        let mut rows = Vec::new();
        for raw in stmt.query_map([], row)? {
            rows.push(self.decode_moment(raw?)?);
        }
        rows.sort_by(|a, b| {
            b.body
                .date
                .cmp(&a.body.date)
                .then(b.created_at.cmp(&a.created_at))
        });
        Ok(rows)
    }

    /// Update needs the last revision. Keeping a photo requires proving it was
    /// present on the same memory. New bytes and removed photos commit together.
    pub fn save_moment(&self, mut m: Moment, photos: Vec<PreparedPhoto>) -> Result<Moment> {
        validate_id(&m.id)?;
        let store = self.owner()?;
        let _lock = store.lock("vault-write")?;
        store.validate_scenes(std::slice::from_ref(&m.scene))?;
        m.body.normalize()?;
        if m.photos.len() + photos.len() > PHOTO_LIMIT
            || photos.iter().map(|p| p.original.len()).sum::<usize>() > UPLOAD_BYTES
        {
            return Err(invalid("一次最多 8 张，新增照片总计不超过 24 MiB / Up to 8 photos and 24 MiB of new uploads."));
        }
        if !check(&m.origin.quote, 1600)
            || m.origin.references.len() > 30
            || !check(&m.origin.source, 128)
            || !check(&m.origin.model, 256)
        {
            return Err(invalid("Invalid source metadata"));
        }
        let tx = self.conn.unchecked_transaction()?;
        if m.revision.is_empty() {
            if !m.photos.is_empty() {
                return Err(invalid("Photo not owned by this memory"));
            }
            if self.conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM personal_moments WHERE id=?1)",
                [&m.id],
                |r| r.get::<_, bool>(0),
            )? {
                return Err(VaultError::Changed);
            }
            for id in &m.origin.references {
                let other = self.moment(id)?;
                if other.pending || other.body.kind == MomentKind::Recap {
                    return Err(VaultError::Changed);
                }
            }
            // Compare inside the transaction without a cleartext duplicate index.
            if self
                .moments()?
                .iter()
                .any(|other| other.body == m.body && photos.is_empty() && other.photos.is_empty())
            {
                return Err(VaultError::DuplicateMoment);
            }
            m.created_at = Utc::now();
        } else {
            let previous = self.moment(&m.id)?;
            if m.revision != previous.revision || (!previous.pending && m.pending) {
                return Err(VaultError::Changed);
            }
            m.created_at = previous.created_at;
            m.origin = previous.origin;
            if m.body != previous.body {
                m.origin.verified = false
            }
            if m.photos.iter().any(|p| !previous.photos.contains(p))
                || m.photos.iter().collect::<HashSet<_>>().len() != m.photos.len()
            {
                return Err(invalid("Photo not owned by this memory"));
            }
            for photo in previous.photos.iter().filter(|p| !m.photos.contains(p)) {
                tx.execute(
                    "DELETE FROM moment_photos WHERE id=?1 AND moment_id=?2",
                    params![photo, m.id],
                )?;
            }
        }
        if m.pending {
            m.policy = VaultAccess::Deny;
        }
        m.updated_at = Utc::now();
        m.revision = Uuid::new_v4().simple().to_string();
        let mut fresh = Vec::new();
        for photo in photos {
            let id = Uuid::new_v4().simple().to_string();
            m.photos.push(id.clone());
            fresh.push((id, photo));
        }
        let data = Zeroizing::new(serde_json::to_vec(&m)?);
        let sealed = encrypt_aead(&self.key, m.aad().as_bytes(), &data)?;
        tx.execute("INSERT INTO personal_moments(id,revision,scene,policy,status,sealed)
            VALUES(?1,?2,?3,?4,?5,?6) ON CONFLICT(id) DO UPDATE SET revision=excluded.revision,
            scene=excluded.scene, policy=excluded.policy,status=excluded.status,sealed=excluded.sealed",
            params![m.id,m.revision,m.scene,m.policy.to_string(),m.status(),sealed])?;
        for (id, photo) in fresh {
            let original = encrypt_aead(
                &self.key,
                format!("moment-photo:{}:{id}", m.id).as_bytes(),
                &photo.original,
            )?;
            let preview = encrypt_aead(
                &self.key,
                format!("moment-preview:{}:{id}", m.id).as_bytes(),
                &photo.thumbnail,
            )?;
            tx.execute(
                "INSERT INTO moment_photos(id,moment_id,original,preview) VALUES(?1,?2,?3,?4)",
                params![id, m.id, original, preview],
            )?;
        }
        tx.commit()?;
        Ok(m)
    }
    pub fn delete_moment(&self, id: &str, expected: &str) -> Result<()> {
        validate_id(id)?;
        let _lock = self.owner()?.lock("vault-write")?;
        if self.conn.execute(
            "DELETE FROM personal_moments WHERE id=?1 AND revision=?2",
            params![id, expected],
        )? != 1
        {
            return Err(VaultError::Changed);
        }
        Ok(())
    }
    pub fn moment_photo(&self, id: &str, photo: &str, thumb: bool) -> Result<Vec<u8>> {
        let m = self.moment(id)?;
        if !m.photos.iter().any(|p| p == photo) {
            return Err(VaultError::ItemNotFound(photo.into()));
        }
        let (query, part) = if thumb {
            (
                "SELECT preview FROM moment_photos WHERE moment_id=?1 AND id=?2",
                "preview",
            )
        } else {
            (
                "SELECT original FROM moment_photos WHERE moment_id=?1 AND id=?2",
                "photo",
            )
        };
        let bytes: Vec<u8> = self
            .conn
            .query_row(query, params![id, photo], |row| row.get(0))?;
        decrypt_aead(
            &self.key,
            format!("moment-{part}:{id}:{photo}").as_bytes(),
            &bytes,
        )
    }
    pub(crate) fn moment_counts(&self) -> Result<(usize, usize)> {
        Ok((
            self.conn
                .query_row("SELECT COUNT(*) FROM personal_moments", [], |r| r.get(0))?,
            self.conn
                .query_row("SELECT COUNT(*) FROM moment_photos", [], |r| r.get(0))?,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exif::{experimental::Writer, Field, In, Tag, Value};

    fn test_photo(date: &[u8]) -> Vec<u8> {
        let field = Field {
            tag: Tag::DateTimeOriginal,
            ifd_num: In::PRIMARY,
            value: Value::Ascii(vec![date.to_vec()]),
        };
        let orientation = Field {
            tag: Tag::Orientation,
            ifd_num: In::PRIMARY,
            value: Value::Short(vec![6]),
        };
        let mut writer = Writer::new();
        writer.push_field(&field);
        writer.push_field(&orientation);
        let mut data = Cursor::new(Vec::new());
        writer.write(&mut data, true).unwrap();
        let bytes = data.into_inner();
        let mut source = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut source)
            .encode_image(&image::RgbImage::new(40, 20))
            .unwrap();
        let mut jpeg = vec![0xff, 0xd8, 0xff, 0xe1];
        jpeg.extend(((bytes.len() + 8) as u16).to_be_bytes());
        jpeg.extend(b"Exif\0\0");
        jpeg.extend(bytes);
        jpeg.extend_from_slice(&source[2..]);
        jpeg
    }

    #[test]
    fn exif_is_an_optional_hint_and_preview_is_oriented_without_metadata() {
        let jpeg = test_photo(b"2024:02:29 06:14:02");
        assert_eq!(capture_date(&jpeg).unwrap().as_deref(), Some("2024-02-29"));
        let photo = PreparedPhoto::from_bytes(jpeg.clone()).unwrap();
        assert_eq!(photo.original.as_slice(), jpeg);
        assert_eq!(photo.date.as_deref(), Some("2024-02-29"));
        assert_eq!(exif(&photo.thumbnail), (None, None));
        let preview = ImageReader::new(Cursor::new(photo.thumbnail.as_slice()))
            .with_guessed_format()
            .unwrap();
        assert_eq!(preview.into_dimensions().unwrap(), (20, 40));
        assert!(capture_date(&test_photo(b"2025:02:29 06:14:02"))
            .unwrap()
            .is_none());
    }

    #[test]
    fn invalid_or_oversize_uploads_are_refused() {
        assert!(PreparedPhoto::from_bytes(vec![0xff, 0xd8, 0xff, 0xd9]).is_err());
        assert!(PreparedPhoto::from_bytes(vec![0; PHOTO_BYTES + 1]).is_err());
        assert!(photo_mime(b"<svg></svg>").is_err());
    }
}
