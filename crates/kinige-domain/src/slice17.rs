//! DTOs and pure vector-ranking math for Slice 17:
//! opt-in semantic search (PRD §12+, Spike S6) and chat trash (`delete_chat` / `restore_chat` / `purge_chat`).

use crate::api::{ChatSummary, SearchHit};
use crate::chat_color::ChatColor;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use ts_rs::TS;

/// A custom chat currently in the 30-day trash (PRD §2.1, slice 17).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "TrashedChat.ts")]
pub struct TrashedChat {
    pub id: String,
    pub title: String,
    pub icon: Option<String>,
    pub color: ChatColor,
    /// Number of non-deleted entries currently inside this trashed chat.
    #[ts(type = "number")]
    pub message_count: i64,
    #[ts(type = "number")]
    pub deleted_at: i64,
    #[ts(type = "number")]
    pub days_left: i64,
}

/// Supported OpenRouter embedding models (PRD §14 Spike S6).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export, export_to = "SemanticModel.ts")]
pub enum SemanticModel {
    #[default]
    TextEmbedding3Small,
    BgeM3,
    Qwen3Embedding8b,
}

impl SemanticModel {
    pub fn as_openrouter_id(self) -> &'static str {
        match self {
            Self::TextEmbedding3Small => "openai/text-embedding-3-small",
            Self::BgeM3 => "baai/bge-m3",
            Self::Qwen3Embedding8b => "qwen/qwen3-embedding-8b",
        }
    }

    pub fn as_setting(self) -> &'static str {
        match self {
            Self::TextEmbedding3Small => "text_embedding_3_small",
            Self::BgeM3 => "bge_m3",
            Self::Qwen3Embedding8b => "qwen3_embedding_8b",
        }
    }

    pub fn parse_exact(raw: &str) -> Option<Self> {
        match raw.trim() {
            "text_embedding_3_small"
            | "text_embedding3_small"
            | "openai/text-embedding-3-small" => Some(Self::TextEmbedding3Small),
            "bge_m3" | "baai/bge-m3" => Some(Self::BgeM3),
            "qwen3_embedding_8b" | "qwen3_embedding8b" | "qwen/qwen3-embedding-8b" => {
                Some(Self::Qwen3Embedding8b)
            }
            _ => None,
        }
    }

    pub fn from_setting(raw: &str) -> Self {
        Self::parse_exact(raw).unwrap_or(Self::TextEmbedding3Small)
    }
}

/// Current status of opt-in semantic search shown in Settings (slice 17).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "SemanticStatus.ts")]
pub struct SemanticStatus {
    pub enabled: bool,
    pub model: SemanticModel,
    pub has_key: bool,
    #[ts(type = "number")]
    pub indexed_count: i64,
    #[ts(type = "number")]
    pub total_eligible: i64,
    /// True on Linux when no OS Secret Service is available and the key is stored in a `0600` file (PRD §12.3).
    pub using_file_fallback: bool,
}

/// Summary returned after incrementally building or rebuilding the local semantic index.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "SemanticIndexReport.ts")]
pub struct SemanticIndexReport {
    #[ts(type = "number")]
    pub indexed: i64,
    #[ts(type = "number")]
    pub skipped: i64,
    #[ts(type = "number")]
    pub removed: i64,
    #[ts(type = "number")]
    pub total_indexed: i64,
}

/// Result of a hybrid (FTS5 + semantic) search query.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "SemanticSearchPage.ts")]
pub struct SemanticSearchPage {
    pub chats: Vec<ChatSummary>,
    pub hits: Vec<SearchHit>,
    /// Message IDs matched primarily by semantic similarity (rendered with a quiet "By meaning" badge).
    pub semantic_ids: Vec<String>,
    /// True when the embedding request failed and results gracefully fell back to FTS5.
    pub degraded: bool,
}

/// Validates an OpenRouter API key shape without logging it (trimmed, printable ASCII, reasonable length).
pub fn is_valid_openrouter_key(raw: &str) -> bool {
    let trimmed = raw.trim();
    (16..=512).contains(&trimmed.len())
        && trimmed
            .bytes()
            .all(|b| b.is_ascii_graphic() && !b.is_ascii_whitespace())
}

/// Quantizes a float32 embedding into L2-normalized `i8` values in `[-127, 127]` (Spike S6: 4x smaller on disk).
pub fn quantize_i8(values: &[f32]) -> Option<Vec<i8>> {
    if values.is_empty() || values.len() > 8192 {
        return None;
    }
    let mut sq_sum = 0.0f64;
    for &v in values {
        if !v.is_finite() {
            return None;
        }
        let d = f64::from(v);
        sq_sum += d * d;
    }
    let norm = sq_sum.sqrt();
    if !norm.is_finite() || norm <= 1e-12 {
        return None;
    }
    let mut out = Vec::with_capacity(values.len());
    for &v in values {
        let normalized = (f64::from(v) / norm).clamp(-1.0, 1.0);
        let q = (normalized * 127.0).round().clamp(-127.0, 127.0) as i8;
        out.push(q);
    }
    Some(out)
}

/// Cosine similarity between two quantized `i8` unit vectors (in `[-1.0, 1.0]`).
pub fn cosine_i8(a: &[i8], b: &[i8]) -> f32 {
    if a.is_empty() || a.len() != b.len() {
        return 0.0;
    }
    let mut dot = 0i64;
    let mut na = 0i64;
    let mut nb = 0i64;
    for (&x, &y) in a.iter().zip(b.iter()) {
        let xi = i64::from(x);
        let yi = i64::from(y);
        dot += xi * yi;
        na += xi * xi;
        nb += yi * yi;
    }
    if na == 0 || nb == 0 {
        return 0.0;
    }
    let denom = (na as f64).sqrt() * (nb as f64).sqrt();
    if denom <= 0.0 {
        0.0
    } else {
        (dot as f64 / denom) as f32
    }
}

/// Reciprocal Rank Fusion (RRF) combining FTS5 keyword ranks and semantic similarity ranks.
/// Returns `(ordered_ids, semantic_only_ids)` capped to `limit`.
pub fn fuse_rrf(
    fts_ids: &[String],
    semantic_ranked: &[(String, f32)],
    min_similarity: f32,
    limit: usize,
) -> (Vec<String>, Vec<String>) {
    const K: f64 = 60.0;
    let mut scores: HashMap<&str, f64> = HashMap::new();
    let mut in_fts: HashMap<&str, bool> = HashMap::new();

    for (rank, id) in fts_ids.iter().enumerate() {
        *scores.entry(id.as_str()).or_insert(0.0) += 1.0 / (K + (rank as f64) + 1.0);
        in_fts.insert(id.as_str(), true);
    }
    for (rank, (id, sim)) in semantic_ranked.iter().enumerate() {
        if *sim < min_similarity {
            continue;
        }
        *scores.entry(id.as_str()).or_insert(0.0) += 1.0 / (K + (rank as f64) + 1.0);
    }

    let mut ranked: Vec<(&str, f64)> = scores.into_iter().collect();
    ranked.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.0.cmp(b.0))
    });
    ranked.truncate(limit);

    let ordered: Vec<String> = ranked.iter().map(|(id, _)| (*id).to_string()).collect();
    let semantic_only: Vec<String> = ranked
        .iter()
        .filter(|(id, _)| !in_fts.contains_key(*id))
        .map(|(id, _)| (*id).to_string())
        .collect();
    (ordered, semantic_only)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quantize_and_cosine_preserve_direction() {
        let a = quantize_i8(&[1.0, 0.0, 0.0, 0.5]).unwrap();
        let b = quantize_i8(&[2.0, 0.0, 0.0, 1.0]).unwrap();
        let c = quantize_i8(&[0.0, 1.0, 0.0, 0.0]).unwrap();
        assert!(cosine_i8(&a, &b) > 0.99);
        assert!(cosine_i8(&a, &c).abs() < 0.02);
        assert!(quantize_i8(&[0.0, 0.0]).is_none());
        assert!(quantize_i8(&[f32::NAN, 1.0]).is_none());
    }

    #[test]
    fn rrf_fuses_keyword_and_semantic_and_marks_semantic_only() {
        let fts = vec!["m1".into(), "m2".into()];
        let sem = vec![
            ("m2".into(), 0.85),
            ("m3".into(), 0.72),
            ("m4".into(), 0.10),
        ];
        let (ordered, sem_only) = fuse_rrf(&fts, &sem, 0.25, 10);
        assert_eq!(ordered[0], "m2");
        assert!(ordered.contains(&"m1".to_string()));
        assert!(ordered.contains(&"m3".to_string()));
        assert!(!ordered.contains(&"m4".to_string()));
        assert_eq!(sem_only, vec!["m3".to_string()]);
    }

    #[test]
    fn validates_openrouter_key_shape() {
        assert!(is_valid_openrouter_key("test-openrouter-placeholder-token"));
        assert!(!is_valid_openrouter_key("short"));
        assert!(!is_valid_openrouter_key("test-token has space inside"));
        assert!(!is_valid_openrouter_key("test-token-line\nbreak12345"));
    }
}
