use super::*;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[test]
fn production_accepts_only_https_without_credentials_query_or_fragment() {
    for bad in [
        "http://127.0.0.1:8888",
        "file:///tmp/invalid",
        "https://foo:bar@example.test",
        "https://example.test/?login=test",
        "https://example.test/#page",
        "?bad-url",
    ] {
        assert!(matches!(SyncHttp::new(bad), Err(HttpError::InvalidBase)));
    }
    let http = SyncHttp::new("https://example.test/kinige/").unwrap();
    assert_eq!(
        http.post(&["login", "params"], None)
            .unwrap()
            .build()
            .unwrap()
            .url()
            .as_str(),
        "https://example.test/kinige/v1/login/params"
    );
}

#[test]
fn saved_tokens_are_strict_and_marked_sensitive_when_used() {
    let encoded = URL_SAFE_NO_PAD.encode([4; 32]);
    let token = Token::from_base64(&encoded).unwrap();
    assert_eq!(format!("{token:?}"), "Token(<redacted>)");
    assert!(Token::from_base64(&format!("{encoded}=")).is_err());
    assert!(Token::from_base64("wrong length").is_err());
    let http = SyncHttp::new("https://example.test").unwrap();
    let request = http.post(&["pull"], Some(&token)).unwrap().build().unwrap();
    let auth = request.headers().get(AUTHORIZATION).unwrap();
    assert!(auth.is_sensitive());
    assert_eq!(auth.to_str().unwrap(), format!("Bearer {encoded}"));
    assert_eq!(
        request
            .headers()
            .get("user-agent")
            .map(|v| v.to_str().unwrap()),
        None
    );
}

#[tokio::test]
async fn the_transport_enforces_the_reply_cap_and_does_not_follow_redirects() {
    let oversized = round_trip(
        "HTTP/1.1 200 OK\r\nContent-Length: 9000\r\nConnection: close\r\n\r\n",
        100,
    )
    .await;
    assert_eq!(oversized, Err(HttpError::TooLarge));
    let redirect = round_trip("HTTP/1.1 302 Found\r\nLocation: /different\r\nContent-Length: 0\r\nConnection: close\r\n\r\n", 100).await;
    assert_eq!(redirect, Err(HttpError::Rejected(Rejection::Other)));
    let limited = round_trip("HTTP/1.1 429 Too Many Requests\r\nRetry-After: 11\r\nContent-Length: 0\r\nConnection: close\r\n\r\n", 100).await;
    assert_eq!(
        limited,
        Err(HttpError::RateLimited(Some(Duration::from_secs(11))))
    );
}

async fn round_trip(answer: &'static str, cap: usize) -> Result<Value, HttpError> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let (mut conn, _) = listener.accept().await.unwrap();
        let mut request = Vec::new();
        let mut buf = [0u8; 1024];
        while !request.ends_with(b"{}") {
            let count = conn.read(&mut buf).await.unwrap();
            assert_ne!(count, 0);
            request.extend_from_slice(&buf[..count]);
        }
        let request = String::from_utf8(request).unwrap();
        assert!(request.starts_with("POST /v1/pull HTTP/1.1"));
        assert!(request.contains("user-agent: kinige-dev\r\n"));
        conn.write_all(answer.as_bytes()).await.unwrap();
    });
    let http = SyncHttp::with_base(&endpoint, false).unwrap();
    let reply = http.json(&["pull"], None, &json!({}), cap).await;
    server.await.unwrap();
    reply
}
