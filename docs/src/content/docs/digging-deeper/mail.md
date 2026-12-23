---
title: Mail
description: Send email through named transports (smtp, sendmail, log, array, fail) configured with MailConfig.
---

The `nakara-mail` package sends email through named transports. The application configures one or more transports and picks a default. Code builds a `MailMessage` and sends it through `MailManager`.

## Installing

```bash
nakara new shop --with mail --driver mail=smtp
# or, in an existing project
nakara add mail --driver mail=smtp --driver mail=log
```

Without a `--driver`, the CLI installs the `log` transport. The CLI writes `src/config/mail.rs`, registers `MailProvider` in `src/providers/mod.rs`, and adds `MAIL_MAILER` plus the transport's variables to `.env.example`.

| Transport | Kind | Facade features | Behavior |
| --- | --- | --- | --- |
| `smtp` | `MailerConfig::Smtp` | `mail`, `mail-smtp` | Asynchronous SMTP with STARTTLS, implicit TLS, or no encryption for a local server. |
| `sendmail` | `MailerConfig::Sendmail` | `mail`, `mail-sendmail` | Pipes the message to a local sendmail program. |
| `log` | `MailerConfig::Log` | `mail` | Validates the message and logs that it was accepted. **Sends nothing.** The log line contains no addresses, subject, or body. |
| `array` | `MailerConfig::Array` | `mail` | Keeps messages in memory for tests. **Sends nothing.** |
| `fail` | `MailerConfig::Fail` | `mail` | Validates the message, then fails. Use it to test error paths. |

`SmtpConfig` and `SendmailConfig` exist only when their feature is enabled. `log`, `array`, and `fail` are always available.

## Configuration

`src/config/mail.rs` returns a `MailConfig` struct literal. With every transport it looks like this:

```rust
use nakara::core::env::{self, EnvError};
use nakara::mail::MailConfig;

pub fn mail() -> Result<MailConfig, EnvError> {
    Ok(MailConfig {
        default: env::string("MAIL_MAILER").default("smtp").into(),
        mailers: [
            ("array".into(), nakara::mail::MailerConfig::Array),
            ("fail".into(), nakara::mail::MailerConfig::Fail),
            ("log".into(), nakara::mail::MailerConfig::Log),
            (
                "sendmail".into(),
                nakara::mail::MailerConfig::Sendmail(nakara::mail::SendmailConfig {
                    command: env::string("MAIL_SENDMAIL_COMMAND").into(),
                }),
            ),
            (
                "smtp".into(),
                nakara::mail::MailerConfig::Smtp(nakara::mail::SmtpConfig {
                    host: env::string("MAIL_HOST").default("localhost").into(),
                    port: env::parse("MAIL_PORT").into(),
                    username: env::string("MAIL_USERNAME").into(),
                    password: env::string("MAIL_PASSWORD").into(),
                    encryption: env::parse::<nakara::mail::SmtpEncryption>("MAIL_ENCRYPTION").into(),
                }),
            ),
        ]
        .into(),
    })
}
```

Mailer names use 1 to 32 characters of `a-z`, `0-9`, or `_`, and `default` must name one of `mailers`. Every transport is checked when the application starts, and an invalid one stops startup.

### Environment variables

| Variable | Transport | Default | Meaning |
| --- | --- | --- | --- |
| `MAIL_MAILER` | all | the transport chosen at `nakara new` | Name of the default transport. |
| `MAIL_HOST` | `smtp` | `localhost` | SMTP server host name. |
| `MAIL_PORT` | `smtp` | `587` for `starttls`, `465` for `tls`, `25` for `none` | SMTP port. |
| `MAIL_ENCRYPTION` | `smtp` | `starttls` | `starttls`, `tls`, or `none`. |
| `MAIL_USERNAME`, `MAIL_PASSWORD` | `smtp` | unset | Credentials. Set both or neither, and neither may be empty. |
| `MAIL_SENDMAIL_COMMAND` | `sendmail` | `/usr/sbin/sendmail` | Path of the executable, without arguments. |

:::caution
`MAIL_ENCRYPTION=none` sends mail in clear text. Use it only for a local SMTP server, such as a development mail catcher. Credentials are refused with `none`: SMTP authentication requires TLS.
:::

## Sending a message

`MailProvider` binds `MailManager` and the default transport as `Arc<dyn MailTransport>` in every execution mode, so HTTP handlers, queue jobs, scheduled tasks, and commands can send mail.

```rust
use nakara::mail::{MailError, MailManager, MailMessage};

async fn send_welcome(mail: &MailManager, to: &str, guide: Vec<u8>) -> Result<(), MailError> {
    let message = MailMessage::new("Team <team@example.com>", to, "Welcome")
        .text("Welcome to the team.")
        .html("<p>Welcome to the team.</p>")
        .attach("guide.pdf", "application/pdf", guide);
    mail.default_mailer().send(&message).await
}
```

`MailMessage` methods:

| Method | Effect |
| --- | --- |
| `MailMessage::new(from, to, subject)` | Sender, first recipient, and subject. |
| `.to(address)`, `.cc(address)`, `.bcc(address)` | Adds a recipient. |
| `.reply_to(address)` | Sets the Reply-To address. |
| `.text(body)`, `.html(body)` | Plain-text and HTML bodies. Set at least one. With both, the message is `multipart/alternative`. |
| `.attach(filename, content_type, bytes)` | Adds a binary attachment with an explicit MIME type. |

Addresses accept `user@example.com` or `Name <user@example.com>`. A message is invalid when an address does not parse, the subject contains a line break, or there is no body. `Debug` output of a message never includes its contents.

To send through a transport other than the default, ask for it by name:

```rust
let smtp = mail.mailer("smtp")?;
smtp.send(&message).await?;
```

`mailer(name)` returns `NamedResourceError::NotDefined` for an unknown name. `names()` lists every configured transport.

Sending happens when `send` is awaited. Mail has no retry or queue of its own. To send in the background, or retry after a failure, dispatch a [queue](/digging-deeper/queues/) job that sends the message.

### In an HTTP handler

```rust
use nakara::http::{HttpError, HttpResult, Inject};
use nakara::mail::{MailManager, MailMessage};

async fn contact(Inject(mail): Inject<MailManager>) -> HttpResult<&'static str> {
    let message = MailMessage::new("site@example.com", "support@example.com", "Contact form")
        .text("Someone asked for a call back.");
    mail.default_mailer()
        .send(&message)
        .await
        .map_err(HttpError::internal)?;
    Ok("sent")
}
```

## Errors

`send` returns `MailError`. `error.kind()` is `MailErrorKind::InvalidMessage` or `MailErrorKind::Transport`, and the message is `mail: invalid message` or `mail: transport failed`. Errors never include credentials, addresses, the message body, or the server's reply, so they are safe to log.

## Testing

Set `MAIL_MAILER=array` or `MAIL_MAILER=log` in tests so nothing is delivered. `MAIL_MAILER=fail` makes every send fail with a transport error.

To inspect what was sent, create an `ArrayMailer` yourself, register it as a custom transport, and keep a handle to it. `ArrayMailer::messages()` returns the stored messages:

```rust
use std::sync::Arc;

use nakara::mail::{ArrayMailer, MailProvider, MailTransport};

let outbox = Arc::new(ArrayMailer::new());
let transport = outbox.clone();
let provider = MailProvider::new()
    .extend("outbox", move |_| Ok(transport.clone() as Arc<dyn MailTransport>));

// with ("outbox".into(), MailerConfig::Custom("outbox".into())) as the default mailer
// ... run the code under test ...
assert_eq!(outbox.messages().len(), 1);
```

## Custom transports

Implement `MailTransport` for an email API or another delivery method, and register a factory for its kind:

```rust
use nakara::mail::{MailFuture, MailMessage, MailTransport};

struct Postmark;

impl MailTransport for Postmark {
    fn send<'a>(&'a self, message: &'a MailMessage) -> MailFuture<'a> {
        Box::pin(async move {
            let _ = message;
            // call the provider's HTTP API
            Ok(())
        })
    }
}

// src/providers/mod.rs
MailProvider::new().extend("postmark", |_| Ok(Arc::new(Postmark) as Arc<dyn MailTransport>))

// src/config/mail.rs
("postmark".into(), MailerConfig::Custom("postmark".into())),
```

A custom kind must be a valid name other than `smtp`, `sendmail`, `log`, `array`, or `fail`. The factory receives a `MailerContext` with `name()`, `config()`, `container()`, and `app_config::<T>()` for settings the application loads itself. A factory error stops startup with the generic message `custom mailer factory failed`, so do not rely on its text for diagnosis.
