use super::*;

#[test]
fn binary_index_round_trips_and_filters_mismatched_vectors() {
    let mut entries = HashMap::new();
    entries.insert(
        "m1".into(),
        VectorEntry {
            body_sha256: [1u8; 32],
            vector: vec![120, 0, 0, 0],
        },
    );
    entries.insert(
        "bad".into(),
        VectorEntry {
            body_sha256: [9u8; 32],
            vector: vec![1, 2],
        },
    );
    let data = IndexData {
        model: SemanticModel::BgeM3,
        dim: 4,
        entries,
    };
    let encoded = encode_binary(&data).unwrap();
    let decoded = decode_binary(&encoded).unwrap();
    assert_eq!(decoded.model, SemanticModel::BgeM3);
    assert_eq!(decoded.dim, 4);
    assert_eq!(decoded.entries.len(), 1);
    assert_eq!(decoded.entries.get("m1").unwrap().body_sha256, [1u8; 32]);
}

#[test]
fn decode_rejects_corrupt_truncated_unknown_model_and_trailing_bytes() {
    assert!(decode_binary(b"").is_none());
    assert!(decode_binary(b"NOPE\x01").is_none());
    assert!(decode_binary(b"KSEM\x99").is_none());

    // Unknown model name
    let mut unknown = Vec::new();
    unknown.extend_from_slice(MAGIC);
    unknown.push(FORMAT_VERSION);
    unknown.extend_from_slice(&(7u16.to_le_bytes()));
    unknown.extend_from_slice(b"unknown");
    unknown.extend_from_slice(&(4u16.to_le_bytes()));
    unknown.extend_from_slice(&(0u32.to_le_bytes()));
    assert!(decode_binary(&unknown).is_none());

    // dim == 0 with count > 0
    let mut zero_dim = Vec::new();
    zero_dim.extend_from_slice(MAGIC);
    zero_dim.push(FORMAT_VERSION);
    zero_dim.extend_from_slice(&(6u16.to_le_bytes()));
    zero_dim.extend_from_slice(b"bge_m3");
    zero_dim.extend_from_slice(&(0u16.to_le_bytes()));
    zero_dim.extend_from_slice(&(1u32.to_le_bytes()));
    assert!(decode_binary(&zero_dim).is_none());

    // Valid payload with trailing garbage or truncation
    let mut valid = encode_binary(&IndexData {
        model: SemanticModel::BgeM3,
        dim: 4,
        entries: HashMap::from([(
            "m1".into(),
            VectorEntry {
                body_sha256: [1u8; 32],
                vector: vec![1, 2, 3, 4],
            },
        )]),
    })
    .unwrap();
    assert!(decode_binary(&valid[..valid.len() - 1]).is_none());
    valid.push(0xAA);
    assert!(decode_binary(&valid).is_none());
}

#[test]
fn clear_prevents_stale_persist_from_resurrecting_file() {
    let dir = tempfile::tempdir().unwrap();
    let store = SemanticIndexStore::default();
    let (_, epoch) = store.snapshot(dir.path(), SemanticModel::BgeM3);
    let entries = HashMap::from([(
        "m1".into(),
        VectorEntry {
            body_sha256: [1u8; 32],
            vector: vec![120, 0, 0, 0],
        },
    )]);
    let (path, bytes) = store
        .commit_if_current(dir.path(), epoch, SemanticModel::BgeM3, 4, entries)
        .unwrap();
    store.clear(dir.path());
    store.persist_if_current(epoch, &path, &bytes);
    assert!(!path.exists());
    assert_eq!(store.indexed_count(dir.path(), SemanticModel::BgeM3), 0);
}
