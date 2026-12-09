use crate::StorageError;

pub(crate) const MAX_PATH_BYTES: usize = 1024;

pub(crate) fn object_path(value: &str) -> Result<String, StorageError> {
    normalize(value, false)
}

pub(crate) fn prefix(value: &str) -> Result<String, StorageError> {
    normalize(value, true)
}

fn normalize(value: &str, allow_empty: bool) -> Result<String, StorageError> {
    let value = value.trim_end_matches('/');
    if value.is_empty() {
        return if allow_empty {
            Ok(String::new())
        } else {
            Err(StorageError::invalid_path("object path must not be empty"))
        };
    }
    if value.len() > MAX_PATH_BYTES
        || value.starts_with('/')
        || value.contains('\\')
        || value.chars().any(char::is_control)
        || value
            .split('/')
            .any(|segment| segment.is_empty() || matches!(segment, "." | ".."))
    {
        return Err(StorageError::invalid_path(
            "path must be relative, normalized, and contain no traversal",
        ));
    }
    Ok(value.to_owned())
}

/// A non-root directory, for destructive directory operations.
pub(crate) fn directory(operation: &'static str, value: &str) -> Result<String, StorageError> {
    let directory = prefix(value)?;
    if directory.is_empty() {
        return Err(StorageError::new(
            operation,
            crate::StorageErrorKind::InvalidPath,
            "refusing to operate on the disk root",
        ));
    }
    Ok(directory)
}

/// The part of `path` below `directory` (empty `directory` = root).
pub(crate) fn child<'a>(directory: &str, path: &'a str) -> Option<&'a str> {
    if directory.is_empty() {
        return (!path.is_empty()).then_some(path);
    }
    path.strip_prefix(directory)?
        .strip_prefix('/')
        .filter(|rest| !rest.is_empty())
}

/// Every directory between `directory` and each of `paths`' parents.
pub(crate) fn ancestors_under<'a>(
    directory: &str,
    paths: impl Iterator<Item = &'a str>,
) -> Vec<String> {
    let mut found = std::collections::BTreeSet::new();
    for path in paths {
        let Some(rest) = child(directory, path) else {
            continue;
        };
        let mut current = directory.to_owned();
        let segments: Vec<&str> = rest.split('/').collect();
        for segment in &segments[..segments.len() - 1] {
            if !current.is_empty() {
                current.push('/');
            }
            current.push_str(segment);
            found.insert(current.clone());
        }
    }
    found.into_iter().collect()
}

/// Percent-encodes every segment of a normalized path (RFC 3986
/// unreserved characters stay as they are) while keeping `/`.
pub(crate) fn encode_url_path(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'/') {
            encoded.push(byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

/// A public base URL: `http(s)://host[:port][/path]` without credentials,
/// query, or fragment. `allow_relative` also accepts a root-relative path
/// such as `/storage` (local disks served by the application).
pub(crate) fn validate_base_url(value: &str, allow_relative: bool) -> Result<(), String> {
    if value.is_empty()
        || value.len() > 2048
        || value
            .bytes()
            .any(|b| b.is_ascii_whitespace() || b.is_ascii_control())
        || value.contains(['?', '#', '\\'])
    {
        return Err("url must be an http/https URL without query or fragment".into());
    }
    if allow_relative && value.starts_with('/') && !value.starts_with("//") {
        return Ok(());
    }
    let rest = value
        .strip_prefix("https://")
        .or_else(|| value.strip_prefix("http://"))
        .ok_or("url must use http or https")?;
    let authority = rest.split('/').next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return Err("url must have a host and no credentials".into());
    }
    Ok(())
}

pub(crate) fn join_url(base: &str, path: &str) -> String {
    format!("{}/{}", base.trim_end_matches('/'), encode_url_path(path))
}
#[cfg(test)]
#[path = "../tests/unit/path.rs"]
mod tests;
