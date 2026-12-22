//! Shared incremental semantic indexing core and debounced background auto-indexing (slice 18).
//! Runs only when semantic search is explicitly enabled AND an OpenRouter API key is saved.
//! Never touches the OS keychain or network when disabled or when no eligible entries changed.

use crate::commands::api;
use crate::semantic::client;
use crate::semantic::index::VectorEntry;
use crate::semantic::{BusyGuard, INDEX_BATCH_SIZE, SemanticState, load_openrouter_key};
use crate::settings_window::notify_changed;
use kinige_domain::{ApiError, ErrorCode, SemanticIndexReport};
use kinige_store::Store;
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tauri::{AppHandle, Manager, Runtime};

const AUTO_INDEX_DEBOUNCE: Duration = Duration::from_secs(3);

/// Schedules a debounced, coalesced background incremental index pass after a new/edited entry.
/// Does nothing (and never touches Keychain or network) if semantic search is off or no key is saved.
pub fn schedule_auto_index<R: Runtime>(app: &AppHandle<R>) {
    let Some(store) = app.try_state::<Store>() else {
        return;
    };
    let Some(semantic) = app.try_state::<SemanticState>() else {
        return;
    };
    let enabled = store.semantic_search_enabled().unwrap_or(false);
    let has_key = store.openrouter_key_saved().unwrap_or(false);
    if !enabled || !has_key {
        return;
    }
    let seq = semantic.bump_auto_gen();
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(AUTO_INDEX_DEBOUNCE).await;
        let Some(store) = handle.try_state::<Store>() else {
            return;
        };
        let Some(semantic) = handle.try_state::<SemanticState>() else {
            return;
        };
        if semantic.auto_gen() != seq {
            return;
        }
        if !store.semantic_search_enabled().unwrap_or(false)
            || !store.openrouter_key_saved().unwrap_or(false)
        {
            return;
        }
        if let Err(err) = run_incremental_index(&handle, &store, &semantic, true).await {
            log::debug!("background semantic auto-index skipped: {:?}", err.code);
        }
    });
}

/// Shared incremental embedding pass used by both manual `rebuild_semantic_index` and background auto-indexing.
pub(super) async fn run_incremental_index<R: Runtime>(
    app: &AppHandle<R>,
    store: &Store,
    semantic: &SemanticState,
    background: bool,
) -> Result<SemanticIndexReport, ApiError> {
    if semantic
        .busy
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return Err(ErrorCode::SemanticBusy.into());
    }
    let _guard = BusyGuard(&semantic.busy);
    let data_dir = store.data_dir().to_path_buf();
    let model = store.semantic_model().map_err(api)?;
    let candidates = store.list_semantic_candidates().map_err(api)?;
    let (mut existing, epoch) = semantic.index.snapshot(&data_dir, model);

    let live_ids: HashSet<&str> = candidates.iter().map(|c| c.id.as_str()).collect();
    let before_len = existing.len();
    existing.retain(|id, _| live_ids.contains(id.as_str()));
    let removed = before_len.saturating_sub(existing.len()) as i64;

    let mut to_embed = Vec::new();
    let mut skipped = 0i64;
    for cand in &candidates {
        if existing
            .get(&cand.id)
            .is_some_and(|e| e.body_sha256 == cand.body_sha256)
        {
            skipped += 1;
        } else {
            to_embed.push(cand);
        }
    }

    if background && to_embed.is_empty() && removed == 0 {
        return Ok(SemanticIndexReport {
            indexed: 0,
            skipped,
            removed: 0,
            total_indexed: existing.len() as i64,
        });
    }

    let mut indexed = 0i64;
    let mut dim = existing.values().next().map_or(0, |e| e.vector.len());

    if !to_embed.is_empty() || !background {
        let Some(api_key) = load_openrouter_key(app, semantic, data_dir.clone())
            .await
            .map_err(ApiError::from)?
        else {
            return Err(ErrorCode::OpenRouterKeyMissing.into());
        };
        let http = client::build_client(&api_key).map_err(ApiError::from)?;
        drop(api_key);

        for chunk in to_embed.chunks(INDEX_BATCH_SIZE) {
            if semantic.index.epoch() != epoch {
                return Err(ErrorCode::SemanticBusy.into());
            }
            if background && !store.semantic_search_enabled().unwrap_or(false) {
                return Err(ErrorCode::SemanticBusy.into());
            }
            let texts: Vec<String> = chunk.iter().map(|c| c.body_md.clone()).collect();
            let vectors = client::embed_batch(&http, model, &texts)
                .await
                .map_err(ApiError::from)?;
            for (cand, vec) in chunk.iter().zip(vectors) {
                if dim == 0 {
                    dim = vec.len();
                }
                if vec.len() == dim {
                    existing.insert(
                        cand.id.clone(),
                        VectorEntry {
                            body_sha256: cand.body_sha256,
                            vector: vec,
                        },
                    );
                    indexed += 1;
                }
            }
        }
    }

    if background && !store.semantic_search_enabled().unwrap_or(false) {
        return Err(ErrorCode::SemanticBusy.into());
    }

    let total_indexed = existing.len() as i64;
    if let Some((path, bytes)) = semantic
        .index
        .commit_if_current(&data_dir, epoch, model, dim, existing)
    {
        let idx = Arc::clone(&semantic.index);
        let _ =
            tokio::task::spawn_blocking(move || idx.persist_if_current(epoch, &path, &bytes)).await;
    }
    if !background || indexed > 0 || removed > 0 {
        notify_changed(app);
    }
    Ok(SemanticIndexReport {
        indexed,
        skipped,
        removed,
        total_indexed,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use kinige_crypto::secret::SecretBytes;
    use kinige_store::{Now, StoreOptions};
    use kinige_sync::{SecretSlot, SecretVault, VaultError};
    use std::sync::atomic::AtomicUsize;

    #[derive(Default)]
    struct SpyVault {
        loads: AtomicUsize,
    }

    impl SecretVault for SpyVault {
        fn load(&self, _slot: SecretSlot) -> Result<Option<SecretBytes>, VaultError> {
            self.loads.fetch_add(1, Ordering::SeqCst);
            Ok(Some(SecretBytes::new(
                b"test-openrouter-placeholder-token".to_vec(),
            )))
        }
        fn replace(&self, _slot: SecretSlot, _bytes: &SecretBytes) -> Result<(), VaultError> {
            Ok(())
        }
        fn remove(&self, _slot: SecretSlot) -> Result<(), VaultError> {
            Ok(())
        }
    }

    #[test]
    fn background_auto_index_skips_vault_when_no_eligible_entries_or_busy_and_cancels_on_bump() {
        let dir = tempfile::tempdir().unwrap();
        let mut opts = StoreOptions::new(dir.path().join("kinige.db"), None);
        opts.start_mirror = false;
        opts.start_maintenance = false;
        let store = Store::open_at(opts, &Now::at(1_792_574_100_000, "UTC")).unwrap();
        store.set_openrouter_key_saved(true).unwrap();
        store.set_semantic_search(true).unwrap();

        // Only a trashed entry exists -> zero eligible semantic candidates
        let msg = store
            .send_entry(
                kinige_domain::groups::INBOX_ID,
                "Will be trashed",
                None,
                &[],
                &Now::at(1_792_574_100_000, "UTC"),
            )
            .unwrap();
        store
            .delete_message(&msg.id, &Now::at(1_792_574_200_000, "UTC"))
            .unwrap();

        let spy = Arc::new(SpyVault::default());
        let semantic = SemanticState::with_vault(spy.clone());
        let app = tauri::test::mock_app();

        // Background run with no eligible entries must NOT touch vault or network
        let rt = tokio::runtime::Runtime::new().unwrap();
        let report = rt
            .block_on(run_incremental_index(app.handle(), &store, &semantic, true))
            .unwrap();
        assert_eq!(report.indexed, 0);
        assert_eq!(report.removed, 0);
        assert_eq!(spy.loads.load(Ordering::SeqCst), 0);

        // Busy guard rejects concurrent run without touching vault
        semantic.busy.store(true, Ordering::Release);
        let busy_err = rt
            .block_on(run_incremental_index(app.handle(), &store, &semantic, true))
            .unwrap_err();
        assert_eq!(busy_err.code, ErrorCode::SemanticBusy);
        assert_eq!(spy.loads.load(Ordering::SeqCst), 0);
        semantic.busy.store(false, Ordering::Release);

        // Generation counter strictly increases on cancellation bumps
        let g1 = semantic.bump_auto_gen();
        let g2 = semantic.bump_auto_gen();
        assert!(g2 > g1);
        assert_eq!(semantic.auto_gen(), g2);
    }
}
