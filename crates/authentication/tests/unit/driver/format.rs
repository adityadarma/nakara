// Tests are compiled as a child module so they retain crate-private access.
use super::*;

#[test]
fn crc32_matches_the_standard_check_value() {
    assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
}

#[test]
fn tokens_round_trip_and_reject_damage() {
    let token = make_token("nkt_");
    assert_eq!(token.len(), 4 + 64 + 8);
    assert!(well_formed("nkt_", &token));
    assert!(!well_formed("", &token));
    assert!(!well_formed("nkt_", &token[4..]));
    let mut broken = token.clone();
    broken.replace_range(10..11, if &token[10..11] == "0" { "1" } else { "0" });
    assert!(!well_formed("nkt_", &broken));
    assert!(!well_formed("nkt_", &format!("{token}0")));
    assert!(!well_formed("nkt_", "nkt_é"));
    let bare = make_token("");
    assert_eq!(bare.len(), 72);
    assert!(well_formed("", &bare));
}
