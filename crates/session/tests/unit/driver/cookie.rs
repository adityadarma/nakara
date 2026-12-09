// Compiled as a child module to retain access to crate-private details.
use serde_json::json;

use super::*;

fn body(expires_at: i64, secret: &str) -> CookieBody {
    let mut payload = Payload::default();
    payload.data.insert("secret".into(), json!(secret));
    CookieBody {
        expires_at,
        payload,
    }
}

#[test]
fn encrypts_and_rejects_tampering_foreign_and_expired_values() {
    let driver = CookieDriver::new(&"k".repeat(32), "nakara_session");
    let sealed = driver
        .seal(&body(now() + 60, "visible only to the server"))
        .unwrap();
    assert!(sealed.starts_with("v1."));
    let decoded = URL_SAFE_NO_PAD.decode(&sealed[3..]).unwrap();
    assert!(!String::from_utf8_lossy(&decoded).contains("visible"));
    let opened = driver.open(&sealed).unwrap();
    assert_eq!(opened.payload.data["secret"], "visible only to the server");

    let mut tampered = sealed.clone().into_bytes();
    let last = tampered.len() - 2;
    tampered[last] = if tampered[last] == b'A' { b'B' } else { b'A' };
    assert!(driver.open(&String::from_utf8(tampered).unwrap()).is_none());
    assert!(
        CookieDriver::new(&"x".repeat(32), "nakara_session")
            .open(&sealed)
            .is_none()
    );
    assert!(
        CookieDriver::new(&"k".repeat(32), "other")
            .open(&sealed)
            .is_none()
    );
    assert!(
        driver
            .open(&driver.seal(&body(now() - 1, "")).unwrap())
            .is_none()
    );
    assert!(driver.open("v1.short").is_none());
    assert!(driver.open("nonsense").is_none());
}

#[test]
fn rejects_sessions_too_big_for_a_cookie() {
    let driver = CookieDriver::new(&"k".repeat(32), "nakara_session");
    let error = driver
        .seal(&body(now() + 60, &"x".repeat(4000)))
        .unwrap_err();
    assert!(error.to_string().contains("limit"));
}
