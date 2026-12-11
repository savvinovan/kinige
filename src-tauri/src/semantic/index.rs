//! Disposable local int8-quantized vector index (`<data_dir>/semantic-index.bin`, mode `0600`).
//! Zero SQLite schema migration; safely deleted and rebuilt on model change, clear, or corruption.

use kinige_domain::SemanticModel;
use kinige_domain::slice17::cosine_i8;
use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use uuid::Uuid;

const MAGIC: &[u8; 4] = b"KSEM";
const FORMAT_VERSION: u8 = 1;
const MAX_INDEX_FILE_BYTES: u64 = 128 * 1024 * 1024;
const MAX_DIM: usize = 8192;

#[derive(Debug, Clone)]
pub(super) struct VectorEntry {
    pub body_sha256: [u8; 32],
    pub vector: Vec<i8>,
}

#[derive(Debug, Clone, Default)]
struct IndexData {
    model: SemanticModel,
    dim: usize,
    entries: HashMap<String, VectorEntry>,
}

#[derive(Default)]
struct Inner {
    epoch: u64,
    loaded: Option<(PathBuf, IndexData)>,
}

/// Thread-safe, epoch-guarded in-memory & on-disk handle to `<data_dir>/semantic-index.bin`.
/// `io_lock` serializes disk writes and deletes so a concurrent `clear()` can never be undone by an in-flight rename.
#[derive(Default)]
pub(super) struct SemanticIndexStore {
    inner: Mutex<Inner>,
    io_lock: Mutex<()>,
}

impl SemanticIndexStore {
    fn path_for(data_dir: &Path) -> PathBuf {
        data_dir.join("semantic-index.bin")
    }

    fn lock_inner(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn lock_io(&self) -> std::sync::MutexGuard<'_, ()> {
        self.io_lock.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn epoch(&self) -> u64 {
        self.lock_inner().epoch
    }

    fn ensure_loaded(&self, data_dir: &Path) {
        let path = Self::path_for(data_dir);
        let guard = self.lock_inner();
        if guard.loaded.as_ref().is_some_and(|(p, _)| p == &path) {
            return;
        }
        let epoch = guard.epoch;
        drop(guard);
        let data = {
            let _io = self.lock_io();
            load_binary(&path).unwrap_or_default()
        };
        let mut guard = self.lock_inner();
        if guard.epoch == epoch {
            guard.loaded = Some((path, data));
        }
    }

    pub(super) fn indexed_count(&self, data_dir: &Path, model: SemanticModel) -> i64 {
        self.ensure_loaded(data_dir);
        let guard = self.lock_inner();
        match guard.loaded.as_ref() {
            Some((_, data)) if data.model == model => data.entries.len() as i64,
            _ => 0,
        }
    }

    pub(super) fn indexed_count_matching(
        &self,
        data_dir: &Path,
        model: SemanticModel,
        eligible: &HashSet<String>,
    ) -> i64 {
        self.ensure_loaded(data_dir);
        let guard = self.lock_inner();
        match guard.loaded.as_ref() {
            Some((_, data)) if data.model == model => data
                .entries
                .keys()
                .filter(|id| eligible.contains(*id))
                .count() as i64,
            _ => 0,
        }
    }

    pub(super) fn snapshot(
        &self,
        data_dir: &Path,
        model: SemanticModel,
    ) -> (HashMap<String, VectorEntry>, u64) {
        self.ensure_loaded(data_dir);
        let guard = self.lock_inner();
        let epoch = guard.epoch;
        let entries = match guard.loaded.as_ref() {
            Some((_, data)) if data.model == model => data.entries.clone(),
            _ => HashMap::new(),
        };
        (entries, epoch)
    }

    pub(super) fn commit_if_current(
        &self,
        data_dir: &Path,
        expected_epoch: u64,
        model: SemanticModel,
        dim: usize,
        entries: HashMap<String, VectorEntry>,
    ) -> Option<(PathBuf, Vec<u8>)> {
        let path = Self::path_for(data_dir);
        let mut guard = self.lock_inner();
        if guard.epoch != expected_epoch {
            return None;
        }
        let data = IndexData {
            model,
            dim,
            entries,
        };
        let bytes = encode_binary(&data)?;
        guard.loaded = Some((path.clone(), data));
        Some((path, bytes))
    }

    /// Writes `bytes` to `path` (`0600`, atomic rename) while holding `io_lock`, re-checking `epoch`
    /// right before `fs::rename` so a concurrent `clear()` can never be resurrected on disk.
    pub(super) fn persist_if_current(&self, expected_epoch: u64, path: &Path, bytes: &[u8]) {
        let _io = self.lock_io();
        if self.lock_inner().epoch != expected_epoch {
            return;
        }
        if let Err(err) = write_index_private(path, bytes) {
            log::warn!("semantic index write failed: {}", err.kind());
        }
    }

    pub(super) fn query_top_k(
        &self,
        data_dir: &Path,
        model: SemanticModel,
        query_vec: &[i8],
        top_k: usize,
    ) -> Vec<(String, f32)> {
        self.ensure_loaded(data_dir);
        let guard = self.lock_inner();
        let Some((_, data)) = guard.loaded.as_ref() else {
            return Vec::new();
        };
        if data.model != model || data.dim != query_vec.len() || data.entries.is_empty() {
            return Vec::new();
        }
        let mut scored: Vec<(String, f32)> = data
            .entries
            .iter()
            .filter_map(|(id, entry)| {
                if entry.vector.len() != query_vec.len() {
                    return None;
                }
                let sim = cosine_i8(query_vec, &entry.vector);
                Some((id.clone(), sim))
            })
            .collect();
        scored.sort_by(|a, b| {
            b.1.partial_cmp(&a.1)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.0.cmp(&b.0))
        });
        scored.truncate(top_k);
        scored
    }

    pub(super) fn clear(&self, data_dir: &Path) {
        let path = Self::path_for(data_dir);
        let _io = self.lock_io();
        {
            let mut guard = self.lock_inner();
            guard.epoch = guard.epoch.wrapping_add(1);
            guard.loaded = Some((path.clone(), IndexData::default()));
        }
        let _ = fs::remove_file(&path);
    }
}

fn write_index_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let Some(parent) = path.parent() else {
        return Ok(());
    };
    fs::create_dir_all(parent)?;
    let tmp = parent.join(format!("semantic-index.{}.tmp", Uuid::new_v4()));
    let res = (|| -> std::io::Result<()> {
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
        let mut f = opts.open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)?;
        Ok(())
    })();
    if res.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    res
}

fn encode_binary(data: &IndexData) -> Option<Vec<u8>> {
    let model_bytes = data.model.as_setting().as_bytes();
    let model_len = u16::try_from(model_bytes.len()).ok()?;
    let dim = u16::try_from(data.dim).ok()?;
    let valid: Vec<(&String, &VectorEntry)> = data
        .entries
        .iter()
        .filter(|(_, entry)| data.dim > 0 && entry.vector.len() == data.dim)
        .collect();
    let count = u32::try_from(valid.len()).ok()?;

    let mut out = Vec::with_capacity(16 + valid.len() * (70 + data.dim));
    out.extend_from_slice(MAGIC);
    out.push(FORMAT_VERSION);
    out.extend_from_slice(&model_len.to_le_bytes());
    out.extend_from_slice(model_bytes);
    out.extend_from_slice(&dim.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());

    for (id, entry) in valid {
        let id_bytes = id.as_bytes();
        let id_len = u16::try_from(id_bytes.len()).ok()?;
        out.extend_from_slice(&id_len.to_le_bytes());
        out.extend_from_slice(id_bytes);
        out.extend_from_slice(&entry.body_sha256);
        for &v in &entry.vector {
            out.push(v as u8);
        }
    }
    Some(out)
}

fn load_binary(path: &Path) -> Option<IndexData> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_INDEX_FILE_BYTES {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    decode_binary(&bytes)
}

fn take<'a>(slice: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
    let head = slice.get(..n)?;
    *slice = slice.get(n..)?;
    Some(head)
}

fn take_u16(slice: &mut &[u8]) -> Option<u16> {
    let b: [u8; 2] = take(slice, 2)?.try_into().ok()?;
    Some(u16::from_le_bytes(b))
}

fn take_u32(slice: &mut &[u8]) -> Option<u32> {
    let b: [u8; 4] = take(slice, 4)?.try_into().ok()?;
    Some(u32::from_le_bytes(b))
}

fn decode_binary(mut bytes: &[u8]) -> Option<IndexData> {
    if take(&mut bytes, 4)? != MAGIC {
        return None;
    }
    let ver = *take(&mut bytes, 1)?.first()?;
    if ver != FORMAT_VERSION {
        return None;
    }
    let model_len = usize::from(take_u16(&mut bytes)?);
    let model_str = std::str::from_utf8(take(&mut bytes, model_len)?).ok()?;
    let model = SemanticModel::parse_exact(model_str)?;
    let dim = usize::from(take_u16(&mut bytes)?);
    if dim > MAX_DIM {
        return None;
    }
    let count = usize::try_from(take_u32(&mut bytes)?).ok()?;
    if dim == 0 && count > 0 {
        return None;
    }
    let mut entries = HashMap::with_capacity(count.min(65536));
    for _ in 0..count {
        let id_len = usize::from(take_u16(&mut bytes)?);
        let id = std::str::from_utf8(take(&mut bytes, id_len)?)
            .ok()?
            .to_string();
        let sha: [u8; 32] = take(&mut bytes, 32)?.try_into().ok()?;
        let raw_vec = take(&mut bytes, dim)?;
        let vector: Vec<i8> = raw_vec.iter().map(|&b| b as i8).collect();
        entries.insert(
            id,
            VectorEntry {
                body_sha256: sha,
                vector,
            },
        );
    }
    if !bytes.is_empty() {
        return None;
    }
    Some(IndexData {
        model,
        dim,
        entries,
    })
}

#[cfg(test)]
#[path = "index_tests.rs"]
mod tests;
