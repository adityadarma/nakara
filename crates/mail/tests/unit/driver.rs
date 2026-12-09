// Compiled as a child module to retain access to crate-private details.
use super::*;
#[cfg(feature = "smtp")]
use crate::{SmtpConfig, SmtpEncryption};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

#[tokio::test]
async fn array_log_and_fail_have_explicit_semantics() {
    let message =
        MailMessage::new("sender@example.test", "to@example.test", "test").text("private");
    let array = ArrayMailer::new();
    array.send(&message).await.unwrap();
    assert_eq!(array.messages()[0].subject, "test");
    LogMailer.send(&message).await.unwrap();
    assert_eq!(
        FailMailer.send(&message).await.unwrap_err().to_string(),
        "mail: transport failed"
    );
    assert!(SmtpMailer::new(&SmtpConfig::new("localhost")).is_ok());
}

#[tokio::test]
async fn smtp_delivers_message_to_local_server() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        let (socket, _) = listener.accept().await.unwrap();
        let (reader, mut writer) = socket.into_split();
        let mut reader = BufReader::new(reader);
        writer.write_all(b"220 local.test ESMTP\r\n").await.unwrap();
        let mut line = String::new();
        let mut contents = String::new();
        let mut in_data = false;
        loop {
            line.clear();
            if reader.read_line(&mut line).await.unwrap() == 0 {
                break;
            }
            if in_data {
                if line == ".\r\n" {
                    writer.write_all(b"250 accepted\r\n").await.unwrap();
                    in_data = false;
                } else {
                    contents.push_str(&line);
                }
            } else if line.starts_with("EHLO ") {
                writer.write_all(b"250 local.test\r\n").await.unwrap();
            } else if line.starts_with("MAIL FROM:") || line.starts_with("RCPT TO:") {
                writer.write_all(b"250 accepted\r\n").await.unwrap();
            } else if line.starts_with("DATA") {
                writer.write_all(b"354 send data\r\n").await.unwrap();
                in_data = true;
            } else if line.starts_with("QUIT") {
                writer.write_all(b"221 bye\r\n").await.unwrap();
                break;
            } else {
                panic!("unexpected SMTP command");
            }
        }
        contents
    });
    let mailer = SmtpMailer::new(
        &SmtpConfig::new("127.0.0.1")
            .port(port)
            .encryption(SmtpEncryption::None),
    )
    .unwrap();
    let message = MailMessage::new("from@example.test", "to@example.test", "test subject")
        .text("delivered body");
    tokio::time::timeout(std::time::Duration::from_secs(5), mailer.send(&message))
        .await
        .unwrap()
        .unwrap();
    let received = tokio::time::timeout(std::time::Duration::from_secs(5), server)
        .await
        .unwrap()
        .unwrap();
    assert!(received.contains("test subject"));
    assert!(received.contains("delivered body"));
}
