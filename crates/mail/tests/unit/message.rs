// Compiled as a child module to retain access to crate-private details.
use super::*;

#[test]
fn builds_plain_html_and_multipart_without_leaking_data() {
    let message = MailMessage::new("Sender <sender@example.test>", "to@example.test", "Hello")
        .cc("cc@example.test")
        .bcc("bcc@example.test")
        .reply_to("reply@example.test")
        .text("private plain")
        .html("<p>private html</p>");
    let formatted = String::from_utf8(message.build().unwrap().formatted()).unwrap();
    assert!(formatted.contains("multipart/alternative"));
    assert!(formatted.contains("private plain"));
    assert!(formatted.contains("private html"));
    assert!(!format!("{message:?}").contains("private"));
    assert!(
        MailMessage::new("sender@example.test", "recipient@example.test", "plain")
            .text("hello")
            .build()
            .is_ok()
    );
    assert!(
        MailMessage::new("sender@example.test", "recipient@example.test", "html")
            .html("<p>hello</p>")
            .build()
            .is_ok()
    );
}

#[test]
fn rejects_invalid_addresses_and_empty_body() {
    assert!(
        MailMessage::new("secret\r\nX: bad", "to@example.test", "subject")
            .text("body")
            .build()
            .is_err()
    );
    assert!(
        MailMessage::new("from@example.test", "to@example.test", "subject")
            .build()
            .is_err()
    );
    let mut no_recipients =
        MailMessage::new("from@example.test", "to@example.test", "subject").text("body");
    no_recipients.to.clear();
    assert!(no_recipients.build().is_err());
}

#[test]
fn attaches_binary_files_without_exposing_content_in_debug() {
    let message = MailMessage::new("from@example.test", "to@example.test", "subject")
        .text("body")
        .attach("report.pdf", "application/pdf", vec![1, 2, 3]);
    let formatted = String::from_utf8(message.build().unwrap().formatted()).unwrap();
    assert!(formatted.contains("report.pdf"));
    assert!(formatted.contains("application/pdf"));
    assert!(formatted.contains("multipart/mixed"));
    assert_eq!(formatted.matches("multipart/mixed").count(), 1);
    assert!(!format!("{message:?}").contains("report.pdf"));
    let combined = MailMessage::new("from@example.test", "to@example.test", "subject")
        .text("plain")
        .html("<p>html</p>")
        .attach("report.pdf", "application/pdf", vec![1]);
    let formatted = String::from_utf8(combined.build().unwrap().formatted()).unwrap();
    assert!(formatted.contains("multipart/alternative"));
    assert!(formatted.contains("multipart/mixed"));
    assert!(
        MailMessage::new("from@example.test", "to@example.test", "subject")
            .text("body")
            .attach("report.pdf", "invalid/mime/type", vec![])
            .build()
            .is_err()
    );
}
