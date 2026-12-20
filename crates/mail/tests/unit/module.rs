// Compiled as a child module to retain access to crate-private details.
use super::*;
use crate::{MailMessage, MailerConfig};
use nakara_core::{Application, Container, ExecutionMode, Lifecycle};

#[tokio::test]
async fn binds_mail_transport_in_worker_mode() {
    let app = Application::builder()
        .config(|| Ok::<_, String>(MailConfig::new("test").mailer("test", MailerConfig::Array)))
        .build()
        .await
        .unwrap();
    let lifecycle = Lifecycle::start(
        ExecutionMode::Worker,
        app.configs().clone(),
        Container::new(),
        vec![Box::new(MailProvider::new()) as Box<dyn Provider>],
    )
    .await
    .unwrap();
    let manager = lifecycle.container().resolve::<MailManager>().unwrap();
    let message = MailMessage::new("from@example.test", "to@example.test", "hello").text("world");
    manager.default_mailer().send(&message).await.unwrap();
    let transport = lifecycle
        .container()
        .resolve::<Arc<dyn MailTransport>>()
        .unwrap();
    transport.send(&message).await.unwrap();
}
