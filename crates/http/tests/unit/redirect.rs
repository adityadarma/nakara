use super::*;

#[test]
fn redirects_with_see_other_and_a_location() {
    let response = redirect("/login");
    assert_eq!(response.parts.status, StatusCode::SEE_OTHER);
    assert_eq!(response.parts.headers[header::LOCATION], "/login");
}

#[test]
fn a_location_that_is_not_a_header_value_is_a_server_error() {
    let response = redirect("/a\nb");
    assert_eq!(response.parts.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(!response.parts.headers.contains_key(header::LOCATION));
}
