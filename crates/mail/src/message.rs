use lettre::message::{Attachment, Mailbox, MultiPart, SinglePart, header::ContentType};

use crate::MailError;

/// One outgoing email. Contents are never included in `Debug` output.
#[derive(Clone)]
pub struct MailMessage {
    pub from: String,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub bcc: Vec<String>,
    pub reply_to: Option<String>,
    pub subject: String,
    pub text: Option<String>,
    pub html: Option<String>,
    pub attachments: Vec<MailAttachment>,
}

/// Binary attachment with an explicit MIME type.
#[derive(Clone)]
pub struct MailAttachment {
    pub filename: String,
    pub content_type: String,
    pub bytes: Vec<u8>,
}

impl std::fmt::Debug for MailAttachment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("MailAttachment([REDACTED])")
    }
}

impl std::fmt::Debug for MailMessage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MailMessage")
            .field("contents", &"[REDACTED]")
            .finish()
    }
}

impl MailMessage {
    pub fn new(from: impl Into<String>, to: impl Into<String>, subject: impl Into<String>) -> Self {
        Self {
            from: from.into(),
            to: vec![to.into()],
            cc: Vec::new(),
            bcc: Vec::new(),
            reply_to: None,
            subject: subject.into(),
            text: None,
            html: None,
            attachments: Vec::new(),
        }
    }

    pub fn to(mut self, address: impl Into<String>) -> Self {
        self.to.push(address.into());
        self
    }

    pub fn cc(mut self, address: impl Into<String>) -> Self {
        self.cc.push(address.into());
        self
    }

    pub fn bcc(mut self, address: impl Into<String>) -> Self {
        self.bcc.push(address.into());
        self
    }

    pub fn reply_to(mut self, address: impl Into<String>) -> Self {
        self.reply_to = Some(address.into());
        self
    }

    pub fn text(mut self, body: impl Into<String>) -> Self {
        self.text = Some(body.into());
        self
    }

    pub fn html(mut self, body: impl Into<String>) -> Self {
        self.html = Some(body.into());
        self
    }

    pub fn attach(
        mut self,
        filename: impl Into<String>,
        content_type: impl Into<String>,
        bytes: Vec<u8>,
    ) -> Self {
        self.attachments.push(MailAttachment {
            filename: filename.into(),
            content_type: content_type.into(),
            bytes,
        });
        self
    }

    pub(crate) fn build(&self) -> Result<lettre::Message, MailError> {
        if self.to.is_empty() {
            return Err(MailError::invalid_message());
        }
        let parse = |address: &str| {
            address
                .parse::<Mailbox>()
                .map_err(|_| MailError::invalid_message())
        };
        let mut builder = lettre::Message::builder().from(parse(&self.from)?);
        for address in &self.to {
            builder = builder.to(parse(address)?);
        }
        for address in &self.cc {
            builder = builder.cc(parse(address)?);
        }
        for address in &self.bcc {
            builder = builder.bcc(parse(address)?);
        }
        if let Some(address) = &self.reply_to {
            builder = builder.reply_to(parse(address)?);
        }
        if self.subject.contains(['\r', '\n']) {
            return Err(MailError::invalid_message());
        }
        builder = builder.subject(&self.subject);
        if self.text.is_none() && self.html.is_none() {
            return Err(MailError::invalid_message());
        }
        if self.attachments.is_empty() {
            match (&self.text, &self.html) {
                (Some(text), None) => builder
                    .body(text.clone())
                    .map_err(|_| MailError::invalid_message()),
                (None, Some(html)) => builder
                    .singlepart(SinglePart::html(html.clone()))
                    .map_err(|_| MailError::invalid_message()),
                (Some(text), Some(html)) => builder
                    .multipart(MultiPart::alternative_plain_html(
                        text.clone(),
                        html.clone(),
                    ))
                    .map_err(|_| MailError::invalid_message()),
                _ => Err(MailError::invalid_message()),
            }
        } else {
            let mut mixed = match (&self.text, &self.html) {
                (Some(text), Some(html)) => MultiPart::mixed().multipart(
                    MultiPart::alternative_plain_html(text.clone(), html.clone()),
                ),
                (Some(text), None) => {
                    MultiPart::mixed().singlepart(SinglePart::plain(text.clone()))
                }
                (None, Some(html)) => MultiPart::mixed().singlepart(SinglePart::html(html.clone())),
                (None, None) => return Err(MailError::invalid_message()),
            };
            for attachment in &self.attachments {
                if attachment.filename.is_empty()
                    || attachment.filename.chars().any(char::is_control)
                {
                    return Err(MailError::invalid_message());
                }
                let content_type = ContentType::parse(&attachment.content_type)
                    .map_err(|_| MailError::invalid_message())?;
                mixed = mixed.singlepart(
                    Attachment::new(attachment.filename.clone())
                        .body(attachment.bytes.clone(), content_type),
                );
            }
            builder
                .multipart(mixed)
                .map_err(|_| MailError::invalid_message())
        }
    }
}
#[cfg(test)]
#[path = "../tests/unit/message.rs"]
mod tests;
