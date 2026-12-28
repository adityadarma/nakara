use std::collections::BTreeMap;

use crate::contract::{HeaderMap, StatusCode, header};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UploadedFile {
    pub field_name: String,
    pub file_name: Option<String>,
    pub content_type: Option<String>,
    pub bytes: Vec<u8>,
}

impl UploadedFile {
    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    pub fn extension(&self) -> Option<&str> {
        self.file_name
            .as_deref()
            .and_then(|name| name.rsplit_once('.').map(|(_, extension)| extension))
            .filter(|extension| !extension.is_empty())
    }
}

#[derive(Clone, Debug, Default)]
pub struct MultipartData {
    texts: BTreeMap<String, Vec<String>>,
    files: BTreeMap<String, Vec<UploadedFile>>,
}

impl MultipartData {
    pub fn text(&self, name: &str) -> Option<&str> {
        self.texts.get(name)?.first().map(String::as_str)
    }

    pub fn texts(&self, name: &str) -> &[String] {
        self.texts.get(name).map(Vec::as_slice).unwrap_or_default()
    }

    pub fn file(&self, name: &str) -> Option<&UploadedFile> {
        self.files.get(name)?.first()
    }

    pub fn files(&self, name: &str) -> &[UploadedFile] {
        self.files.get(name).map(Vec::as_slice).unwrap_or_default()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MultipartError {
    status: StatusCode,
    message: String,
}

impl MultipartError {
    pub fn status(&self) -> StatusCode {
        self.status
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

fn error(message: impl Into<String>) -> MultipartError {
    MultipartError {
        status: StatusCode::BAD_REQUEST,
        message: message.into(),
    }
}

/// True for `Content-Type: multipart/form-data`, with its boundary parameter.
pub fn is_multipart_content_type(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .is_some_and(|value| value.trim().eq_ignore_ascii_case("multipart/form-data"))
}

/// The first text field `name` of a multipart body, or `None` when the body
/// cannot be parsed or lacks the field. Middleware uses it to read a form's
/// `_token` before a handler runs.
pub fn multipart_field(headers: &HeaderMap, body: &[u8], name: &str) -> Option<String> {
    multipart_data(headers, body)
        .ok()?
        .text(name)
        .map(str::to_owned)
}

/// Parses an already-buffered multipart request. The dispatcher body limit is
/// applied before this function, so file data is never streamed or retained
/// beyond the framework request limit. File parts keep their raw bytes; text
/// parts must be UTF-8.
pub fn multipart_data(headers: &HeaderMap, body: &[u8]) -> Result<MultipartData, MultipartError> {
    let content_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .ok_or_else(|| error("missing multipart Content-Type"))?;
    let boundary = content_type
        .split(';')
        .map(str::trim)
        .find_map(|part| part.strip_prefix("boundary="))
        .map(|value| value.trim_matches('"'))
        .filter(|value| !value.is_empty())
        .ok_or_else(|| error("missing multipart boundary"))?;
    let delimiter = format!("--{boundary}").into_bytes();
    let separator = format!("\r\n--{boundary}").into_bytes();

    let start = find(body, &delimiter, 0).ok_or_else(|| error("invalid multipart form"))?;
    let mut cursor = start + delimiter.len();
    let mut data = MultipartData::default();
    loop {
        if body[cursor..].starts_with(b"--") {
            break;
        }
        if body[cursor..].starts_with(b"\r\n") {
            cursor += 2;
        }
        let headers_end =
            find(body, b"\r\n\r\n", cursor).ok_or_else(|| error("invalid multipart part"))?;
        let part_headers = std::str::from_utf8(&body[cursor..headers_end])
            .map_err(|_| error("invalid multipart part headers"))?;
        let content_start = headers_end + 4;
        let content_end = find(body, &separator, content_start)
            .ok_or_else(|| error("unterminated multipart form"))?;
        add_part(&mut data, part_headers, &body[content_start..content_end])?;
        cursor = content_end + separator.len();
    }
    Ok(data)
}

fn add_part(data: &mut MultipartData, headers: &str, content: &[u8]) -> Result<(), MultipartError> {
    let mut disposition = None;
    let mut content_type = None;
    for line in headers.split("\r\n") {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        if name.trim().eq_ignore_ascii_case("content-disposition") {
            disposition = Some(value.trim());
        } else if name.trim().eq_ignore_ascii_case("content-type") {
            content_type = Some(value.trim().to_owned());
        }
    }
    let disposition = disposition.ok_or_else(|| error("invalid multipart disposition"))?;
    let parameter = |key: &str| {
        disposition
            .split(';')
            .map(str::trim)
            .find_map(|part| part.strip_prefix(key))
            .map(|value| value.trim_matches('"').to_owned())
    };
    let name = parameter("name=").ok_or_else(|| error("multipart field has no name"))?;
    match parameter("filename=") {
        Some(file_name) => data
            .files
            .entry(name.clone())
            .or_default()
            .push(UploadedFile {
                field_name: name,
                file_name: Some(file_name),
                content_type,
                bytes: content.to_vec(),
            }),
        None => {
            let text = String::from_utf8(content.to_vec())
                .map_err(|_| error("multipart text field must be UTF-8"))?;
            data.texts.entry(name).or_default().push(text);
        }
    }
    Ok(())
}

fn find(haystack: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    haystack
        .get(from..)?
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|position| from + position)
}

#[cfg(test)]
#[path = "../tests/unit/multipart.rs"]
mod tests;
