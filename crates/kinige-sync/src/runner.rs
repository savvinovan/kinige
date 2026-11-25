//! One serialized pull/queue/push cycle for a bound journal (ADR-0001 §6).

mod media;

use crate::{Generation, HttpError, PullResponse, PushOutcome, Session, SyncHttp};
use kinige_domain::{ErrorCode, hlc};
use kinige_store::{BindingStage, Now, OutboxEntry, Store, StoreError, SyncPosition};
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::Mutex;

const RECORDS_PER_CYCLE: u16 = 128;
const BINDING_BATCH: u16 = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncCycle {
    Pulling,
    Preparing,
    Working,
    Current,
    ClockWarning,
    ClockBehind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncError {
    Http(HttpError),
    Store(ErrorCode),
    Worker,
    DeviceClock,
    OperationConflict,
    PleaseUpdate,
}

impl fmt::Display for SyncError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Http(error) => write!(f, "{error}"),
            Self::Store(_) => f.write_str("journal sync operation failed"),
            Self::Worker => f.write_str("journal sync worker was interrupted"),
            Self::DeviceClock => f.write_str("the server refused the device clock"),
            Self::OperationConflict => {
                f.write_str("the server already has different bytes for the operation")
            }
            Self::PleaseUpdate => f.write_str("the server requires a newer client"),
        }
    }
}

impl std::error::Error for SyncError {}

impl From<HttpError> for SyncError {
    fn from(error: HttpError) -> Self {
        Self::Http(error)
    }
}

/// Holds the credentials only for the lifetime of this worker. All database work runs off the async runtime.
pub struct SyncRunner {
    http: SyncHttp,
    store: Store,
    session: Session,
    serial: Mutex<Option<SyncError>>,
    downloading: Mutex<()>,
    journal_changed: AtomicBool,
}

impl SyncRunner {
    pub async fn new(http: SyncHttp, store: Store, session: Session) -> Result<Self, SyncError> {
        let account = session.account_id.clone();
        let dek = session.dek.clone();
        let journal = store.clone();
        local(move || journal.install_sync_key(&account, dek)).await?;
        Ok(Self {
            http,
            store,
            session,
            serial: Mutex::new(None),
            downloading: Mutex::new(()),
            journal_changed: AtomicBool::new(false),
        })
    }

    pub async fn cycle(&self) -> Result<SyncCycle, SyncError> {
        let mut stopped = self.serial.lock().await;
        if let Some(error) = *stopped {
            return Err(error);
        }
        let run = self.run_cycle().await;
        if matches!(
            run,
            Err(SyncError::OperationConflict | SyncError::PleaseUpdate)
        ) {
            *stopped = run.err();
        }
        run
    }

    /// Refresh the journal after a committed pull or a verified media change.
    pub fn take_journal_changed(&self) -> bool {
        self.journal_changed.swap(false, Ordering::AcqRel)
    }

    async fn run_cycle(&self) -> Result<SyncCycle, SyncError> {
        let store = self.store.clone();
        let (position, lineage) = local(move || {
            let position = store.sync_position()?.ok_or_else(binding_missing)?;
            let lineage: Vec<_> = store
                .sync_lineage()?
                .into_iter()
                .map(|(generation, cut_ms)| Generation { generation, cut_ms })
                .collect();
            Ok((position, lineage))
        })
        .await?;
        let now = Now::system();
        let response = self
            .http
            .pull(&self.session.token, position, &lineage)
            .await?;
        let store = self.store.clone();
        let position = match response {
            PullResponse::Page(page) => {
                let at_head = page.next >= page.head;
                let progressing = page.next > page.after;
                let update = now;
                let (next, applied) = local(move || {
                    if !at_head && !progressing {
                        return Err(StoreError::Read("sync page made no progress".into()));
                    }
                    let report = store.apply_sync_page(page, &update)?;
                    let position = store.sync_position()?.ok_or_else(binding_missing)?;
                    Ok((position, report.applied))
                })
                .await?;
                if applied > 0 {
                    self.journal_changed.store(true, Ordering::Release);
                }
                if !at_head {
                    return Ok(SyncCycle::Pulling);
                }
                next
            }
            PullResponse::Stale { generation, epoch } => {
                local(move || {
                    store.restart_sync_pull(position, generation, epoch, true, Vec::new())
                })
                .await?;
                return Ok(SyncCycle::Pulling);
            }
            PullResponse::GenerationChanged {
                generation,
                stale,
                epoch,
                lineage,
            } => {
                let lineage = lineage
                    .into_iter()
                    .map(|entry| (entry.generation, entry.cut_ms))
                    .collect();
                local(move || store.restart_sync_pull(position, generation, epoch, stale, lineage))
                    .await?;
                return Ok(SyncCycle::Pulling);
            }
        };
        if position.binding == BindingStage::Queueing {
            let store = self.store.clone();
            local(move || store.queue_binding_batch(BINDING_BATCH, &Now::system())).await?;
            return Ok(SyncCycle::Preparing);
        }
        if position.binding == BindingStage::Pulling {
            return Ok(SyncCycle::Pulling);
        }
        let store = self.store.clone();
        let (ordinary, media) = local(move || {
            store.queue_sync_purges(position.generation, &Now::system())?;
            Ok((
                store.sync_record_outbox(RECORDS_PER_CYCLE)?,
                store.sync_file_outbox(1)?,
            ))
        })
        .await?;
        let sent_records = !ordinary.is_empty();
        if self.push(position, &ordinary).await? {
            return Ok(SyncCycle::Pulling);
        }
        if self.retire_replaced_blob(position).await? {
            return Ok(SyncCycle::Working);
        }
        if self.probe_restored_blob(position).await? {
            return Ok(SyncCycle::Working);
        }
        if let Some(item) = media.first() {
            if self.publish_for(position, item).await?
                && self.push(position, std::slice::from_ref(item)).await?
            {
                return Ok(SyncCycle::Pulling);
            }
            return Ok(SyncCycle::Working);
        }
        if sent_records {
            return Ok(SyncCycle::Working);
        }
        let store = self.store.clone();
        let ahead = local(move || store.sync_peer_clock_ahead(&Now::system())).await?;
        Ok(if ahead > hlc::SKEW_MAX_MS {
            SyncCycle::ClockBehind
        } else if ahead > hlc::SKEW_WARN_MS {
            SyncCycle::ClockWarning
        } else {
            SyncCycle::Current
        })
    }

    /// True when a refusal requires another pull. Successful receipts are recorded before reporting rejections.
    async fn push(&self, position: SyncPosition, batch: &[OutboxEntry]) -> Result<bool, SyncError> {
        let receipts = self.http.push(&self.session.token, position, batch).await?;
        let store = self.store.clone();
        let mut needs_pull = false;
        let mut blocked = None;
        for receipt in receipts {
            match receipt.outcome {
                PushOutcome::Acknowledged {
                    seq,
                    accepted_purge,
                } => {
                    let purge = accepted_purge.is_some();
                    let store = store.clone();
                    local(move || {
                        store.record_sync_ack_with_snapshot(
                            position.generation,
                            &receipt.op,
                            seq,
                            accepted_purge,
                            &Now::system(),
                        )
                    })
                    .await?;
                    if purge {
                        self.journal_changed.store(true, Ordering::Release);
                    }
                }
                PushOutcome::Purged => {
                    let store = store.clone();
                    local(move || {
                        store.record_sync_purged_refusal(
                            position.generation,
                            &receipt.op,
                            &Now::system(),
                        )
                    })
                    .await?;
                    self.journal_changed.store(true, Ordering::Release);
                    needs_pull = true;
                }
                PushOutcome::StalePurge | PushOutcome::Stale => needs_pull = true,
                PushOutcome::ClockSkew => {
                    let store = store.clone();
                    local(move || {
                        store.record_sync_clock_refusal(
                            position.generation,
                            &receipt.op,
                            &Now::system(),
                        )
                    })
                    .await?;
                    blocked.get_or_insert(SyncError::DeviceClock);
                }
                PushOutcome::OpConflict => {
                    blocked = Some(SyncError::OperationConflict);
                }
                PushOutcome::TooOld => {
                    blocked = Some(SyncError::PleaseUpdate);
                }
            }
        }
        if blocked == Some(SyncError::DeviceClock) && !needs_pull {
            let repaired =
                local(move || store.repair_refused_clock(position.generation, &Now::system()))
                    .await?;
            if repaired > 0 {
                self.journal_changed.store(true, Ordering::Release);
                return Ok(true);
            }
        }
        blocked.map_or(Ok(needs_pull), Err)
    }
}

async fn local<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, StoreError> + Send + 'static,
) -> Result<T, SyncError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| SyncError::Worker)?
        .map_err(|error| SyncError::Store(error.code()))
}

fn binding_missing() -> StoreError {
    StoreError::Write("sync binding is missing".into())
}

#[cfg(test)]
mod tests;
