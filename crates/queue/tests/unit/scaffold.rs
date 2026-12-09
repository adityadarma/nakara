// Compiled as a child module to retain access to crate-private details.
use super::*;

#[test]
fn creates_registers_and_force_overwrites_job() {
    let root = std::env::temp_dir().join(format!("nakara-queue-scaffold-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let file = make_job("SendWelcomeEmail", &root, false).unwrap();
    assert!(file.exists());
    assert!(
        fs::read_to_string(root.join("mod.rs"))
            .unwrap()
            .contains("SendWelcomeEmail")
    );
    assert!(make_job("send_welcome_email", &root, false).is_err());
    assert!(make_job("Match", &root, false).is_err());
    make_job("send_welcome_email", &root, true).unwrap();
    assert_eq!(
        fs::read_to_string(root.join("mod.rs"))
            .unwrap()
            .matches("send_welcome_email::SendWelcomeEmail,")
            .count(),
        1
    );
    fs::remove_dir_all(root).unwrap();
}
