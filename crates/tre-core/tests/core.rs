use std::collections::BTreeMap;
use tre_core::{
    manifest::{EarlyHintEdge, TreManifest},
    qrl::{QrlId, QrlRef},
    snapshot::{Snapshot, SnapshotValue},
    TreCode, TreError,
};

#[test]
fn qrl_id_is_deterministic_and_validated() {
    let a = QrlId::from_symbol("src/routes/index.tsx", "Counter_onClick");
    let b = QrlId::from_symbol("src/routes/index.tsx", "Counter_onClick");
    let c = QrlId::from_symbol("src/routes/other.tsx", "Counter_onClick");
    assert_eq!(a, b);
    assert_ne!(a, c);
    assert!(a.as_str().starts_with("c_"));
    assert_eq!(a.as_str().len(), 18);

    assert!(QrlId::parse(a.as_str()).is_ok());
    assert_eq!(QrlId::parse("bad_id").unwrap_err().code, TreCode::Q0001);
    assert_eq!(QrlId::parse("c_1234").unwrap_err().code, TreCode::Q0001);
}

#[test]
fn qrl_event_binding_roundtrip_and_errors() {
    let id = QrlId::from_symbol("app.tsx", "btn_click");
    let qref = QrlRef::new(id.clone(), "/_tre/c.js", "btn_click", vec![0, 2, 5]);
    let token = qref.to_binding_token();
    let attr = format!("click:{token}");

    let (ev, parsed_id, slots) = QrlRef::parse_event_binding(&attr).expect("parse binding");
    assert_eq!(ev, "click");
    assert_eq!(parsed_id, id);
    assert_eq!(slots, vec![0, 2, 5]);

    assert_eq!(
        QrlRef::parse_event_binding("missing_colon").unwrap_err().code,
        TreCode::Q0001
    );
    assert_eq!(
        QrlRef::parse_event_binding(&format!("click:{id}#"))
            .unwrap_err()
            .code,
        TreCode::Q0001
    );
    assert_eq!(
        QrlRef::parse_event_binding(&format!("click:{id}#abc"))
            .unwrap_err()
            .code,
        TreCode::Q0001
    );
}

#[test]
fn snapshot_binary_roundtrip_all_types() {
    let mut obj = BTreeMap::new();
    obj.insert("name".into(), SnapshotValue::String("Thánh Gióng".into()));
    obj.insert("power".into(), SnapshotValue::I64(9001));
    obj.insert("ratio".into(), SnapshotValue::F64(3.125));

    let mut snap = Snapshot::new();
    snap.insert(0, SnapshotValue::Null);
    snap.insert(1, SnapshotValue::Bool(true));
    snap.insert(2, SnapshotValue::Bool(false));
    snap.insert(3, SnapshotValue::I64(-42_000_000_000));
    snap.insert(4, SnapshotValue::F64(12.75));
    snap.insert(5, SnapshotValue::String("Tre Framework 🎋".into()));
    snap.insert(6, SnapshotValue::Bytes(vec![0, 1, 2, 255]));
    snap.insert(7, SnapshotValue::Date(1_795_000_000_123));
    snap.insert(8, SnapshotValue::BigInt("-98765432109876543210987654321".into()));
    snap.insert(
        9,
        SnapshotValue::Array(vec![
            SnapshotValue::I64(1),
            SnapshotValue::String("two".into()),
            SnapshotValue::SignalRef(42),
        ]),
    );
    snap.insert(10, SnapshotValue::Object(obj));
    snap.insert(
        11,
        SnapshotValue::Map(vec![(
            SnapshotValue::String("k".into()),
            SnapshotValue::QrlRef("c_0123456789abcdef#0".into()),
        )]),
    );
    snap.insert(
        12,
        SnapshotValue::Set(vec![SnapshotValue::I64(7), SnapshotValue::I64(8)]),
    );

    let encoded = snap.encode().expect("encode");
    let decoded = Snapshot::decode(&encoded).expect("decode");
    assert_eq!(snap, decoded);

    let b64 = snap.encode_base64url().expect("b64 encode");
    assert!(!b64.contains('='));
    let from_b64 = Snapshot::decode_base64url(&b64).expect("b64 decode");
    assert_eq!(snap, from_b64);
}

#[test]
fn snapshot_rejects_corrupt_and_deep_inputs() {
    assert_eq!(Snapshot::decode(b"BAD!").unwrap_err().code, TreCode::Q0002);
    assert_eq!(
        Snapshot::decode(b"TRES\x09\x00\x00\x00\x00")
            .unwrap_err()
            .code,
        TreCode::Q0003
    );
    // Truncated entry count claiming 100 entries in 9 bytes.
    assert_eq!(
        Snapshot::decode(b"TRES\x01\x64\x00\x00\x00")
            .unwrap_err()
            .code,
        TreCode::Q0002
    );

    // Depth > 64 rejected safely.
    let mut deep = SnapshotValue::I64(1);
    for _ in 0..70 {
        deep = SnapshotValue::Array(vec![deep]);
    }
    let mut snap = Snapshot::new();
    snap.insert(0, deep);
    assert_eq!(snap.encode().unwrap_err().code, TreCode::Q0003);
}

#[test]
fn tre_error_problem_json_and_explain() {
    let err = TreError::from_code(
        TreCode::Q0101,
        "client handler `onClick$` captured `pgPool`",
    )
    .with_location("src/routes/index.tsx:14:22")
    .with_request_id("req-99")
    .with_field_error("email", "invalid format");

    let json = err.to_problem_json();
    assert_eq!(json["code"], "TRE-Q0101");
    assert_eq!(json["status"], 500);
    assert_eq!(json["request_id"], "req-99");
    assert_eq!(json["field_errors"]["email"], "invalid format");

    let text = err.explain();
    assert!(text.contains("TRE-Q0101"));
    assert!(text.contains("src/routes/index.tsx:14:22"));
    assert!(text.contains("fix:"));
}

#[test]
fn manifest_ranks_early_hints_by_weight() {
    let mut m = TreManifest::new();
    m.early_hints.push(EarlyHintEdge {
        route: "/".into(),
        chunk_path: "/_tre/low.js".into(),
        weight: 0.2,
    });
    m.early_hints.push(EarlyHintEdge {
        route: "/".into(),
        chunk_path: "/_tre/high.js".into(),
        weight: 0.95,
    });
    m.early_hints.push(EarlyHintEdge {
        route: "/".into(),
        chunk_path: "/_tre/mid.js".into(),
        weight: 0.6,
    });
    m.early_hints.push(EarlyHintEdge {
        route: "/other".into(),
        chunk_path: "/_tre/other.js".into(),
        weight: 1.0,
    });

    assert_eq!(
        m.critical_hints_for("/", 2),
        vec!["/_tre/high.js", "/_tre/mid.js"]
    );
}

#[test]
fn golden_cross_language_tres_vector() {
    let mut snap = Snapshot::new();
    snap.insert(0, SnapshotValue::I64(42));
    snap.insert(1, SnapshotValue::String("Tre 🎋".into()));
    snap.insert(2, SnapshotValue::Bool(true));
    snap.insert(3, SnapshotValue::Date(1_700_000_000_000));
    snap.insert(4, SnapshotValue::Bytes(vec![1, 2, 3]));
    let b64 = snap.encode_base64url().unwrap();
    assert_eq!(
        b64,
        "VFJFUwEFAAAAAAAAAAMqAAAAAAAAAAEAAAAFCAAAAFRyZSDwn46LAgAAAAIDAAAABwBo5c-LAQAABAAAAAYDAAAAAQID"
    );
}
