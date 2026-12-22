use std::{collections::BTreeMap, path::PathBuf};

use nakara_core::Setting;

use crate::{Visibility, path};

/// Named storage disks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StorageConfig {
    pub default: Setting<String>,
    pub disks: BTreeMap<String, StorageDiskConfig>,
}

impl StorageConfig {
    pub fn new(default: impl Into<Setting<String>>) -> Self {
        Self {
            default: default.into(),
            disks: BTreeMap::new(),
        }
    }

    pub fn disk(mut self, name: impl Into<String>, config: impl Into<StorageDiskConfig>) -> Self {
        self.disks.insert(name.into(), config.into());
        self
    }

    pub fn default_name(&self) -> Result<&str, String> {
        let name = self.default.required("default")?;
        if !self.disks.contains_key(name) {
            return Err(format!("default storage disk `{name}` is not defined"));
        }
        Ok(name)
    }
}

/// Checks every disk name and the default disk's settings. The settings of
/// the other disks are checked when `StorageManager` opens them, and a
/// failure there makes only that disk unavailable, so an `s3` disk without a
/// bucket does not stop an application that uses `local`.
impl nakara_core::Configuration for StorageConfig {
    fn validate(&self) -> Result<(), String> {
        for name in self.disks.keys() {
            if !is_name(name) {
                return Err(format!(
                    "disk name `{name}` must be 1-32 characters of a-z, 0-9, or _"
                ));
            }
        }
        let default = self.default_name()?;
        self.disks[default]
            .validate()
            .map_err(|error| format!("disk `{default}`: {error}"))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StorageDiskConfig {
    Local(LocalDiskConfig),
    #[cfg(feature = "s3")]
    S3(Box<S3DiskConfig>),
    Custom(String),
}

impl StorageDiskConfig {
    pub fn kind(&self) -> &str {
        match self {
            Self::Local(_) => "local",
            #[cfg(feature = "s3")]
            Self::S3(_) => "s3",
            Self::Custom(kind) => kind,
        }
    }

    pub(crate) fn validate(&self) -> Result<(), String> {
        match self {
            Self::Local(config) => config.validate(),
            #[cfg(feature = "s3")]
            Self::S3(config) => config.validate(),
            Self::Custom(kind) if is_name(kind) && !built_in(kind) => Ok(()),
            Self::Custom(kind) => Err(format!(
                "custom kind `{kind}` must be a valid name other than a built-in driver"
            )),
        }
    }
}

impl From<LocalDiskConfig> for StorageDiskConfig {
    fn from(value: LocalDiskConfig) -> Self {
        Self::Local(value)
    }
}

#[cfg(feature = "s3")]
impl From<S3DiskConfig> for StorageDiskConfig {
    fn from(value: S3DiskConfig) -> Self {
        Self::S3(Box::new(value))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LocalDiskConfig {
    pub root: Setting<String>,
    pub url: Setting<String>,
    pub visibility: Setting<Visibility>,
}

impl LocalDiskConfig {
    pub const DEFAULT_ROOT: &'static str = "storage/app";

    pub fn new() -> Self {
        Self::default()
    }

    pub fn root(mut self, root: impl Into<Setting<String>>) -> Self {
        self.root = root.into();
        self
    }

    pub fn root_path(&self) -> Result<PathBuf, String> {
        let root = self
            .root
            .resolve(Self::DEFAULT_ROOT.into())
            .map_err(|error| error.to_string())?;
        if root.trim().is_empty() {
            return Err("root must not be empty".into());
        }
        Ok(root.into())
    }

    /// Public base URL for `url()`, such as `https://app.test/storage` or
    /// the root-relative `/storage`. Serving the files is up to the app.
    pub fn url(mut self, url: impl Into<Setting<String>>) -> Self {
        self.url = url.into();
        self
    }

    /// Default visibility applied to written files when the write does
    /// not set one. When unset, files keep the process umask.
    pub fn visibility(mut self, visibility: impl Into<Setting<Visibility>>) -> Self {
        self.visibility = visibility.into();
        self
    }

    pub fn base_url(&self) -> Result<Option<&str>, String> {
        base_url(&self.url, true)
    }

    pub fn default_visibility(&self) -> Result<Option<Visibility>, String> {
        self.visibility
            .get()
            .map(|value| value.copied())
            .map_err(|error| error.to_string())
    }

    fn validate(&self) -> Result<(), String> {
        self.root_path()?;
        self.base_url()?;
        self.default_visibility().map(|_| ())
    }
}

fn base_url(setting: &Setting<String>, allow_relative: bool) -> Result<Option<&str>, String> {
    let value = setting
        .get()
        .map_err(|error| error.to_string())?
        .map(String::as_str);
    if let Some(value) = value {
        path::validate_base_url(value, allow_relative)?;
    }
    Ok(value)
}

#[cfg(feature = "s3")]
#[derive(Clone, Default, PartialEq, Eq)]
pub struct S3DiskConfig {
    pub bucket: Setting<String>,
    pub region: Setting<String>,
    pub endpoint: Setting<String>,
    pub prefix: Setting<String>,
    pub force_path_style: Setting<bool>,
    pub access_key_id: Setting<String>,
    pub secret_access_key: Setting<String>,
    pub session_token: Setting<String>,
    pub url: Setting<String>,
    pub visibility: Setting<Visibility>,
    pub multipart_part_size: Setting<u64>,
}

#[cfg(feature = "s3")]
impl std::fmt::Debug for S3DiskConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("S3DiskConfig")
            .field("bucket", &self.bucket)
            .field("region", &self.region)
            .field("endpoint", &self.endpoint)
            .field("prefix", &self.prefix)
            .field("force_path_style", &self.force_path_style)
            .field("url", &self.url)
            .field("visibility", &self.visibility)
            .field("multipart_part_size", &self.multipart_part_size)
            .field("access_key_id", &"[REDACTED]")
            .field("secret_access_key", &"[REDACTED]")
            .field("session_token", &"[REDACTED]")
            .finish()
    }
}

#[cfg(feature = "s3")]
pub type ExplicitS3Credentials<'a> = (&'a str, &'a str, Option<&'a str>);

#[cfg(feature = "s3")]
impl S3DiskConfig {
    pub fn new(bucket: impl Into<Setting<String>>) -> Self {
        Self {
            bucket: bucket.into(),
            ..Self::default()
        }
    }

    pub fn bucket(mut self, bucket: impl Into<Setting<String>>) -> Self {
        self.bucket = bucket.into();
        self
    }

    pub fn region(mut self, region: impl Into<Setting<String>>) -> Self {
        self.region = region.into();
        self
    }

    pub fn endpoint(mut self, endpoint: impl Into<Setting<String>>) -> Self {
        self.endpoint = endpoint.into();
        self
    }

    pub fn prefix(mut self, prefix: impl Into<Setting<String>>) -> Self {
        self.prefix = prefix.into();
        self
    }

    pub fn force_path_style(mut self, force: impl Into<Setting<bool>>) -> Self {
        self.force_path_style = force.into();
        self
    }

    pub fn access_key_id(mut self, key: impl Into<Setting<String>>) -> Self {
        self.access_key_id = key.into();
        self
    }

    pub fn secret_access_key(mut self, key: impl Into<Setting<String>>) -> Self {
        self.secret_access_key = key.into();
        self
    }

    pub fn session_token(mut self, token: impl Into<Setting<String>>) -> Self {
        self.session_token = token.into();
        self
    }

    /// Public base URL for `url()`, for example a CDN in front of the
    /// bucket. The disk prefix is appended to it.
    pub fn url(mut self, url: impl Into<Setting<String>>) -> Self {
        self.url = url.into();
        self
    }

    /// Default visibility (canned ACL) for writes that do not set one.
    /// When unset no ACL is sent, so buckets with ACLs disabled work.
    pub fn visibility(mut self, visibility: impl Into<Setting<Visibility>>) -> Self {
        self.visibility = visibility.into();
        self
    }

    /// Part size in bytes for `write_stream` multipart uploads: 5 MiB to
    /// 5 GiB, default 8 MiB. Memory per upload is about one part; objects
    /// may have at most 10 000 parts.
    pub fn multipart_part_size(mut self, bytes: impl Into<Setting<u64>>) -> Self {
        self.multipart_part_size = bytes.into();
        self
    }

    pub const DEFAULT_PART_SIZE: u64 = 8 * 1024 * 1024;
    pub const MIN_PART_SIZE: u64 = 5 * 1024 * 1024;
    pub const MAX_PART_SIZE: u64 = 5 * 1024 * 1024 * 1024;

    pub fn part_size(&self) -> Result<u64, String> {
        let size = self
            .multipart_part_size
            .resolve(Self::DEFAULT_PART_SIZE)
            .map_err(|error| error.to_string())?;
        if !(Self::MIN_PART_SIZE..=Self::MAX_PART_SIZE).contains(&size) {
            return Err("multipart_part_size must be between 5 MiB and 5 GiB".into());
        }
        Ok(size)
    }

    pub fn base_url(&self) -> Result<Option<&str>, String> {
        base_url(&self.url, false)
    }

    pub fn default_visibility(&self) -> Result<Option<Visibility>, String> {
        self.visibility
            .get()
            .map(|value| value.copied())
            .map_err(|error| error.to_string())
    }

    pub fn bucket_name(&self) -> Result<&str, String> {
        let bucket = self.bucket.required("bucket")?;
        if bucket.is_empty() || bucket.len() > 255 || bucket.chars().any(char::is_whitespace) {
            return Err("bucket must be a non-empty name without whitespace".into());
        }
        Ok(bucket)
    }

    pub fn region_name(&self) -> Result<Option<&str>, String> {
        optional(&self.region, "region")
    }

    pub fn endpoint_url(&self) -> Result<Option<&str>, String> {
        let endpoint = optional(&self.endpoint, "endpoint")?;
        if let Some(endpoint) = endpoint {
            let parsed =
                url::Url::parse(endpoint).map_err(|_| "endpoint must be a valid http/https URL")?;
            if !matches!(parsed.scheme(), "http" | "https") {
                return Err("endpoint must use http or https".into());
            }
            if parsed.username() != "" || parsed.password().is_some() {
                return Err("endpoint must not contain credentials".into());
            }
            if parsed.query().is_some() || parsed.fragment().is_some() {
                return Err("endpoint must not contain a query or fragment".into());
            }
        }
        Ok(endpoint)
    }

    pub fn key_prefix(&self) -> Result<String, String> {
        let prefix = self
            .prefix
            .get()
            .map_err(|error| error.to_string())?
            .map(String::as_str)
            .unwrap_or("");
        if prefix.is_empty() {
            return Ok(String::new());
        }
        Ok(format!(
            "{}/",
            path::prefix(prefix).map_err(|error| error.to_string())?
        ))
    }

    pub fn path_style(&self) -> Result<bool, String> {
        self.force_path_style
            .resolve(self.endpoint_url()?.is_some())
            .map_err(|error| error.to_string())
    }

    pub fn explicit_credentials(&self) -> Result<Option<ExplicitS3Credentials<'_>>, String> {
        let access = optional(&self.access_key_id, "access_key_id")?;
        let secret = optional(&self.secret_access_key, "secret_access_key")?;
        let token = optional(&self.session_token, "session_token")?;
        match (access, secret) {
            (None, None) if token.is_none() => Ok(None),
            (Some(access), Some(secret)) => Ok(Some((access, secret, token))),
            _ => Err("access_key_id and secret_access_key must be set together".into()),
        }
    }

    fn validate(&self) -> Result<(), String> {
        self.bucket_name()?;
        self.region_name()?;
        self.endpoint_url()?;
        self.key_prefix()?;
        self.path_style()?;
        self.base_url()?;
        self.default_visibility()?;
        self.part_size()?;
        self.explicit_credentials().map(|_| ())
    }
}

#[cfg(feature = "s3")]
fn optional<'a>(setting: &'a Setting<String>, field: &str) -> Result<Option<&'a str>, String> {
    let value = setting
        .get()
        .map_err(|error| error.to_string())?
        .map(String::as_str);
    if value.is_some_and(str::is_empty) {
        return Err(format!("{field} must not be empty"));
    }
    Ok(value)
}

fn built_in(kind: &str) -> bool {
    kind == "local" || (cfg!(feature = "s3") && kind == "s3")
}

fn is_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 32
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}
#[cfg(test)]
#[path = "../tests/unit/config.rs"]
mod tests;
