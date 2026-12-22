use std::collections::BTreeMap;

use nakara_core::{Configuration, Setting};

/// Named transports and the default transport.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MailConfig {
    pub default: Setting<String>,
    pub mailers: BTreeMap<String, MailerConfig>,
}

impl MailConfig {
    pub fn new(default: impl Into<Setting<String>>) -> Self {
        Self {
            default: default.into(),
            mailers: BTreeMap::new(),
        }
    }

    pub fn mailer(mut self, name: impl Into<String>, config: impl Into<MailerConfig>) -> Self {
        self.mailers.insert(name.into(), config.into());
        self
    }

    pub fn default_name(&self) -> Result<&str, String> {
        let name = self.default.required("default")?;
        if !self.mailers.contains_key(name) {
            return Err("default mailer is not defined".into());
        }
        Ok(name)
    }
}

impl Configuration for MailConfig {
    fn validate(&self) -> Result<(), String> {
        for (name, config) in &self.mailers {
            if !valid_name(name) {
                return Err("invalid mailer name".into());
            }
            config.validate()?;
        }
        self.default_name().map(|_| ())
    }
}

pub(crate) fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 32
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MailerConfig {
    #[cfg(feature = "smtp")]
    Smtp(SmtpConfig),
    #[cfg(feature = "sendmail")]
    Sendmail(SendmailConfig),
    Log,
    Array,
    Fail,
    Custom(String),
}

impl MailerConfig {
    pub fn kind(&self) -> &str {
        match self {
            #[cfg(feature = "smtp")]
            Self::Smtp(_) => "smtp",
            #[cfg(feature = "sendmail")]
            Self::Sendmail(_) => "sendmail",
            Self::Log => "log",
            Self::Array => "array",
            Self::Fail => "fail",
            Self::Custom(kind) => kind,
        }
    }

    fn validate(&self) -> Result<(), String> {
        match self {
            #[cfg(feature = "smtp")]
            Self::Smtp(config) => config.validate(),
            #[cfg(feature = "sendmail")]
            Self::Sendmail(config) => config.validate(),
            Self::Custom(kind)
                if valid_name(kind)
                    && !["smtp", "sendmail", "log", "array", "fail"].contains(&kind.as_str()) =>
            {
                Ok(())
            }
            Self::Custom(_) => Err("invalid custom mailer kind".into()),
            _ => Ok(()),
        }
    }
}

#[cfg(feature = "smtp")]
impl From<SmtpConfig> for MailerConfig {
    fn from(config: SmtpConfig) -> Self {
        Self::Smtp(config)
    }
}

#[cfg(feature = "sendmail")]
impl From<SendmailConfig> for MailerConfig {
    fn from(config: SendmailConfig) -> Self {
        Self::Sendmail(config)
    }
}

#[cfg(feature = "smtp")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SmtpEncryption {
    #[default]
    StartTls,
    Tls,
    None,
}

#[cfg(feature = "smtp")]
impl std::str::FromStr for SmtpEncryption {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.to_ascii_lowercase().as_str() {
            "starttls" => Ok(Self::StartTls),
            "tls" => Ok(Self::Tls),
            "none" => Ok(Self::None),
            _ => Err("must be starttls, tls, or none"),
        }
    }
}

#[cfg(feature = "smtp")]
/// SMTP credentials are never exposed by `Debug`.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct SmtpConfig {
    pub host: Setting<String>,
    pub port: Setting<u16>,
    pub username: Setting<String>,
    pub password: Setting<String>,
    pub encryption: Setting<SmtpEncryption>,
}

#[cfg(feature = "smtp")]
impl std::fmt::Debug for SmtpConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SmtpConfig")
            .field("credentials", &"[REDACTED]")
            .finish()
    }
}

#[cfg(feature = "smtp")]
pub(crate) struct SmtpSettings {
    pub host: String,
    pub port: u16,
    pub encryption: SmtpEncryption,
    pub credentials: Option<(String, String)>,
}

#[cfg(feature = "smtp")]
impl SmtpConfig {
    pub fn new(host: impl Into<Setting<String>>) -> Self {
        Self {
            host: host.into(),
            ..Self::default()
        }
    }
    pub fn host(mut self, value: impl Into<Setting<String>>) -> Self {
        self.host = value.into();
        self
    }
    pub fn port(mut self, value: impl Into<Setting<u16>>) -> Self {
        self.port = value.into();
        self
    }
    pub fn username(mut self, value: impl Into<Setting<String>>) -> Self {
        self.username = value.into();
        self
    }
    pub fn password(mut self, value: impl Into<Setting<String>>) -> Self {
        self.password = value.into();
        self
    }
    pub fn encryption(mut self, value: impl Into<Setting<SmtpEncryption>>) -> Self {
        self.encryption = value.into();
        self
    }

    pub(crate) fn settings(&self) -> Result<SmtpSettings, String> {
        let host = self.host.required("smtp host")?;
        if host.is_empty() || host.contains(['\r', '\n', '/', '@', ':', ' ']) {
            return Err("invalid SMTP host".into());
        }
        let encryption = self
            .encryption
            .resolve(SmtpEncryption::StartTls)
            .map_err(|_| "invalid SMTP encryption")?;
        let port = self
            .port
            .resolve(match encryption {
                SmtpEncryption::Tls => 465,
                SmtpEncryption::StartTls => 587,
                SmtpEncryption::None => 25,
            })
            .map_err(|_| "invalid SMTP port")?;
        if port == 0 {
            return Err("invalid SMTP port".into());
        }
        let username = self.username.get().map_err(|_| "invalid SMTP username")?;
        let password = self.password.get().map_err(|_| "invalid SMTP password")?;
        let credentials = match (username, password) {
            (None, None) => None,
            (Some(user), Some(pass)) if !user.is_empty() && !pass.is_empty() => {
                Some((user.clone(), pass.clone()))
            }
            _ => return Err("SMTP username and password must both be set".into()),
        };
        if encryption == SmtpEncryption::None && credentials.is_some() {
            return Err("SMTP authentication requires TLS".into());
        }
        Ok(SmtpSettings {
            host: host.clone(),
            port,
            encryption,
            credentials,
        })
    }

    fn validate(&self) -> Result<(), String> {
        self.settings().map(|_| ())
    }
}

#[cfg(feature = "sendmail")]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SendmailConfig {
    pub command: Setting<String>,
}

#[cfg(feature = "sendmail")]
impl SendmailConfig {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn command(mut self, value: impl Into<Setting<String>>) -> Self {
        self.command = value.into();
        self
    }
    pub(crate) fn executable(&self) -> Result<String, String> {
        let value = self
            .command
            .resolve("/usr/sbin/sendmail".into())
            .map_err(|_| "invalid sendmail command")?;
        if value.is_empty() || value.chars().any(char::is_whitespace) {
            return Err("sendmail command must be an executable path without arguments".into());
        }
        Ok(value)
    }
    fn validate(&self) -> Result<(), String> {
        self.executable().map(|_| ())
    }
}
#[cfg(test)]
#[path = "../tests/unit/config.rs"]
mod tests;
