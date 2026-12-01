//! Bounded reads and writes of sealed attachments (§7, appendix §A.6).

use crate::http::{
    ACCOUNT_CAP, HttpError, SyncHttp, Token, bounded, exchange, successful_response,
};
use kinige_crypto::blob::{CHUNK, PAD_BLOCK, blob_ciphertext_size};
use reqwest::header::{CONTENT_RANGE, CONTENT_TYPE, RANGE};
use reqwest::{Method, StatusCode};
use serde::Deserialize;
use uuid::Uuid;

pub const BLOB_TRANSFER_CHUNK: usize = 1024 * 1024;
const MAX_FILE_SIZE: u64 = 2 * 1024 * 1024 * 1024;

#[derive(Debug, Clone, Copy, Eq, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlobState {
    None,
    Uploading,
    Published,
    Deleted,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Deserialize)]
pub struct BlobStatus {
    pub state: BlobState,
    pub size: u64,
    pub received: u64,
}

impl SyncHttp {
    /// The server delays removing the object until its backup retention window has passed.
    pub async fn retire_blob(&self, token: &Token, id: Uuid) -> Result<(), HttpError> {
        let request = self.request(Method::DELETE, &["blobs", &id.to_string()], Some(token))?;
        serde_json::from_slice::<serde::de::IgnoredAny>(&exchange(request, ACCOUNT_CAP).await?)
            .map(|_| ())
            .map_err(|_| HttpError::BadResponse)
    }

    pub async fn blob_status(&self, token: &Token, id: Uuid) -> Result<BlobStatus, HttpError> {
        let request = self.request(
            Method::GET,
            &["blobs", &id.hyphenated().to_string(), "status"],
            Some(token),
        )?;
        let status: BlobStatus = serde_json::from_slice(&exchange(request, ACCOUNT_CAP).await?)
            .map_err(|_| HttpError::BadResponse)?;
        let valid = match status.state {
            BlobState::None | BlobState::Deleted => status.size == 0 && status.received == 0,
            BlobState::Uploading => valid_size(status.size)? && status.received <= status.size,
            BlobState::Published => valid_size(status.size)? && status.received == status.size,
        };
        if !valid {
            return Err(HttpError::BadResponse);
        }
        Ok(status)
    }

    /// Send bytes from a persisted ciphertext spool. An empty body at `offset == size` retries publication.
    pub async fn upload_blob_chunk(
        &self,
        token: &Token,
        id: Uuid,
        size: u64,
        offset: u64,
        ciphertext: Vec<u8>,
    ) -> Result<BlobStatus, HttpError> {
        let end = offset
            .checked_add(ciphertext.len() as u64)
            .ok_or(HttpError::TooLarge)?;
        if !valid_size(size)?
            || ciphertext.len() > BLOB_TRANSFER_CHUNK
            || end > size
            || (ciphertext.is_empty() && offset != size)
        {
            return Err(HttpError::TooLarge);
        }
        let request = self
            .request(
                Method::PUT,
                &["blobs", &id.hyphenated().to_string()],
                Some(token),
            )?
            .header("X-Kinige-Blob-Size", size)
            .header("X-Kinige-Blob-Offset", offset)
            .header(CONTENT_TYPE, "application/octet-stream")
            .body(ciphertext);
        let reply: Uploaded = serde_json::from_slice(&exchange(request, ACCOUNT_CAP).await?)
            .map_err(|_| HttpError::BadResponse)?;
        let state = match reply.result {
            UploadOutcome::Partial if reply.received == end && end < size => BlobState::Uploading,
            UploadOutcome::Exists if reply.received == size => BlobState::Published,
            UploadOutcome::Published if end == size && reply.received == size => {
                BlobState::Published
            }
            _ => return Err(HttpError::BadResponse),
        };
        Ok(BlobStatus {
            state,
            size,
            received: reply.received,
        })
    }

    /// Read one range of bounded ciphertext at the size implied by authenticated attachment metadata.
    pub async fn download_blob_chunk(
        &self,
        token: &Token,
        id: Uuid,
        size: u64,
        offset: u64,
    ) -> Result<Vec<u8>, HttpError> {
        if !valid_size(size)? || offset >= size {
            return Err(HttpError::TooLarge);
        }
        let count = (size - offset).min(BLOB_TRANSFER_CHUNK as u64);
        let end = offset + count - 1;
        let request = self
            .request(
                Method::GET,
                &["blobs", &id.hyphenated().to_string()],
                Some(token),
            )?
            .header(RANGE, format!("bytes={offset}-{end}"));
        let response = successful_response(request).await?;
        let expected = format!("bytes {offset}-{end}/{size}");
        if response.status() != StatusCode::PARTIAL_CONTENT
            || response
                .headers()
                .get(CONTENT_RANGE)
                .is_none_or(|value| value != expected.as_str())
        {
            return Err(HttpError::BadResponse);
        }
        let body = bounded(response, count as usize).await?;
        if body.len() != count as usize {
            return Err(HttpError::BadResponse);
        }
        Ok(body)
    }
}

fn valid_size(size: u64) -> Result<bool, HttpError> {
    let min = blob_ciphertext_size(0).map_err(|_| HttpError::BadResponse)?;
    let max = blob_ciphertext_size(MAX_FILE_SIZE).map_err(|_| HttpError::BadResponse)?;
    if !(min..=max).contains(&size) {
        return Ok(false);
    }
    // §A.2: each ciphertext frame adds 17 bytes and the stream header adds 24.
    let body = size - 24;
    let full_frame = CHUNK as u64 + 17;
    let frames = body.div_ceil(full_frame);
    let last = body - (frames - 1) * full_frame;
    Ok(last > 17 && (last - 17).is_multiple_of(PAD_BLOCK as u64))
}

#[derive(Deserialize)]
struct Uploaded {
    result: UploadOutcome,
    received: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum UploadOutcome {
    Partial,
    Published,
    Exists,
}

#[cfg(test)]
mod tests;
