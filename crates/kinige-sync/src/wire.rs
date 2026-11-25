//! Pull pages and binary push frames (ADR-0001 appendix §A.6). The receiver verifies declared routing after AEAD in the store.

use crate::http::{HttpError, SyncHttp, Token, exchange};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use kinige_crypto::envelope::{MAX_ENVELOPE, peek};
use kinige_crypto::header::Header;
use kinige_domain::sync::{Snapshot, conflict::uuid_bytes};
use kinige_store::{OutboxEntry, PullPage, PulledEnvelope, SyncPosition};
use reqwest::header::CONTENT_TYPE;
use serde::{Deserialize, Serialize};

const MAX_FRAMES: usize = 1000;
const MAX_PUSH_BYTES: usize = 16 * 1024 * 1024;
const MAX_PUSH_REPLY: usize = 4 * 1024 * 1024;
// The last envelope can cross the server's 8 MiB page threshold. Base64 and JSON routing add overhead.
const MAX_PULL_REPLY: usize = (8 * 1024 * 1024 + MAX_ENVELOPE).div_ceil(3) * 4 + 256 * 1024;
const MAX_ENVELOPE_B64: usize = MAX_ENVELOPE.div_ceil(3) * 4;

/// The lineage the server issued for this device's current cursor (§6.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Generation {
    #[serde(with = "generation_id")]
    pub generation: u64,
    pub cut_ms: i64,
}

pub enum PullResponse {
    Page(PullPage),
    Stale {
        generation: u64,
        epoch: i64,
    },
    GenerationChanged {
        generation: u64,
        stale: bool,
        epoch: i64,
        lineage: Vec<Generation>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PushOutcome {
    Acknowledged {
        seq: i64,
        accepted_purge: Option<Snapshot>,
    },
    OpConflict,
    Purged,
    StalePurge,
    ClockSkew,
    TooOld,
    Stale,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushReceipt {
    pub op: String,
    pub outcome: PushOutcome,
}

impl SyncHttp {
    pub async fn pull(
        &self,
        token: &Token,
        position: SyncPosition,
        lineage: &[Generation],
    ) -> Result<PullResponse, HttpError> {
        if lineage.len() > 64
            || lineage
                .last()
                .is_some_and(|entry| entry.generation != position.generation)
        {
            return Err(HttpError::BadResponse);
        }
        #[derive(Serialize)]
        struct Request<'a> {
            #[serde(with = "generation_id")]
            generation: u64,
            after: i64,
            known_epoch: i64,
            #[serde(skip_serializing_if = "<[Generation]>::is_empty")]
            lineage: &'a [Generation],
        }
        let request = Request {
            generation: position.generation,
            after: position.cursor,
            known_epoch: position.known_epoch,
            lineage,
        };
        let response: WirePull = self
            .json(&["pull"], Some(token), &request, MAX_PULL_REPLY)
            .await?;
        response.into_result()
    }

    /// Uploads the longest prefix that fits one request. The caller acknowledges only the returned operations.
    pub async fn push(
        &self,
        token: &Token,
        position: SyncPosition,
        rows: &[OutboxEntry],
    ) -> Result<Vec<PushReceipt>, HttpError> {
        let (body, sent) = frames(rows)?;
        if sent == 0 {
            return Ok(Vec::new());
        }
        let cursor = format!(
            "{}.{}.{}",
            position.generation, position.cursor, position.known_epoch
        );
        let request = self
            .post(&["push"], Some(token))?
            .header("X-Kinige-Protocol", "1")
            .header("X-Kinige-Cursor", cursor)
            .header(CONTENT_TYPE, "application/octet-stream")
            .body(body);
        let body = exchange(request, MAX_PUSH_REPLY).await?;
        #[derive(Deserialize)]
        struct Response {
            results: Vec<WireReceipt>,
        }
        let response: Response =
            serde_json::from_slice(&body).map_err(|_| HttpError::BadResponse)?;
        if response.results.len() != sent {
            return Err(HttpError::BadResponse);
        }
        response
            .results
            .into_iter()
            .zip(rows)
            .map(|(received, row)| {
                if received.op != row.op_id {
                    return Err(HttpError::BadResponse);
                }
                received.into_result()
            })
            .collect()
    }
}

fn frames(rows: &[OutboxEntry]) -> Result<(Vec<u8>, usize), HttpError> {
    let mut body = Vec::new();
    let mut count = 0;
    for row in rows.iter().take(MAX_FRAMES) {
        let header = peek(&row.envelope)
            .and_then(|open| Header::parse(open.header))
            .map_err(|_| HttpError::BadResponse)?;
        if header.op != row.op_id {
            return Err(HttpError::BadResponse);
        }
        let id = uuid_bytes(&header.id).ok_or(HttpError::BadResponse)?;
        let op = uuid_bytes(&row.op_id).ok_or(HttpError::BadResponse)?;
        let entity_len = u8::try_from(header.entity.len()).map_err(|_| HttpError::BadResponse)?;
        let length = u32::try_from(row.envelope.len()).map_err(|_| HttpError::TooLarge)?;
        let frame_len = 1 + usize::from(entity_len) + 16 + 16 + 4 + row.envelope.len();
        if body.len() + frame_len > MAX_PUSH_BYTES {
            break;
        }
        body.push(entity_len);
        body.extend_from_slice(header.entity.as_bytes());
        body.extend_from_slice(&id);
        body.extend_from_slice(&op);
        body.extend_from_slice(&length.to_be_bytes());
        body.extend_from_slice(&row.envelope);
        count += 1;
    }
    Ok((body, count))
}

#[derive(Deserialize)]
struct WireItem {
    seq: i64,
    entity: String,
    id: String,
    op: String,
    envelope: String,
}

#[derive(Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
enum WirePull {
    Page {
        #[serde(with = "generation_id")]
        generation: u64,
        after: i64,
        next: i64,
        head: i64,
        epoch: i64,
        items: Vec<WireItem>,
    },
    Stale {
        #[serde(with = "generation_id")]
        generation: u64,
        epoch: i64,
    },
    GenerationChanged {
        #[serde(with = "generation_id")]
        generation: u64,
        stale: bool,
        epoch: i64,
        lineage: Vec<Generation>,
    },
}

impl WirePull {
    fn into_result(self) -> Result<PullResponse, HttpError> {
        match self {
            Self::Page {
                generation,
                after,
                next,
                head,
                epoch,
                items,
            } if items.len() <= MAX_FRAMES => {
                let items = items
                    .into_iter()
                    .map(|item| {
                        if item.envelope.len() > MAX_ENVELOPE_B64 {
                            return Err(HttpError::TooLarge);
                        }
                        let bytes = URL_SAFE_NO_PAD
                            .decode(item.envelope)
                            .map_err(|_| HttpError::BadResponse)?;
                        if bytes.len() > MAX_ENVELOPE {
                            return Err(HttpError::TooLarge);
                        }
                        Ok(PulledEnvelope {
                            seq: item.seq,
                            entity: item.entity,
                            id: item.id,
                            op: item.op,
                            envelope: bytes,
                        })
                    })
                    .collect::<Result<_, _>>()?;
                Ok(PullResponse::Page(PullPage {
                    generation,
                    after,
                    next,
                    head,
                    epoch,
                    items,
                }))
            }
            Self::Stale { generation, epoch } if generation != 0 && epoch >= 0 => {
                Ok(PullResponse::Stale { generation, epoch })
            }
            Self::GenerationChanged {
                generation,
                stale,
                epoch,
                lineage,
            } if generation != 0
                && epoch >= 0
                && lineage.len() <= 64
                && lineage
                    .last()
                    .is_some_and(|entry| entry.generation == generation)
                && lineage
                    .iter()
                    .all(|entry| entry.generation != 0 && entry.cut_ms >= 0) =>
            {
                Ok(PullResponse::GenerationChanged {
                    generation,
                    stale,
                    epoch,
                    lineage,
                })
            }
            _ => Err(HttpError::BadResponse),
        }
    }
}

#[derive(Deserialize)]
struct WireReceipt {
    op: String,
    result: WireOutcome,
    seq: Option<i64>,
    purged_of: Option<Snapshot>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum WireOutcome {
    Ok,
    Duplicate,
    OpConflict,
    Purged,
    StalePurge,
    ClockSkew,
    TooOld,
    Stale,
}

impl WireReceipt {
    fn into_result(self) -> Result<PushReceipt, HttpError> {
        let outcome = match self.result {
            WireOutcome::Ok | WireOutcome::Duplicate => PushOutcome::Acknowledged {
                seq: self
                    .seq
                    .filter(|seq| *seq > 0)
                    .ok_or(HttpError::BadResponse)?,
                accepted_purge: self.purged_of,
            },
            WireOutcome::OpConflict => PushOutcome::OpConflict,
            WireOutcome::Purged => PushOutcome::Purged,
            WireOutcome::StalePurge => PushOutcome::StalePurge,
            WireOutcome::ClockSkew => PushOutcome::ClockSkew,
            WireOutcome::TooOld => PushOutcome::TooOld,
            WireOutcome::Stale => PushOutcome::Stale,
        };
        Ok(PushReceipt {
            op: self.op,
            outcome,
        })
    }
}

mod generation_id {
    use serde::{Deserialize, Deserializer, Serializer};

    pub(super) fn serialize<S: Serializer>(
        generation: &u64,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.collect_str(generation)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u64, D::Error> {
        String::deserialize(deserializer)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests;
