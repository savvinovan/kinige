use super::*;
use crate::Token;
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use kinige_crypto::secret::DekKey;
use kinige_crypto::{Dek, Profile};
use kinige_domain::groups::INBOX_ID;
use kinige_store::StoreOptions;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use uuid::Uuid;

const ACCOUNT: &str = "a261e4bf-bae7-4845-bfe9-9eea4e4cd15a";

#[tokio::test]
async fn the_runner_pulls_to_head_then_consumes_a_lost_ack_from_the_next_pull() {
    let dir = tempfile::tempdir().unwrap();
    let mut options = StoreOptions::new(dir.path().join("kinige.db"), None);
    options.start_maintenance = false;
    options.start_mirror = false;
    let store = Store::open(options).unwrap();
    store
        .send_message(INBOX_ID, "synthetic runner note", &Now::system())
        .unwrap();
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(serve_lost_ack(listener));
    let runner = SyncRunner::new(
        SyncHttp::with_base(&endpoint, false).unwrap(),
        store.clone(),
        session(),
    )
    .await
    .unwrap();
    assert_eq!(runner.cycle().await.unwrap(), SyncCycle::Pulling);
    assert_eq!(store.sync_position().unwrap().unwrap().generation, 9);
    for _ in 0..4 {
        assert_eq!(runner.cycle().await.unwrap(), SyncCycle::Preparing);
    }
    assert_eq!(
        store.sync_position().unwrap().unwrap().binding,
        BindingStage::Complete
    );
    let before = store.sync_record_outbox(10).unwrap();
    let expected: Vec<_> = before.into_iter().map(|row| row.envelope).collect();
    assert_eq!(expected.len(), 2);
    assert_eq!(
        runner.cycle().await,
        Err(SyncError::Http(HttpError::Offline))
    );
    let retries: Vec<_> = store
        .sync_record_outbox(10)
        .unwrap()
        .into_iter()
        .map(|row| row.envelope)
        .collect();
    assert_eq!(retries, expected);
    assert_eq!(runner.cycle().await.unwrap(), SyncCycle::Current);
    assert!(store.sync_outbox(10).unwrap().is_empty());
    assert_eq!(store.sync_position().unwrap().unwrap().cursor, 2);
    assert_eq!(server.await.unwrap(), expected);
}

async fn serve_lost_ack(listener: TcpListener) -> Vec<Vec<u8>> {
    serve_binding(&listener).await;
    let (stream, head, frame) = request(&listener).await;
    assert!(head.starts_with("POST /v1/push "));
    drop(stream);
    let (items, envelopes) = frames(&frame, 1);
    let (stream, head, payload) = request(&listener).await;
    assert!(head.starts_with("POST /v1/pull "));
    let pull: Value = serde_json::from_slice(&payload).unwrap();
    assert_eq!(pull["after"], 0);
    reply(stream, page(envelopes.len() as i64, items)).await;
    envelopes
}

#[tokio::test]
async fn attachment_publication_never_blocks_ordinary_envelopes_or_precedes_its_blob() {
    let dir = tempfile::tempdir().unwrap();
    let mut options = StoreOptions::new(dir.path().join("kinige.db"), None);
    options.start_maintenance = false;
    options.start_mirror = false;
    let store = Store::open(options).unwrap();
    let path = dir.path().join("file.txt");
    let bytes = b"synthetic file";
    std::fs::write(&path, bytes).unwrap();
    let now = Now::system();
    let file = store.attach_path(INBOX_ID, &path, &now).unwrap();
    store
        .send_entry(
            INBOX_ID,
            "entry with attachment",
            None,
            std::slice::from_ref(&file.id),
            &now,
        )
        .unwrap();
    let blob = store.sync_blob(&file.id).unwrap();
    let id = blob.remote_id;
    let size = blob.ciphertext_size;

    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        serve_binding(&listener).await;
        let (stream, head, frame) = request(&listener).await;
        assert!(head.starts_with("POST /v1/push "));
        let (records, _) = frames(&frame, 1);
        assert_eq!(records.len(), 2);
        assert!(records.iter().all(|op| op["entity"] != "attachment"));
        reply(stream, acknowledgements(&records)).await;

        let (stream, head, _) = request(&listener).await;
        assert!(head.starts_with(&format!("GET /v1/blobs/{id}/status ")));
        reply(stream, json!({"state":"none","size":0,"received":0})).await;
        let (stream, head, ciphertext) = request(&listener).await;
        assert!(head.starts_with(&format!("PUT /v1/blobs/{id} ")));
        assert_eq!(ciphertext.len() as u64, size);
        assert!(!ciphertext.windows(bytes.len()).any(|part| part == bytes));
        reply(stream, json!({"result":"published","received":size})).await;

        let (stream, head, frame) = request(&listener).await;
        assert!(head.starts_with("POST /v1/push "));
        let (attachment, _) = frames(&frame, 3);
        assert_eq!(attachment.len(), 1);
        assert_eq!(attachment[0]["entity"], "attachment");
        reply(stream, acknowledgements(&attachment)).await;
    });
    let runner = SyncRunner::new(
        SyncHttp::with_base(&endpoint, false).unwrap(),
        store.clone(),
        session(),
    )
    .await
    .unwrap();
    assert_eq!(runner.cycle().await.unwrap(), SyncCycle::Pulling);
    for _ in 0..4 {
        assert_eq!(runner.cycle().await.unwrap(), SyncCycle::Preparing);
    }
    assert_eq!(store.sync_file_outbox(10).unwrap().len(), 1);
    assert_eq!(runner.cycle().await.unwrap(), SyncCycle::Working);
    assert!(store.sync_file_outbox(10).unwrap().is_empty());
    assert!(
        !store
            .data_dir()
            .join("sync-blobs")
            .join(id.to_string())
            .exists()
    );
    server.await.unwrap();
}

async fn serve_binding(listener: &TcpListener) {
    let (stream, head, payload) = request(listener).await;
    assert!(head.starts_with("POST /v1/pull "));
    let pull: Value = serde_json::from_slice(&payload).unwrap();
    assert_eq!(pull["generation"], "0");
    reply(
        stream,
        json!({
            "result": "generation_changed", "generation":"9", "stale":false, "epoch":0,
            "lineage":[{"generation":"9","cut_ms":0}]
        }),
    )
    .await;

    for _ in 0..5 {
        let (stream, head, payload) = request(listener).await;
        assert!(head.starts_with("POST /v1/pull "));
        let pull: Value = serde_json::from_slice(&payload).unwrap();
        assert_eq!(
            (pull["generation"].clone(), pull["after"].clone()),
            (json!("9"), json!(0))
        );
        reply(stream, page(0, Vec::new())).await;
    }
}

fn frames(mut frame: &[u8], first: usize) -> (Vec<Value>, Vec<Vec<u8>>) {
    let mut items = Vec::new();
    let mut envelopes = Vec::new();
    while !frame.is_empty() {
        let entity_end = usize::from(frame[0]) + 1;
        let entity = std::str::from_utf8(&frame[1..entity_end]).unwrap();
        let id = Uuid::from_slice(&frame[entity_end..entity_end + 16]).unwrap();
        let op = Uuid::from_slice(&frame[entity_end + 16..entity_end + 32]).unwrap();
        let env_start = entity_end + 36;
        let length =
            u32::from_be_bytes(frame[entity_end + 32..env_start].try_into().unwrap()) as usize;
        let (envelope, rest) = frame[env_start..].split_at(length);
        items.push(
            json!({"seq": envelopes.len() + first, "entity": entity, "id": id.to_string(),
            "op": op.to_string(), "envelope": URL_SAFE_NO_PAD.encode(envelope)}),
        );
        envelopes.push(envelope.to_vec());
        frame = rest;
    }

    (items, envelopes)
}

fn acknowledgements(items: &[Value]) -> Value {
    let results: Vec<Value> = items
        .iter()
        .map(|item| json!({"op": item["op"], "seq": item["seq"], "result": "ok"}))
        .collect();
    json!({"results": results})
}

fn session() -> Session {
    Session {
        account_id: ACCOUNT.to_string(),
        login: "fixture_user".to_string(),
        profile: Profile::P1,
        credential_version: 1,
        dek: Dek::new(1, DekKey::from_bytes([4; 32])).unwrap(),
        token: Token::from_base64(&URL_SAFE_NO_PAD.encode([9; 32])).unwrap(),
    }
}

fn page(head: i64, items: Vec<Value>) -> Value {
    json!({"result": "page", "generation": "9", "after": 0, "next": head, "head": head, "epoch": 0, "items": items})
}

async fn request(listener: &TcpListener) -> (TcpStream, String, Vec<u8>) {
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
    let header = String::from_utf8(request[..split].to_vec()).unwrap();
    let size = header
        .lines()
        .find_map(|line| line.strip_prefix("content-length: "))
        .map_or(0, |value| value.parse::<usize>().unwrap());
    while request.len() < split + size {
        let read = stream.read(&mut buffer).await.unwrap();
        assert!(read > 0);
        request.extend_from_slice(&buffer[..read]);
    }
    (stream, header, request.split_off(split))
}

async fn reply(mut stream: TcpStream, data: Value) {
    let bytes = serde_json::to_vec(&data).unwrap();
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        bytes.len()
    );
    stream.write_all(head.as_bytes()).await.unwrap();
    stream.write_all(&bytes).await.unwrap();
}
