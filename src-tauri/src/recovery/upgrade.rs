use super::{ApiResult, Recovery, state_of};
use kinige_domain::{ApiError, ErrorCode, StartupState};
use kinige_store::{Store, StoreError};
use std::sync::atomic::{AtomicU8, Ordering::SeqCst};
use tauri::{AppHandle, Manager, Runtime, State};

const NOT_REQUIRED: u8 = 0;
const REQUIRED: u8 = 1;
const IN_PROGRESS: u8 = 2;

#[derive(Default)]
pub(super) struct Gate(AtomicU8);

impl Gate {
    pub(super) fn required() -> Self {
        Self(AtomicU8::new(REQUIRED))
    }

    pub(super) fn is_required(&self) -> bool {
        self.0.load(SeqCst) != NOT_REQUIRED
    }

    fn begin(&self) -> bool {
        self.0
            .compare_exchange(REQUIRED, IN_PROGRESS, SeqCst, SeqCst)
            .is_ok()
    }
}

#[tauri::command(async)]
pub(crate) fn confirm_database_upgrade<R: Runtime>(
    app: AppHandle<R>,
    recovery: State<'_, Recovery>,
) -> ApiResult<StartupState> {
    if app.try_state::<Store>().is_some() || !recovery.upgrade.begin() {
        return Err(ApiError::from(ErrorCode::Internal));
    }
    recovery.corruption.store(false, SeqCst);
    match crate::resume_after_restore(&app) {
        Ok(()) => recovery.upgrade.0.store(NOT_REQUIRED, SeqCst),
        Err(StoreError::Corrupt(_)) => {
            recovery.active.store(true, SeqCst);
            recovery.upgrade.0.store(NOT_REQUIRED, SeqCst);
        }
        Err(error) => {
            recovery.upgrade.0.store(REQUIRED, SeqCst);
            log::error!("database upgrade failed: {}", error.category());
            return Err(ApiError::from(error.code()));
        }
    }
    Ok(state_of(&recovery))
}
