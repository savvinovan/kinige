//! Bounded Rust-only HTTP. Secret headers are marked sensitive and errors carry no user-provided text or URLs.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use kinige_crypto::secret::SecretBytes;
use reqwest::header::{AUTHORIZATION, CONTENT_ENCODING, CONTENT_TYPE, HeaderValue, RETRY_AFTER};
use reqwest::{Client, Method, RequestBuilder, Response, StatusCode, Url, redirect::Policy};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::fmt;
use std::time::Duration;

pub(crate) const ACCOUNT_CAP: usize = 16 * 1024;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(40);

/// The server's opaque 32-byte session token, stored in its canonical wire form.
pub struct Token(SecretBytes);

impl Token {
    pub fn from_base64(encoded: &str) -> Result<Self, HttpError> {
        if encoded.len() != 43 {
            return Err(HttpError::BadResponse);
        }
        let secret = SecretBytes::new(
            URL_SAFE_NO_PAD
                .decode(encoded)
                .map_err(|_| HttpError::BadResponse)?,
        );
        if secret.len() != 32 {
            return Err(HttpError::BadResponse);
        }
        Ok(Self(SecretBytes::new(encoded.as_bytes().to_vec())))
    }

    pub fn as_base64(&self) -> &str {
        std::str::from_utf8(self.0.as_slice()).unwrap_or_default()
    }
}

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Token(<redacted>)")
    }
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rejection {
    AccountIdTaken,
    LoginTaken,
    ProfileDowngrade,
    VersionConflict,
    PackageMismatch,
    Quota,
    Busy,
    Gone,
    OffsetGap,
    SizeMismatch,
    NotFound,
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum HttpError {
    InvalidBase,
    Offline,
    Auth,
    RateLimited(Option<Duration>),
    TooLarge,
    BadResponse,
    Rejected(Rejection),
    Server,
}

impl fmt::Display for HttpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidBase => "invalid sync server address",
            Self::Offline => "sync server unavailable",
            Self::Auth => "sync authentication refused",
            Self::RateLimited(_) => "sync server rate limited the request",
            Self::TooLarge => "sync request or response exceeds its limit",
            Self::BadResponse => "invalid sync response",
            Self::Rejected(_) => "sync server refused the request",
            Self::Server => "sync server error",
        })
    }
}

impl std::error::Error for HttpError {}

/// A single HTTPS origin or reverse proxy prefix chosen by the user. Redirects are disabled on every call.
#[derive(Clone)]
pub struct SyncHttp {
    base: Url,
    client: Client,
}

impl SyncHttp {
    pub fn new(base: &str) -> Result<Self, HttpError> {
        Self::with_base(base, true)
    }

    pub(crate) fn with_base(base: &str, require_tls: bool) -> Result<Self, HttpError> {
        let base = Url::parse(base).map_err(|_| HttpError::InvalidBase)?;
        if !match base.scheme() {
            "https" => true,
            "http" if !require_tls => base
                .host_str()
                .is_some_and(|host| matches!(host, "127.0.0.1" | "[::1]")),
            _ => false,
        } || base.host_str().is_none()
            || base.as_str().len() > 1024
            || !base.username().is_empty()
            || base.password().is_some()
            || base.query().is_some()
            || base.fragment().is_some()
        {
            return Err(HttpError::InvalidBase);
        }
        let builder = Client::builder()
            .redirect(Policy::none())
            .retry(reqwest::retry::never())
            .https_only(require_tls)
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(REQUEST_TIMEOUT)
            .user_agent("kinige-dev");
        let builder = if require_tls {
            builder
        } else {
            builder.no_proxy()
        };
        let client = builder.build().map_err(|_| HttpError::Offline)?;
        Ok(Self { base, client })
    }

    pub fn endpoint(&self) -> &str {
        self.base.as_str()
    }

    pub(crate) fn post(
        &self,
        path: &[&str],
        token: Option<&Token>,
    ) -> Result<RequestBuilder, HttpError> {
        self.request(Method::POST, path, token)
    }

    pub(crate) fn request(
        &self,
        method: Method,
        path: &[&str],
        token: Option<&Token>,
    ) -> Result<RequestBuilder, HttpError> {
        let mut url = self.base.clone();
        url.path_segments_mut()
            .map_err(|_| HttpError::InvalidBase)?
            .pop_if_empty()
            .push("v1")
            .extend(path);
        let request = self.client.request(method, url);
        let Some(token) = token else {
            return Ok(request);
        };
        let value = SecretBytes::new(format!("Bearer {}", token.as_base64()).into_bytes());
        let mut header =
            HeaderValue::from_bytes(value.as_slice()).map_err(|_| HttpError::BadResponse)?;
        header.set_sensitive(true);
        Ok(request.header(AUTHORIZATION, header))
    }

    pub(crate) async fn json<I: Serialize + ?Sized, O: DeserializeOwned>(
        &self,
        path: &[&str],
        token: Option<&Token>,
        data: &I,
        response_cap: usize,
    ) -> Result<O, HttpError> {
        let payload = serde_json::to_vec(&data).map_err(|_| HttpError::BadResponse)?;
        self.json_bytes(path, token, payload, response_cap).await
    }

    pub(crate) async fn json_bytes<O: DeserializeOwned>(
        &self,
        path: &[&str],
        token: Option<&Token>,
        payload: Vec<u8>,
        response_cap: usize,
    ) -> Result<O, HttpError> {
        if payload.len() > ACCOUNT_CAP {
            return Err(HttpError::TooLarge);
        }
        let request = self
            .post(path, token)?
            .header(CONTENT_TYPE, "application/json")
            .body(payload);
        let body = exchange(request, response_cap).await?;
        serde_json::from_slice(&body).map_err(|_| HttpError::BadResponse)
    }
}

pub(crate) async fn exchange(request: RequestBuilder, cap: usize) -> Result<Vec<u8>, HttpError> {
    bounded(successful_response(request).await?, cap).await
}

pub(crate) async fn successful_response(request: RequestBuilder) -> Result<Response, HttpError> {
    let response = request.send().await.map_err(|_| HttpError::Offline)?;
    let status = response.status();
    match status {
        StatusCode::UNAUTHORIZED => return Err(HttpError::Auth),
        StatusCode::TOO_MANY_REQUESTS => {
            let wait = response
                .headers()
                .get(RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse().ok());
            return Err(HttpError::RateLimited(wait.map(Duration::from_secs)));
        }
        _ if status.is_server_error() => return Err(HttpError::Server),
        _ if status.is_success() => return Ok(response),
        _ => {}
    }
    #[derive(Deserialize)]
    struct ErrorBody {
        error: Rejection,
    }
    let body = bounded(response, ACCOUNT_CAP).await?;
    let error =
        serde_json::from_slice::<ErrorBody>(&body).map_or(Rejection::Other, |body| body.error);
    if status == StatusCode::PAYLOAD_TOO_LARGE && error != Rejection::Quota {
        return Err(HttpError::TooLarge);
    }
    Err(HttpError::Rejected(error))
}

pub(crate) async fn bounded(mut response: Response, cap: usize) -> Result<Vec<u8>, HttpError> {
    if response
        .headers()
        .get(CONTENT_ENCODING)
        .is_some_and(|header| header != "identity")
    {
        return Err(HttpError::BadResponse);
    }
    if response
        .content_length()
        .is_some_and(|length| length > cap as u64)
    {
        return Err(HttpError::TooLarge);
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| HttpError::Offline)? {
        if body.len().saturating_add(chunk.len()) > cap {
            return Err(HttpError::TooLarge);
        }
        body.extend(chunk);
    }
    Ok(body)
}

#[cfg(test)]
mod tests;
