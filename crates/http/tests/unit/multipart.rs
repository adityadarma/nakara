use super::*;

fn headers(content_type: &str) -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(header::CONTENT_TYPE, content_type.parse().unwrap());
    headers
}

const BODY: &[u8] = b"--b\r\nContent-Disposition: form-data; name=\"_token\"\r\n\r\nabc\r\n--b\r\nContent-Disposition: form-data; name=\"note\"\r\n\r\nhello\r\n--b--\r\n";

#[test]
fn recognises_multipart_with_a_boundary_parameter() {
    assert!(is_multipart_content_type(&headers(
        "multipart/form-data; boundary=b"
    )));
    assert!(is_multipart_content_type(&headers("Multipart/Form-Data")));
    assert!(!is_multipart_content_type(&headers("application/json")));
    assert!(!is_multipart_content_type(&HeaderMap::new()));
}

#[test]
fn reads_one_text_field() {
    let headers = headers("multipart/form-data; boundary=b");
    assert_eq!(
        multipart_field(&headers, BODY, "_token").as_deref(),
        Some("abc")
    );
    assert_eq!(multipart_field(&headers, BODY, "missing"), None);
}

#[test]
fn a_body_that_is_not_multipart_has_no_field() {
    let headers = headers("multipart/form-data; boundary=b");
    assert_eq!(multipart_field(&headers, b"not a form", "_token"), None);
}
