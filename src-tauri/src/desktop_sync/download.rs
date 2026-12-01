use super::{SyncStatus, SyncView, refresh_if_changed};
use kinige_sync::{HttpError, SyncError, SyncRunner};
use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Runtime};

const FAILED_COOLDOWN: Duration = Duration::from_secs(300);
const MAX_COOLDOWN_ENTRIES: usize = 512;

/// Media receives its own worker so a large file does not hold back entry sync.
pub(super) async fn fetch<R: Runtime>(
    app: &AppHandle<R>,
    runner: &SyncRunner,
    view: &Mutex<SyncView>,
) {
    let mut after = String::new();
    let mut cooldown: HashMap<String, Instant> = HashMap::new();
    loop {
        let status = view.lock().unwrap_or_else(PoisonError::into_inner).status;
        let can_fetch = matches!(
            status,
            SyncStatus::Current
                | SyncStatus::Syncing
                | SyncStatus::ClockWarning
                | SyncStatus::ClockBehind
                | SyncStatus::MediaQuota
                | SyncStatus::MediaUnavailable
        );
        let delay = if can_fetch {
            match runner.next_download(after.clone()).await {
                Ok(Some(id)) => {
                    let now = Instant::now();
                    if cooldown.get(&id).is_some_and(|until| now < *until) {
                        after = id;
                        Duration::from_millis(50)
                    } else {
                        let result = runner.download_attachment(&id).await;
                        after = id.clone();
                        match result {
                            Ok(()) => {
                                cooldown.remove(&id);
                                refresh_if_changed(app, runner);
                                Duration::from_millis(250)
                            }
                            Err(SyncError::Http(HttpError::RateLimited(wait))) => {
                                Duration::from_secs(
                                    wait.map_or(30, |value| value.as_secs().clamp(1, 86_400)),
                                )
                            }
                            Err(SyncError::Http(HttpError::Auth | HttpError::Offline)) => {
                                Duration::from_secs(30)
                            }
                            Err(_) => {
                                if cooldown.len() >= MAX_COOLDOWN_ENTRIES {
                                    cooldown.retain(|_, until| now < *until);
                                }
                                if cooldown.len() < MAX_COOLDOWN_ENTRIES {
                                    cooldown.insert(id, now + FAILED_COOLDOWN);
                                }
                                Duration::from_secs(1)
                            }
                        }
                    }
                }
                _ => {
                    after.clear();
                    Duration::from_secs(5)
                }
            }
        } else {
            Duration::from_secs(1)
        };
        tokio::time::sleep(delay).await;
    }
}
