use super::*;
use crate::Rejection;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use kinige_crypto::blob::seal_blob;
use kinige_crypto::secret::BlobKey;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[tokio::test]
async fn only_the_persisted_blob_suffix_is_sent_after_probing_partial_upload() {
    let key = BlobKey::from_bytes([4; 32]);
    let sealed = seal_blob(&[3; 20], &key).unwrap();
    let size = sealed.len() as u64;
    let offset = 700;
    let part = sealed[offset..].to_vec();
    let uploaded = part.clone();
    let id = Uuid::new_v4();
    let status_body = format!(r#"{{"state":"uploading","size":{size},"received":{offset}}}"#);
    let published = format!(r#"{{"result":"published","received":{size}}}"#);
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        respond(
            &listener,
            "200 OK",
            "",
            status_body.as_bytes(),
            |head, body| {
                assert!(head.starts_with(&format!("GET /v1/blobs/{id}/status HTTP/1.1")));
                assert!(body.is_empty());
            },
        )
        .await;
        respond(
            &listener,
            "200 OK",
            "",
            published.as_bytes(),
            |head, body| {
                assert!(head.starts_with(&format!("PUT /v1/blobs/{id} HTTP/1.1")));
                assert!(head.contains(&format!("x-kinige-blob-size: {size}\r\n")));
                assert!(head.contains(&format!("x-kinige-blob-offset: {offset}\r\n")));
                assert_eq!(body, part);
            },
        )
        .await;
    });
    let http = SyncHttp::with_base(&endpoint, false).unwrap();
    let token = token();
    let status = http.blob_status(&token, id).await.unwrap();
    assert_eq!(status.state, BlobState::Uploading);
    let result = http
        .upload_blob_chunk(&token, id, size, status.received, uploaded)
        .await
        .unwrap();
    assert_eq!(result.state, BlobState::Published);
    server.await.unwrap();
}

#[tokio::test]
async fn a_download_range_must_match_and_quota_is_distinguished_from_length() {
    let id = Uuid::new_v4();
    let sealed = seal_blob(&[3; 20], &BlobKey::from_bytes([4; 32])).unwrap();
    let size = sealed.len() as u64;
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let bytes = sealed.clone();
    let server = tokio::spawn(async move {
        for total in [size, size + 1] {
            let range = format!("Content-Range: bytes 0-{}/{total}\r\n", size - 1);
            respond(
                &listener,
                "206 Partial Content",
                &range,
                &bytes,
                |head, _| {
                    assert!(head.contains(&format!("range: bytes=0-{}\r\n", size - 1)));
                },
            )
            .await;
        }
        respond(
            &listener,
            "413 Payload Too Large",
            "",
            br#"{"error":"quota"}"#,
            |_, _| {},
        )
        .await;
    });
    let http = SyncHttp::with_base(&endpoint, false).unwrap();
    let token = token();
    assert_eq!(
        http.download_blob_chunk(&token, id, size, 0).await.unwrap(),
        sealed
    );
    assert_eq!(
        http.download_blob_chunk(&token, id, size, 0).await,
        Err(HttpError::BadResponse)
    );
    assert_eq!(
        http.upload_blob_chunk(&token, id, size, 0, sealed).await,
        Err(HttpError::Rejected(Rejection::Quota))
    );
    server.await.unwrap();
}

fn token() -> Token {
    Token::from_base64(&URL_SAFE_NO_PAD.encode([4; 32])).unwrap()
}

#[tokio::test]
async fn retiring_a_blob_can_be_retried_after_the_server_releases_staging() {
    let id = Uuid::new_v4();
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        for (status, response) in [
            ("409 Conflict", r#"{"error":"busy"}"#),
            ("200 OK", "{}"),
            ("200 OK", "{}"),
        ] {
            respond(&listener, status, "", response.as_bytes(), |head, body| {
                assert!(head.starts_with(&format!("DELETE /v1/blobs/{id} HTTP/1.1")));
                assert!(head.contains(&format!(
                    "authorization: Bearer {}\r\n",
                    token().as_base64()
                )));
                assert!(body.is_empty());
            })
            .await;
        }
    });
    let http = SyncHttp::with_base(&endpoint, false).unwrap();
    let token = token();
    assert_eq!(
        http.retire_blob(&token, id).await,
        Err(HttpError::Rejected(Rejection::Busy))
    );
    http.retire_blob(&token, id).await.unwrap();
    http.retire_blob(&token, id).await.unwrap();
    server.await.unwrap();
}

async fn respond(
    listener: &TcpListener,
    status: &str,
    extra_headers: &str,
    body: &[u8],
    check: impl FnOnce(&str, &[u8]),
) {
    let (mut stream, _) = listener.accept().await.unwrap();
    let mut request = Vec::new();
    let mut buffer = [0u8; 4096];
    let split = loop {
        let read = stream.read(&mut buffer).await.unwrap();
        assert!(read > 0);
        request.extend_from_slice(&buffer[..read]);
        if let Some(at) = request.windows(4).position(|word| word == b"\r\n\r\n") {
            break at + 4;
        }
    };
    let head = String::from_utf8(request[..split].to_vec()).unwrap();
    let length = head
        .lines()
        .find_map(|line| line.strip_prefix("content-length: "))
        .map_or(0, |len| len.parse::<usize>().unwrap());
    while request.len() < split + length {
        let read = stream.read(&mut buffer).await.unwrap();
        assert!(read > 0);
        request.extend_from_slice(&buffer[..read]);
    }
    check(&head, &request[split..]);
    let reply = format!(
        "HTTP/1.1 {status}\r\n{extra_headers}Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(reply.as_bytes()).await.unwrap();
    stream.write_all(body).await.unwrap();
}
