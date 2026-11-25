use super::{SyncStatus, SyncView, refresh_if_changed};
use kinige_sync::{HttpError, SyncError, SyncRunner};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;
use tauri::{AppHandle, Runtime};

/// Media receives its own worker so a large file does not hold back entry sync.
pub(super) async fn fetch<R: Runtime>(
    app: &AppHandle<R>,
    runner: &SyncRunner,
    view: &Mutex<SyncView>,
) {
    let mut after = String::new();
    loop {
        let status = view.lock().unwrap_or_else(PoisonError::into_inner).status;
        let delay = if matches!(status, SyncStatus::Current | SyncStatus::Syncing) {
            match runner.next_download(after.clone()).await {
                Ok(Some(id)) => {
                    let result = runner.download_attachment(&id).await;
                    after = id;
                    match result {
                        Ok(()) => {
                            refresh_if_changed(app, runner);
                            Duration::from_millis(250)
                        }
                        Err(SyncError::Http(HttpError::RateLimited(wait))) => Duration::from_secs(
                            wait.map_or(30, |value| value.as_secs().clamp(1, 86_400)),
                        ),
                        Err(SyncError::Http(HttpError::Auth | HttpError::Offline)) => {
                            Duration::from_secs(30)
                        }
                        Err(_) => Duration::from_secs(1),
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
