//! Tauri commands and state for opt-in semantic search (PRD §12+, Spike S6, slice 17).
//! API key is kept only in `NativeVault` (`SecretSlot::OpenRouterKey`); never in SQLite or logs.

// Tauri's `#[tauri::command]` expansion for `async fn` emits an internal `unreachable!()`.
#![allow(clippy::unreachable)]

mod client;
mod index;

use crate::commands::api;
use crate::settings_window::notify_changed;
use index::{SemanticIndexStore, VectorEntry};
use kinige_crypto::secret::SecretBytes;
use kinige_domain::slice17::{fuse_rrf, is_valid_openrouter_key};
use kinige_domain::{
    ApiError, ErrorCode, SearchFilters, SearchHit, SemanticIndexReport, SemanticModel,
    SemanticSearchPage, SemanticStatus,
};
use kinige_store::Store;
use kinige_sync::{NativeVault, SecretSlot, SecretVault, VaultError};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Runtime, State};

type ApiResult<T> = Result<T, ApiError>;
type VaultHandle = (Arc<dyn SecretVault>, Option<Arc<NativeVault>>);

const INDEX_BATCH_SIZE: usize = 32;
const MIN_SEMANTIC_SIMILARITY: f32 = 0.25;
const MAX_SEMANTIC_LIMIT: usize = 100;

/// Managed Tauri state for opt-in semantic search. Never touches the OS keychain at startup.
#[derive(Default)]
pub struct SemanticState {
    index: Arc<SemanticIndexStore>,
    busy: AtomicBool,
    using_file_fallback: AtomicBool,
    #[cfg(feature = "test-hooks")]
    vault_override: Option<Arc<dyn SecretVault>>,
}

impl SemanticState {
    #[cfg(feature = "test-hooks")]
    #[doc(hidden)]
    pub fn with_vault(vault: Arc<dyn SecretVault>) -> Self {
        Self {
            index: Arc::new(SemanticIndexStore::default()),
            busy: AtomicBool::new(false),
            using_file_fallback: AtomicBool::new(false),
            vault_override: Some(vault),
        }
    }

    fn open_vault<R: Runtime>(
        &self,
        app: &AppHandle<R>,
        data_dir: &std::path::Path,
    ) -> Result<VaultHandle, ErrorCode> {
        #[cfg(feature = "test-hooks")]
        if let Some(vault) = &self.vault_override {
            return Ok((Arc::clone(vault), None));
        }
        let app_id = app.config().identifier.clone();
        let native = Arc::new(NativeVault::new(&app_id, data_dir).map_err(vault_err)?);
        let dyn_vault: Arc<dyn SecretVault> = native.clone();
        Ok((dyn_vault, Some(native)))
    }
}

fn vault_err(err: VaultError) -> ErrorCode {
    match err {
        VaultError::Denied => ErrorCode::SecretStoreDenied,
        VaultError::Unsupported => ErrorCode::SecretStoreUnsupported,
        VaultError::Unavailable | VaultError::Corrupt => ErrorCode::SecretStoreUnavailable,
    }
}

async fn load_openrouter_key<R: Runtime>(
    app: &AppHandle<R>,
    state: &SemanticState,
    data_dir: PathBuf,
) -> Result<Option<SecretBytes>, ErrorCode> {
    let (vault, native) = state.open_vault(app, &data_dir)?;
    let loaded = tokio::task::spawn_blocking(move || vault.load(SecretSlot::OpenRouterKey))
        .await
        .map_err(|_| ErrorCode::SecretStoreUnavailable)?
        .map_err(vault_err)?;
    if let Some(n) = native {
        state
            .using_file_fallback
            .store(n.using_file_fallback(), Ordering::Relaxed);
    }
    Ok(loaded)
}

struct BusyGuard<'a>(&'a AtomicBool);
impl Drop for BusyGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// Returns current semantic search status without touching the OS keychain (Settings window).
#[tauri::command(async)]
pub fn get_semantic_status(
    store: State<'_, Store>,
    semantic: State<'_, SemanticState>,
) -> ApiResult<SemanticStatus> {
    let enabled = store.semantic_search_enabled().map_err(api)?;
    let model = store.semantic_model().map_err(api)?;
    let has_key = store.openrouter_key_saved().map_err(api)?;
    let eligible = store.list_semantic_eligible_ids().map_err(api)?;
    let total_eligible = eligible.len() as i64;
    let indexed_count = semantic
        .index
        .indexed_count_matching(store.data_dir(), model, &eligible);
    Ok(SemanticStatus {
        enabled,
        model,
        has_key,
        indexed_count,
        total_eligible,
        using_file_fallback: semantic.using_file_fallback.load(Ordering::Relaxed),
    })
}

/// Toggles opt-in semantic search (requires a saved OpenRouter API key to turn on).
#[tauri::command(async)]
pub fn set_semantic_search<R: Runtime>(
    app: AppHandle<R>,
    store: State<'_, Store>,
    enabled: bool,
) -> ApiResult<()> {
    if enabled && !store.openrouter_key_saved().map_err(api)? {
        return Err(ErrorCode::OpenRouterKeyMissing.into());
    }
    store.set_semantic_search(enabled).map_err(api)?;
    notify_changed(&app);
    Ok(())
}

/// Changes the OpenRouter embedding model; clears the local index when the model changes.
#[tauri::command(async)]
pub fn set_semantic_model<R: Runtime>(
    app: AppHandle<R>,
    store: State<'_, Store>,
    semantic: State<'_, SemanticState>,
    model: SemanticModel,
) -> ApiResult<()> {
    let prev = store.semantic_model().map_err(api)?;
    store.set_semantic_model(model).map_err(api)?;
    if prev != model {
        semantic.index.clear(store.data_dir());
    }
    notify_changed(&app);
    Ok(())
}

/// Saves the OpenRouter API key into `NativeVault` (`SecretSlot::OpenRouterKey`) and marks it saved.
#[tauri::command]
pub async fn set_openrouter_key<R: Runtime>(
    app: AppHandle<R>,
    store: State<'_, Store>,
    semantic: State<'_, SemanticState>,
    key: String,
) -> Result<(), ApiError> {
    let trimmed = key.trim().to_string();
    if !is_valid_openrouter_key(&trimmed) {
        return Err(ErrorCode::OpenRouterKeyInvalid.into());
    }
    let data_dir = store.data_dir().to_path_buf();
    let (vault, native) = semantic.open_vault(&app, &data_dir)?;
    let secret = SecretBytes::new(trimmed.into_bytes());
    tokio::task::spawn_blocking(move || vault.replace(SecretSlot::OpenRouterKey, &secret))
        .await
        .map_err(|_| ApiError::from(ErrorCode::SecretStoreUnavailable))?
        .map_err(|e| ApiError::from(vault_err(e)))?;
    if let Some(n) = native {
        semantic
            .using_file_fallback
            .store(n.using_file_fallback(), Ordering::Relaxed);
    }
    store.set_openrouter_key_saved(true).map_err(api)?;
    notify_changed(&app);
    Ok(())
}

/// Removes the OpenRouter API key from `NativeVault`, disables semantic search, and deletes the local index.
#[tauri::command]
pub async fn clear_openrouter_key<R: Runtime>(
    app: AppHandle<R>,
    store: State<'_, Store>,
    semantic: State<'_, SemanticState>,
) -> Result<(), ApiError> {
    let data_dir = store.data_dir().to_path_buf();
    let (vault, _) = semantic.open_vault(&app, &data_dir)?;
    tokio::task::spawn_blocking(move || vault.remove(SecretSlot::OpenRouterKey))
        .await
        .map_err(|_| ApiError::from(ErrorCode::SecretStoreUnavailable))?
        .map_err(|e| ApiError::from(vault_err(e)))?;
    semantic.using_file_fallback.store(false, Ordering::Relaxed);
    store.set_openrouter_key_saved(false).map_err(api)?;
    store.set_semantic_search(false).map_err(api)?;
    semantic.index.clear(&data_dir);
    notify_changed(&app);
    Ok(())
}

/// Incrementally indexes all live, non-AI-excluded journal entries via OpenRouter embeddings.
#[tauri::command]
pub async fn rebuild_semantic_index<R: Runtime>(
    app: AppHandle<R>,
    store: State<'_, Store>,
    semantic: State<'_, SemanticState>,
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
    let Some(api_key) = load_openrouter_key(&app, &semantic, data_dir.clone())
        .await
        .map_err(ApiError::from)?
    else {
        return Err(ErrorCode::OpenRouterKeyMissing.into());
    };
    let http = client::build_client(&api_key).map_err(ApiError::from)?;
    drop(api_key);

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

    let mut indexed = 0i64;
    let mut dim = existing.values().next().map_or(0, |e| e.vector.len());
    for chunk in to_embed.chunks(INDEX_BATCH_SIZE) {
        if semantic.index.epoch() != epoch {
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

    let total_indexed = existing.len() as i64;
    if let Some((path, bytes)) = semantic
        .index
        .commit_if_current(&data_dir, epoch, model, dim, existing)
    {
        let idx = Arc::clone(&semantic.index);
        let _ =
            tokio::task::spawn_blocking(move || idx.persist_if_current(epoch, &path, &bytes)).await;
    }
    notify_changed(&app);
    Ok(SemanticIndexReport {
        indexed,
        skipped,
        removed,
        total_indexed,
    })
}

/// Deletes the local semantic vector index (`<data_dir>/semantic-index.bin`).
#[tauri::command(async)]
pub fn clear_semantic_index<R: Runtime>(
    app: AppHandle<R>,
    store: State<'_, Store>,
    semantic: State<'_, SemanticState>,
) -> ApiResult<()> {
    semantic.index.clear(store.data_dir());
    notify_changed(&app);
    Ok(())
}

/// Hybrid FTS5 + semantic search for the main window. Never makes network calls when disabled.
#[tauri::command]
pub async fn search_semantic<R: Runtime>(
    app: AppHandle<R>,
    store: State<'_, Store>,
    semantic: State<'_, SemanticState>,
    query: String,
    filters: SearchFilters,
    limit: Option<u32>,
) -> Result<SemanticSearchPage, ApiError> {
    let lim = (limit.unwrap_or(30) as usize).clamp(1, MAX_SEMANTIC_LIMIT);
    let fts = store.search(&query, &filters, None, lim).map_err(api)?;
    let fallback = |degraded: bool| SemanticSearchPage {
        chats: fts.chats.clone(),
        hits: fts.hits.clone(),
        semantic_ids: Vec::new(),
        degraded,
    };
    let trimmed = query.trim();
    if trimmed.is_empty() || !store.semantic_search_enabled().map_err(api)? {
        return Ok(fallback(false));
    }
    let data_dir = store.data_dir().to_path_buf();
    let model = store.semantic_model().map_err(api)?;
    if semantic.index.indexed_count(&data_dir, model) == 0 {
        return Ok(fallback(false));
    }
    let Ok(Some(api_key)) = load_openrouter_key(&app, &semantic, data_dir.clone()).await else {
        return Ok(fallback(true));
    };
    let Ok(http) = client::build_client(&api_key) else {
        return Ok(fallback(true));
    };
    drop(api_key);
    let Ok(vectors) = client::embed_batch(&http, model, &[trimmed.to_string()]).await else {
        return Ok(fallback(true));
    };
    let Some(qvec) = vectors.first() else {
        return Ok(fallback(true));
    };
    let sem_ranked = semantic
        .index
        .query_top_k(&data_dir, model, qvec, lim.saturating_mul(2));
    let fts_ids: Vec<String> = fts.hits.iter().map(|h| h.message.id.clone()).collect();
    let (ordered_ids, raw_sem_ids) = fuse_rrf(&fts_ids, &sem_ranked, MIN_SEMANTIC_SIMILARITY, lim);
    let mut fts_map: HashMap<String, SearchHit> = fts
        .hits
        .into_iter()
        .map(|h| (h.message.id.clone(), h))
        .collect();
    // Only semantic-only IDs go through `load_semantic_hits`, which strictly enforces `c.ai_excluded = 0`.
    let sem_only: Vec<String> = ordered_ids
        .iter()
        .filter(|id| !fts_map.contains_key(*id))
        .cloned()
        .collect();
    let mut sem_map: HashMap<String, SearchHit> = store
        .load_semantic_hits(&sem_only, &query, &filters)
        .map_err(api)?
        .into_iter()
        .map(|h| (h.message.id.clone(), h))
        .collect();
    let (mut hits, mut retained_sem) = (Vec::with_capacity(ordered_ids.len()), HashSet::new());
    for id in ordered_ids {
        if let Some(hit) = fts_map.remove(&id) {
            hits.push(hit);
        } else if let Some(hit) = sem_map.remove(&id) {
            retained_sem.insert(id);
            hits.push(hit);
        }
    }
    let semantic_ids = raw_sem_ids
        .into_iter()
        .filter(|id| retained_sem.contains(id))
        .collect();
    Ok(SemanticSearchPage {
        chats: fts.chats,
        hits,
        semantic_ids,
        degraded: false,
    })
}
