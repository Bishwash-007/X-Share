//! Fixture conformance: every `fixtures/valid/*.json` must decode and
//! round-trip; every `fixtures/invalid/<ERROR_CODE>--<case>.json` must fail
//! with exactly that error code.

use std::fs;
use std::path::{Path, PathBuf};

use xshare_protocol::{ErrorCode, decode_message, encode_message};

fn fixtures(kind: &str) -> Vec<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(kind);
    let mut files: Vec<PathBuf> = fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("reading {}: {e}", dir.display()))
        .map(|entry| entry.expect("dir entry").path())
        .filter(|p| p.extension().is_some_and(|ext| ext == "json"))
        .collect();
    files.sort();
    assert!(!files.is_empty(), "no fixtures in {}", dir.display());
    files
}

fn expected_code(path: &Path) -> ErrorCode {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .expect("utf-8 file name");
    let code = stem.split("--").next().expect("code prefix");
    serde_json::from_value(serde_json::Value::String(code.to_owned()))
        .ok()
        .filter(|c| *c != ErrorCode::Unrecognized)
        .unwrap_or_else(|| panic!("{}: unknown error code prefix {code:?}", path.display()))
}

#[test]
fn valid_fixtures_decode_and_round_trip() {
    for path in fixtures("valid") {
        let bytes = fs::read(&path).expect("read fixture");
        let decoded = decode_message(&bytes)
            .unwrap_or_else(|e| panic!("{} should decode: {e}", path.display()));
        let name = path.file_name().unwrap().to_string_lossy();
        if name.starts_with("compat-unknown-error-code") {
            // Decode-only value: must not be re-sent.
            assert!(encode_message(&decoded).is_err(), "{name}");
            continue;
        }
        let encoded = encode_message(&decoded)
            .unwrap_or_else(|e| panic!("{} should re-encode: {e}", path.display()));
        assert_eq!(
            decode_message(&encoded).expect("re-decode"),
            decoded,
            "{name}"
        );
    }
}

#[test]
fn invalid_fixtures_fail_with_expected_code() {
    for path in fixtures("invalid") {
        let bytes = fs::read(&path).expect("read fixture");
        let expected = expected_code(&path);
        match decode_message(&bytes) {
            Ok(msg) => panic!("{} should fail, decoded {msg:?}", path.display()),
            Err(err) => assert_eq!(err.code(), expected, "{}: {err}", path.display()),
        }
    }
}
