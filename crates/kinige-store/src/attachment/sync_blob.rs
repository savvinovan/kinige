//! Stage encrypted transport data separately from local media. A downloaded file becomes visible only after verification.

use super::copy::{io_error, open_regular};
use super::decode::probe_image;
use super::{create_private, make_dir, sync_dir};
use crate::error::{read_err, write_err};
use crate::{Store, StoreError};
use kinige_crypto::blob::{blob_ciphertext_size, open_blob_to, seal_blob_from};
use kinige_crypto::secret::BlobKey;
use kinige_domain::attachment::{
    AttachmentKind, ImageFormat, MAX_FILE_BYTES, hex_lower, is_hex64, is_uuid_v7, stored_ext,
};
use kinige_domain::hlc::is_uuid_v4;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// The remote id and encrypted size implied by a stored attachment's authenticated metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncBlob {
    pub(super) attachment_id: String,
    pub remote_id: Uuid,
    pub ciphertext_size: u64,
}

struct Material {
    attachment: SyncBlob,
    file_name: Option<String>,
    byte_size: u64,
    sha256: String,
    key: BlobKey,
    filename: String,
    kind: AttachmentKind,
    mime: String,
    stamp: String,
}

impl Store {
    /// Visit live remote attachments without a local file, in stable order.
    pub fn next_sync_download(&self, after: &str) -> Result<Option<String>, StoreError> {
        self.read(|conn| {
            conn.query_row(
                "SELECT a.id FROM attachment a JOIN message m ON m.id = a.message_id \
                 LEFT JOIN attachment_local l ON l.attachment_id = a.id \
                 WHERE a.id > ?1 AND a.server_known = 1 AND a.deleted_at IS NULL AND m.deleted_at IS NULL \
                 AND COALESCE(l.state, 'missing') != 'local' ORDER BY a.id LIMIT 1",
                [after],
                |row| row.get(0),
            )
            .optional()
            .map_err(read_err)
        })
    }

    /// Resolves an attachment to the current blob identity. A later install rechecks it against the writer.
    pub fn sync_blob(&self, attachment_id: &str) -> Result<SyncBlob, StoreError> {
        Ok(self
            .read(|conn| material(conn, attachment_id, false))?
            .attachment)
    }

    /// Resolves a live or soft-deleted attachment for an already-queued upload.
    pub fn sync_blob_for_upload(&self, attachment_id: &str) -> Result<SyncBlob, StoreError> {
        Ok(self
            .read(|conn| material(conn, attachment_id, true))?
            .attachment)
    }

    /// Drops an unacked attachment upsert whose local row is gone or now references another blob.
    pub fn discard_obsolete_attachment_upsert(
        &self,
        op_id: &str,
        attachment_id: &str,
        expected_remote_id: Uuid,
    ) -> Result<bool, StoreError> {
        let (op_id, attachment_id) = (op_id.to_string(), attachment_id.to_string());
        self.write(move |conn| {
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(write_err)?;
            let obsolete = match material(&tx, &attachment_id, true) {
                Ok(current) => current.attachment.remote_id != expected_remote_id,
                Err(StoreError::AttachmentNotFound) => true,
                Err(error) => return Err(error),
            };
            if !obsolete {
                return Ok(false);
            }
            let deleted = tx
                .execute(
                    "DELETE FROM change_outbox WHERE op_id = ?1 AND entity = 'attachment' \
                     AND entity_id = ?2 AND kind = 'upsert' AND acked_seq IS NULL",
                    (&op_id, &attachment_id),
                )
                .map_err(write_err)?;
            tx.commit().map_err(write_err)?;
            Ok(deleted > 0)
        })
    }

    /// The upload spool is stable across restarts. The second value says whether a saved spool already existed.
    pub fn prepare_sync_blob_upload(&self, blob: &SyncBlob) -> Result<(PathBuf, bool), StoreError> {
        let material = self.read(|conn| material(conn, &blob.attachment_id, true))?;
        if material.attachment != *blob {
            return Err(StoreError::AttachmentNotFound);
        }
        let dirs = self.dirs();
        let spool = self.data_dir().join("sync-blobs");
        make_dir(&spool).map_err(io_error)?;
        let target = spool.join(blob.remote_id.hyphenated().to_string());
        if target.exists() {
            return Ok((check_spool(target, blob.ciphertext_size)?, true));
        }
        let source = material
            .file_name
            .as_deref()
            .and_then(|name| dirs.stored(name))
            .ok_or(StoreError::AttachmentUnreadable)?;
        let mut reader = Hashed::new(open_regular(&source)?);
        let (temp, mut ciphertext) = Staging::create(&dirs.tmp())?;
        seal_blob_from(
            &mut reader,
            &mut ciphertext,
            material.byte_size,
            &material.key,
        )
        .map_err(blob_error)?;
        if reader.finish() != material.sha256 {
            return Err(StoreError::AttachmentUnreadable);
        }
        ciphertext.sync_all().map_err(io_error)?;
        drop(ciphertext);
        let reused = match fs::hard_link(&temp.0, &target) {
            Ok(()) => {
                sync_dir(&spool);
                false
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => true,
            Err(error) => return Err(io_error(error)),
        };
        Ok((check_spool(target, blob.ciphertext_size)?, reused))
    }

    /// Publication is immutable. Release the local encrypted spool after the server confirms it.
    pub fn forget_sync_blob_spool(&self, remote_id: Uuid) {
        let spool = self
            .data_dir()
            .join("sync-blobs")
            .join(remote_id.hyphenated().to_string());
        let _ = fs::remove_file(spool);
    }

    /// Decrypt, check the length, SHA-256, and renderable image type, then install in one writer job.
    pub fn install_sync_blob(
        &self,
        blob: &SyncBlob,
        ciphertext: impl Read,
    ) -> Result<(), StoreError> {
        let current = self.read(|conn| material(conn, &blob.attachment_id, false))?;
        if current.attachment != *blob {
            return Err(StoreError::AttachmentNotFound);
        }
        let dirs = self.dirs();
        let (stage, file) = Staging::create(&dirs.tmp())?;
        let mut plaintext = Hashed::new(file);
        open_blob_to(ciphertext, &mut plaintext, current.byte_size, &current.key)
            .map_err(blob_error)?;
        plaintext.stream.sync_all().map_err(io_error)?;
        if plaintext.finish() != current.sha256 {
            return Err(StoreError::AttachmentUnreadable);
        }
        let image = probe_image(&stage.0);
        if current.kind == AttachmentKind::Image
            && !matches!((image.as_ref(), ImageFormat::from_mime(&current.mime)), (Some(image), Some(mime)) if image.format == mime)
        {
            return Err(StoreError::AttachmentUnreadable);
        }
        let ext = stored_ext(&current.filename, image.map(|image| image.format));
        let file_name = format!("{}.{ext}", Uuid::new_v4());
        let destination = dirs
            .stored(&file_name)
            .ok_or(StoreError::AttachmentUnreadable)?;
        self.write(move |conn| {
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(write_err)?;
            let current_stamp = tx
                .query_row(
                    "SELECT json_extract(hlc_json, '$.core.h') FROM attachment \
                     WHERE id = ?1 AND deleted_at IS NULL",
                    [&current.attachment.attachment_id],
                    |row| row.get::<_, String>(0),
                )
                .optional()
                .map_err(write_err)?;
            if current_stamp.as_deref() != Some(&current.stamp) {
                return Err(StoreError::AttachmentNotFound);
            }
            let id = &current.attachment.attachment_id;
            tx.execute(
                "INSERT INTO attachment_local (attachment_id, state, file_name, waveform) VALUES (?1, 'local', ?2, NULL) \
                 ON CONFLICT(attachment_id) DO UPDATE SET state = 'local', file_name = excluded.file_name, waveform = NULL",
                (id, file_name),
            ).map_err(write_err)?;
            if let Some((chat, date)) = tx.query_row(
                "SELECT m.chat_id, m.journal_date FROM message m JOIN attachment a ON a.message_id = m.id WHERE a.id = ?1",
                [id],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
            ).optional().map_err(write_err)? {
                crate::send::mark_dirty(&tx, &chat, &date).map_err(write_err)?;
            }
            // A committed row can only point to a complete file. A crash before the commit can leave an orphan.
            fs::rename(&stage.0, &destination).map_err(io_error)?;
            sync_dir(&dirs.attachments());
            let outcome = tx.commit().map_err(write_err);
            if outcome.is_err() {
                let _ = fs::remove_file(&destination);
            }
            outcome
        })?;
        self.wake_mirror();
        Ok(())
    }
}

fn material(
    conn: &Connection,
    attachment_id: &str,
    include_deleted: bool,
) -> Result<Material, StoreError> {
    if !is_uuid_v4(attachment_id) {
        return Err(StoreError::AttachmentNotFound);
    }
    let query = if include_deleted {
        "SELECT a.remote_blob_id, a.byte_size, a.sha256, a.blob_key, a.filename, a.kind, a.mime, \
         json_extract(a.hlc_json, '$.core.h'), l.file_name FROM attachment a LEFT JOIN attachment_local l \
         ON a.id = l.attachment_id AND l.state = 'local' WHERE a.id = ?1"
    } else {
        "SELECT a.remote_blob_id, a.byte_size, a.sha256, a.blob_key, a.filename, a.kind, a.mime, \
         json_extract(a.hlc_json, '$.core.h'), l.file_name FROM attachment a LEFT JOIN attachment_local l \
         ON a.id = l.attachment_id AND l.state = 'local' WHERE a.id = ?1 AND a.deleted_at IS NULL"
    };
    let row = conn
        .query_row(query, [attachment_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, String>(2)?,
                BlobKey::from_lower_hex(row.get_ref(3)?.as_str()?.as_bytes()),
                row.get(4)?,
                row.get::<_, String>(5)?,
                row.get(6)?,
                row.get(7)?,
                row.get(8)?,
            ))
        })
        .optional()
        .map_err(read_err)?
        .ok_or(StoreError::AttachmentNotFound)?;
    let (id, byte_size, sha256, key, filename, kind, mime, stamp, file_name) = row;
    let byte_size = u64::try_from(byte_size).map_err(|_| StoreError::AttachmentUnreadable)?;
    if !is_uuid_v7(&id) || byte_size > MAX_FILE_BYTES || !is_hex64(&sha256) {
        return Err(StoreError::AttachmentUnreadable);
    }
    let remote_id = Uuid::parse_str(&id).map_err(|_| StoreError::AttachmentUnreadable)?;
    let kind = AttachmentKind::parse(&kind).ok_or(StoreError::AttachmentUnreadable)?;
    Ok(Material {
        attachment: SyncBlob {
            attachment_id: attachment_id.to_string(),
            remote_id,
            ciphertext_size: blob_ciphertext_size(byte_size).map_err(blob_error)?,
        },
        file_name,
        byte_size,
        sha256,
        key: key.ok_or(StoreError::AttachmentUnreadable)?,
        filename,
        kind,
        mime,
        stamp,
    })
}

fn check_spool(path: PathBuf, length: u64) -> Result<PathBuf, StoreError> {
    if fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_file() && meta.len() == length) {
        Ok(path)
    } else {
        Err(StoreError::AttachmentUnreadable)
    }
}

fn blob_error(error: kinige_crypto::CryptoError) -> StoreError {
    match error {
        kinige_crypto::CryptoError::BlobIo(kind) => io_error(io::Error::from(kind)),
        _ => StoreError::AttachmentUnreadable,
    }
}

struct Staging(PathBuf);

impl Staging {
    fn create(dir: &Path) -> Result<(Self, File), StoreError> {
        make_dir(dir).map_err(io_error)?;
        let path = dir.join(format!("{}.part", Uuid::new_v4()));
        let file = create_private(&path).map_err(io_error)?;
        Ok((Self(path), file))
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

struct Hashed<T> {
    stream: T,
    hash: Sha256,
}

impl<T> Hashed<T> {
    fn new(stream: T) -> Self {
        Self {
            stream,
            hash: Sha256::new(),
        }
    }

    fn finish(self) -> String {
        hex_lower(&self.hash.finalize())
    }
}

impl<T: Read> Read for Hashed<T> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        let count = self.stream.read(bytes)?;
        if let Some(read) = bytes.get(..count) {
            self.hash.update(read);
        }
        Ok(count)
    }
}

impl<T: Write> Write for Hashed<T> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let count = self.stream.write(bytes)?;
        if let Some(written) = bytes.get(..count) {
            self.hash.update(written);
        }
        Ok(count)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}
