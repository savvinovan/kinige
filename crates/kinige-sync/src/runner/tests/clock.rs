use super::*;
use kinige_crypto::envelope::peek;
use kinige_crypto::header::Header;
use kinige_crypto::{AccountId, open_operation};

#[tokio::test]
async fn normal_push_restamps_the_refused_operation_after_the_clock_is_fixed() {
    let dir = tempfile::tempdir().unwrap();
    let mut options = StoreOptions::new(dir.path().join("kinige.db"), None);
    options.start_maintenance = false;
    options.start_mirror = false;
    let store = Store::open(options).unwrap();
    let mut wrong = Now::system();
    wrong.ms += 3 * hlc::SKEW_MAX_MS as i64;
    let journal_text = "Synthetic entry before the user fixed the system clock";
    let note = store.send_message(INBOX_ID, journal_text, &wrong).unwrap();
    let old_entity_id = note.id.clone();
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        serve_binding(&listener).await;
        let (socket, request_head, body) = request(&listener).await;
        assert!(request_head.starts_with("POST /v1/push "));
        let (records, _) = frames(&body, 1);
        assert_eq!(records.len(), 2);
        let inbox = records.iter().find(|op| op["entity"] == "chat").unwrap();
        let future = records.iter().find(|op| op["entity"] == "message").unwrap();
        assert_eq!(future["id"], old_entity_id);
        let results = records
            .iter()
            .map(|op| {
                if op["entity"] == "chat" {
                    json!({"op":op["op"],"result":"ok","seq":1})
                } else {
                    json!({"op":op["op"],"result":"clock_skew"})
                }
            })
            .collect::<Vec<_>>();
        reply(socket, json!({"results":results})).await;

        let (socket, request_head, _) = request(&listener).await;
        assert!(request_head.starts_with("POST /v1/pull "));
        reply(socket, page(1, vec![inbox.clone()])).await;
        let (socket, request_head, body) = request(&listener).await;
        assert!(request_head.starts_with("POST /v1/push "));
        let (records, envelopes) = frames(&body, 2);
        assert_eq!(records.len(), 1);
        assert_eq!(records[0]["id"], old_entity_id);
        assert_ne!(records[0]["op"], future["op"]);
        let header = Header::parse(peek(&envelopes[0]).unwrap().header).unwrap();
        assert!(
            header
                .groups
                .values()
                .all(|group: &kinige_crypto::header::GroupStamp| {
                    hlc::parse(&group.h).unwrap().0.l < wrong.ms as u64
                })
        );
        let op = open_operation(
            &envelopes[0],
            &AccountId::parse(ACCOUNT).unwrap(),
            &session().dek,
        )
        .unwrap();
        let body: Value = serde_json::from_str(&op.groups["body"]).unwrap();
        let core: Value = serde_json::from_str(&op.groups["core"]).unwrap();
        assert_eq!(body["body_md"], journal_text);
        assert_eq!(core["created_at"], wrong.ms);
        reply(socket, acknowledgements(&records)).await;
        let (socket, request_head, _) = request(&listener).await;
        assert!(request_head.starts_with("POST /v1/pull "));
        let mut pulled = page(2, records);
        pulled["after"] = json!(1);
        reply(socket, pulled).await;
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
    assert_eq!(runner.cycle().await.unwrap(), SyncCycle::Pulling);
    assert_eq!(runner.cycle().await.unwrap(), SyncCycle::Working);
    assert_eq!(runner.cycle().await.unwrap(), SyncCycle::Current);
    assert!(store.sync_outbox(5).unwrap().is_empty());
    server.await.unwrap();
}
