use super::*;
use kinige_crypto::header::{GroupStamp, Kind};
use kinige_crypto::secret::DekKey;
use kinige_crypto::{AccountId, Dek, Operation, seal_operation};
use std::collections::BTreeMap;
use uuid::Uuid;

#[test]
fn binary_frames_carry_the_original_envelope_bytes_and_routing() {
    let id = "aa5f356e-eed7-4091-990f-541b9d7229f1";
    let op_id = "6a8d217f-fa70-4c5d-a3d8-e7845b9c6382";
    let op = Operation {
        header: Header {
            entity: "message".into(),
            id: id.into(),
            op: op_id.into(),
            kind: Kind::Upsert,
            groups: BTreeMap::from([(
                "body".into(),
                GroupStamp {
                    h: format!("1700000000000-00000-{id}"),
                    sv: 1,
                },
            )]),
            purged_of: None,
            blob: None,
        },
        groups: BTreeMap::from([("body".into(), "{}".into())]),
    };
    let account = AccountId::from_bytes(*Uuid::new_v4().as_bytes());
    let dek = Dek::new(1, DekKey::from_bytes([7; 32])).unwrap();
    let envelope = seal_operation(&account, &dek, &op).unwrap();
    let bytes = OutboxEntry {
        op_id: op_id.into(),
        envelope: envelope.clone(),
    };
    let (framed, count) = frames(&[bytes]).unwrap();
    assert_eq!(count, 1);
    let mut expected = b"\x07message".to_vec();
    expected.extend(uuid_bytes(id).unwrap());
    expected.extend(uuid_bytes(op_id).unwrap());
    expected.extend((envelope.len() as u32).to_be_bytes());
    expected.extend(envelope);
    assert_eq!(framed, expected);
    assert_eq!(
        frames(&[OutboxEntry {
            op_id: op_id.into(),
            envelope: vec![2]
        }]),
        Err(HttpError::BadResponse)
    );
}

#[test]
fn a_generation_is_a_decimal_string_and_the_lineage_must_end_there() {
    let input = r#"{"result":"generation_changed","generation":"9007199254740993","stale":true,"epoch":3,
                   "lineage":[{"generation":"9007199254740993","cut_ms":0}]}"#;
    let changed: WirePull = serde_json::from_str(input).unwrap();
    match changed.into_result().unwrap() {
        PullResponse::GenerationChanged {
            generation,
            stale,
            epoch,
            lineage,
        } => {
            assert_eq!(generation, 9_007_199_254_740_993);
            assert!(stale);
            assert_eq!(epoch, 3);
            assert_eq!(lineage[0].generation, generation);
        }
        _ => panic!("wrong pull response"),
    }
    let invalid: WirePull =
        serde_json::from_str(&input.replace("\"cut_ms\":0", "\"cut_ms\":-1")).unwrap();
    assert!(matches!(invalid.into_result(), Err(HttpError::BadResponse)));
}
