use super::{SyncError, SyncRunner, local};
use crate::{BLOB_TRANSFER_CHUNK, BlobState, HttpError, Rejection};
use kinige_crypto::blob::blob_ciphertext_size;
use kinige_crypto::{AccountId, open_operation};
use kinige_domain::attachment::MAX_FILE_BYTES;
use kinige_store::{Now, OutboxEntry, StoreError, SyncPosition};
use serde::Deserialize;
use std::io::{Read, Seek, SeekFrom};
use tokio::io::AsyncWriteExt;
use uuid::Uuid;

impl SyncRunner {
    pub(super) async fn retire_replaced_blob(
        &self,
        position: SyncPosition,
    ) -> Result<bool, SyncError> {
        let store = self.store.clone();
        let Some(blob) = local(move || store.next_retired_sync_blob(position)).await? else {
            return Ok(false);
        };
        self.http.retire_blob(&self.session.token, blob).await?;
        let store = self.store.clone();
        local(move || store.record_retired_sync_blob(position.generation, blob)).await?;
        Ok(true)
    }

    pub(super) async fn probe_restored_blob(
        &self,
        position: SyncPosition,
    ) -> Result<bool, SyncError> {
        let store = self.store.clone();
        let Some(blob) = local(move || store.next_sync_blob_probe(position)).await? else {
            return Ok(false);
        };
        let status = self
            .http
            .blob_status(&self.session.token, blob.remote_id)
            .await?;
        if status.state == BlobState::Published && status.size != blob.ciphertext_size {
            return Err(HttpError::BadResponse.into());
        }
        let unavailable = status.state != BlobState::Published;
        let store = self.store.clone();
        local(move || store.record_sync_blob_probe(position, &blob, unavailable, &Now::system()))
            .await?;
        Ok(true)
    }

    pub async fn next_download(&self, after: String) -> Result<Option<String>, SyncError> {
        let store = self.store.clone();
        local(move || store.next_sync_download(&after)).await
    }

    /// Bring one remote attachment into the verified local media store.
    pub async fn download_attachment(&self, attachment_id: &str) -> Result<(), SyncError> {
        let _one_at_a_time = self.downloading.lock().await;
        let store = self.store.clone();
        let attachment = attachment_id.to_string();
        let (blob, file) = local(move || {
            let blob = store.sync_blob(&attachment)?;
            let file = tempfile::tempfile_in(store.data_dir())
                .map_err(|_| StoreError::AttachmentUnreadable)?;
            Ok((blob, file))
        })
        .await?;
        let mut file = tokio::fs::File::from_std(file);
        let mut offset = 0;
        while offset < blob.ciphertext_size {
            let bytes = self
                .http
                .download_blob_chunk(
                    &self.session.token,
                    blob.remote_id,
                    blob.ciphertext_size,
                    offset,
                )
                .await?;
            file.write_all(&bytes)
                .await
                .map_err(|_| SyncError::Store(kinige_domain::ErrorCode::AttachmentUnreadable))?;
            offset += bytes.len() as u64;
        }
        file.flush()
            .await
            .map_err(|_| SyncError::Store(kinige_domain::ErrorCode::AttachmentUnreadable))?;
        let mut file = file.into_std().await;
        let store = self.store.clone();
        local(move || {
            file.rewind()
                .map_err(|_| StoreError::AttachmentUnreadable)?;
            store.install_sync_blob(&blob, file)
        })
        .await?;
        self.journal_changed
            .store(true, std::sync::atomic::Ordering::Release);
        Ok(())
    }

    pub(super) async fn publish_for(
        &self,
        position: SyncPosition,
        row: &OutboxEntry,
    ) -> Result<bool, SyncError> {
        let account = AccountId::parse(&self.session.account_id).ok_or(HttpError::BadResponse)?;
        let operation = open_operation(&row.envelope, &account, &self.session.dek)
            .map_err(|_| HttpError::BadResponse)?;
        let core = operation.groups.get("core").ok_or(HttpError::BadResponse)?;
        #[derive(Deserialize)]
        struct Reference {
            remote_blob_id: String,
            byte_size: u64,
        }
        let reference: Reference =
            serde_json::from_str(core).map_err(|_| HttpError::BadResponse)?;
        if reference.byte_size > MAX_FILE_BYTES {
            return Err(HttpError::TooLarge.into());
        }
        let id = Uuid::parse_str(&reference.remote_blob_id).map_err(|_| HttpError::BadResponse)?;
        let size = blob_ciphertext_size(reference.byte_size).map_err(|_| HttpError::BadResponse)?;
        let status = self.http.blob_status(&self.session.token, id).await?;
        let already_published = status.state == BlobState::Published;
        if status.state == BlobState::Deleted {
            let store = self.store.clone();
            let op_id = row.op_id.clone();
            let handled = local(
                move || match store.sync_blob_for_upload(&operation.header.id) {
                    Ok(blob) if blob.remote_id == id => {
                        store.replace_retired_blob(position, &blob, &Now::system())
                    }
                    Ok(_) | Err(StoreError::AttachmentNotFound) => {
                        store.discard_obsolete_attachment_upsert(&op_id, &operation.header.id, id)
                    }
                    Err(error) => Err(error),
                },
            )
            .await?;
            if handled {
                return Ok(false);
            }
            return Err(HttpError::Rejected(Rejection::Gone).into());
        }
        let published = if already_published {
            if status.size != size {
                return Err(HttpError::BadResponse.into());
            }
            true
        } else {
            let store = self.store.clone();
            let op_id = row.op_id.clone();
            let ciphertext = local(move || {
                let blob = match store.sync_blob_for_upload(&operation.header.id) {
                    Ok(blob) if blob.remote_id == id && blob.ciphertext_size == size => blob,
                    Ok(_) | Err(StoreError::AttachmentNotFound) => {
                        if store.discard_obsolete_attachment_upsert(
                            &op_id,
                            &operation.header.id,
                            id,
                        )? {
                            return Ok(None);
                        }
                        return Err(StoreError::AttachmentNotFound);
                    }
                    Err(error) => return Err(error),
                };
                let (spool, saved) = store.prepare_sync_blob_upload(&blob)?;
                let offset = if saved && status.size == size {
                    status.received
                } else {
                    0
                };
                let count = (size - offset).min(BLOB_TRANSFER_CHUNK as u64) as usize;
                let mut ciphertext = vec![0; count];
                let mut file =
                    std::fs::File::open(spool).map_err(|_| StoreError::AttachmentUnreadable)?;
                file.seek(SeekFrom::Start(offset))
                    .map_err(|_| StoreError::AttachmentUnreadable)?;
                file.read_exact(&mut ciphertext)
                    .map_err(|_| StoreError::AttachmentUnreadable)?;
                Ok(Some((ciphertext, offset)))
            })
            .await?;
            let Some((bytes, offset)) = ciphertext else {
                return Ok(false);
            };
            let status = self
                .http
                .upload_blob_chunk(&self.session.token, id, size, offset, bytes)
                .await?;
            status.state == BlobState::Published
        };
        if published {
            let store = self.store.clone();
            local(move || {
                store.forget_sync_blob_spool(id);
                Ok(())
            })
            .await?;
        }
        Ok(published)
    }
}
