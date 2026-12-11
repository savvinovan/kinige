//! Fixed-host OpenRouter embeddings HTTP client (PRD §12+, Spike S6, slice 17).
//! Uses `.no_proxy()`, no redirects, strict 15s timeout, bounded body cap, and sensitive Authorization headers.
//! Never logs API keys, note text, or response bodies.

use kinige_crypto::secret::SecretBytes;
use kinige_domain::slice17::quantize_i8;
use kinige_domain::{ErrorCode, SemanticModel};
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderValue};
use serde_json::{Value, json};
use std::time::Duration;

const OPENROUTER_EMBEDDINGS_URL: &str = "https://openrouter.ai/api/v1/embeddings";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_RESPONSE_BYTES: usize = 4 * 1024 * 1024;
const MAX_INPUT_CHARS: usize = 4000;
const USER_AGENT: &str = concat!("kinige/", env!("CARGO_PKG_VERSION"));

fn truncate_chars(text: &str, max_chars: usize) -> &str {
    match text.char_indices().nth(max_chars) {
        Some((idx, _)) => text.get(..idx).unwrap_or(text),
        None => text,
    }
}

/// Constructs a hardened, fixed-auth OpenRouter HTTP client reused across embedding batches.
pub(super) fn build_client(api_key: &SecretBytes) -> Result<reqwest::Client, ErrorCode> {
    let key_str = std::str::from_utf8(api_key.as_slice())
        .map_err(|_| ErrorCode::OpenRouterKeyInvalid)?
        .trim();
    let mut header_bytes = Vec::with_capacity(7 + key_str.len());
    header_bytes.extend_from_slice(b"Bearer ");
    header_bytes.extend_from_slice(key_str.as_bytes());
    let mut auth = HeaderValue::from_bytes(&header_bytes).map_err(|_| {
        header_bytes.fill(0);
        ErrorCode::OpenRouterKeyInvalid
    })?;
    header_bytes.fill(0);
    auth.set_sensitive(true);

    let mut headers = HeaderMap::new();
    headers.insert(AUTHORIZATION, auth);
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    headers.insert("X-Title", HeaderValue::from_static("Kinige"));

    reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(REQUEST_TIMEOUT)
        .user_agent(USER_AGENT)
        .default_headers(headers)
        .build()
        .map_err(|_| ErrorCode::SemanticRequestFailed)
}

/// Calls OpenRouter `/api/v1/embeddings` for a batch of input texts and returns quantized `i8` vectors in matching order.
pub(super) async fn embed_batch(
    client: &reqwest::Client,
    model: SemanticModel,
    inputs: &[String],
) -> Result<Vec<Vec<i8>>, ErrorCode> {
    if inputs.is_empty() {
        return Ok(Vec::new());
    }
    let trimmed_inputs: Vec<&str> = inputs
        .iter()
        .map(|s| truncate_chars(s.trim(), MAX_INPUT_CHARS))
        .collect();
    let payload = json!({
        "model": model.as_openrouter_id(),
        "input": trimmed_inputs,
    });
    let body_bytes = serde_json::to_vec(&payload).map_err(|_| ErrorCode::SemanticRequestFailed)?;

    let fut = async {
        let mut resp = client
            .post(OPENROUTER_EMBEDDINGS_URL)
            .body(body_bytes)
            .send()
            .await
            .map_err(|_| ErrorCode::SemanticRequestFailed)?;
        let status = resp.status();
        if status.as_u16() == 401 || status.as_u16() == 403 {
            return Err(ErrorCode::OpenRouterKeyInvalid);
        }
        if status.as_u16() == 429 {
            return Err(ErrorCode::SemanticRateLimited);
        }
        if !status.is_success() {
            return Err(ErrorCode::SemanticRequestFailed);
        }
        let mut buf = Vec::with_capacity(16 * 1024);
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|_| ErrorCode::SemanticRequestFailed)?
        {
            if buf.len().saturating_add(chunk.len()) > MAX_RESPONSE_BYTES {
                return Err(ErrorCode::SemanticRequestFailed);
            }
            buf.extend_from_slice(&chunk);
        }
        parse_embeddings_response(&buf, inputs.len())
    };

    tokio::time::timeout(REQUEST_TIMEOUT, fut)
        .await
        .map_err(|_| ErrorCode::SemanticRequestFailed)?
}

fn parse_embeddings_response(bytes: &[u8], expected_len: usize) -> Result<Vec<Vec<i8>>, ErrorCode> {
    let root: Value =
        serde_json::from_slice(bytes).map_err(|_| ErrorCode::SemanticRequestFailed)?;
    let data = root
        .get("data")
        .and_then(Value::as_array)
        .ok_or(ErrorCode::SemanticRequestFailed)?;
    if data.len() != expected_len {
        return Err(ErrorCode::SemanticRequestFailed);
    }

    let mut ordered: Vec<Option<Vec<i8>>> = vec![None; expected_len];
    for (fallback_idx, item) in data.iter().enumerate() {
        let idx = item
            .get("index")
            .and_then(Value::as_u64)
            .and_then(|v| usize::try_from(v).ok())
            .unwrap_or(fallback_idx);
        let raw_emb = item
            .get("embedding")
            .and_then(Value::as_array)
            .ok_or(ErrorCode::SemanticRequestFailed)?;
        let mut floats = Vec::with_capacity(raw_emb.len());
        for v in raw_emb {
            let f = v.as_f64().ok_or(ErrorCode::SemanticRequestFailed)? as f32;
            floats.push(f);
        }
        let quantized = quantize_i8(&floats).ok_or(ErrorCode::SemanticRequestFailed)?;
        let slot = ordered
            .get_mut(idx)
            .ok_or(ErrorCode::SemanticRequestFailed)?;
        *slot = Some(quantized);
    }

    ordered
        .into_iter()
        .map(|slot| slot.ok_or(ErrorCode::SemanticRequestFailed))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_out_of_order_embeddings_response() {
        let raw = br#"{
            "data": [
                {"index": 1, "embedding": [0.0, 1.0, 0.0]},
                {"index": 0, "embedding": [1.0, 0.0, 0.0]}
            ]
        }"#;
        let out = parse_embeddings_response(raw, 2).unwrap();
        assert_eq!(out.len(), 2);
        assert_eq!(out.first().unwrap(), &vec![127, 0, 0]);
        assert_eq!(out.get(1).unwrap(), &vec![0, 127, 0]);
    }
}
