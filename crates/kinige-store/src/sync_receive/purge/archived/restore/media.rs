use super::{Archive, Restore, invalid, object, replace};
use crate::StoreError;
use crate::attachment::{Hints, Source, io_error, make_dir, stage};
use crate::error::write_err;
use crate::hlc_state::next_hlc;
use kinige_crypto::secret::BlobKey;
use kinige_domain::attachment::hex_lower;
use kinige_domain::rewrite::{opt_int, req_str};
use kinige_domain::sync::Versioned;
use rusqlite::OptionalExtension;
use serde_json::json;
use std::fs;
use std::path::PathBuf;
use uuid::Uuid;

#[derive(Default)]
pub(super) struct StagedFiles {
    paths: Vec<PathBuf>,
    pub(super) committed: bool,
}

impl Drop for StagedFiles {
    fn drop(&mut self) {
        if !self.committed {
            for path in &self.paths {
                let _ = fs::remove_file(path);
            }
        }
    }
}

impl Restore<'_, '_> {
    pub(super) fn copy_attachment(
        &mut self,
        item: &Archive,
        record: &mut Versioned,
        parent: &str,
    ) -> Result<String, StoreError> {
        let (file, waveform): (String, Option<Vec<u8>>) = self.tx
            .query_row(
                "SELECT file_name, waveform FROM attachment_local WHERE attachment_id = ?1 AND state = 'local'",
                [&item.record_id], |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(write_err)?
            .ok_or(StoreError::AttachmentUnreadable)?;
        let source = self
            .dirs
            .stored(&file)
            .ok_or(StoreError::AttachmentUnreadable)?;
        let mut core = object(record, "core")?;
        let name = req_str(&core, "filename")?;
        let mime = req_str(&core, "mime")?;
        let hash = req_str(&core, "sha256")?;
        let bytes = opt_int(&core, "byte_size")?.ok_or_else(invalid)?;
        let hints = Hints {
            name: Some(&name),
            mime: Some(&mime),
        };
        let copy = stage(self.dirs, self.faults, Source::Path(&source), &hints)?;
        self.files.paths.push(copy.part.clone());
        if copy.sha256 != hash || i64::try_from(copy.byte_size).ok() != Some(bytes) {
            return Err(StoreError::AttachmentUnreadable);
        }
        let target = self.dirs.stored(&copy.file_name).ok_or_else(invalid)?;
        if target.try_exists().map_err(io_error)? {
            return Err(StoreError::AttachmentUnreadable);
        }
        make_dir(&self.dirs.attachments()).map_err(io_error)?;
        fs::rename(&copy.part, &target).map_err(io_error)?;
        self.files.paths.push(target);
        #[cfg(unix)]
        fs::File::open(self.dirs.attachments())
            .and_then(|dir| dir.sync_all())
            .map_err(io_error)?;

        let key = BlobKey::random();
        core.insert("message_id".into(), json!(parent));
        core.insert("remote_blob_id".into(), json!(Uuid::now_v7().to_string()));
        core.insert("blob_key".into(), json!(hex_lower(key.as_bytes())));
        replace(record, "core", &next_hlc(self.tx, self.at)?, core)?;
        self.tx.execute(
            "INSERT INTO attachment_local (attachment_id, state, file_name, waveform) VALUES (?1, 'local', ?2, ?3)",
            (&copy.id, &copy.file_name, waveform),
        ).map_err(write_err)?;
        Ok(copy.id)
    }
}
