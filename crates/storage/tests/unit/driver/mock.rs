//! In-process S3 protocol server for tests. The AWS SDK sends real signed
//! requests to it; signatures are not verified.

use std::{
    collections::{BTreeMap, HashMap},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

use axum::{
    Router,
    body::{Body, Bytes},
    extract::{Path, Query, State},
    http::{HeaderMap, Method, Response, StatusCode},
    routing::any,
};

#[derive(Clone, Debug, Default)]
pub struct Object {
    pub bytes: Vec<u8>,
    pub content_type: Option<String>,
    pub cache_control: Option<String>,
    pub content_disposition: Option<String>,
    pub metadata: BTreeMap<String, String>,
    pub acl: Option<String>,
}

#[derive(Default)]
struct Upload {
    key: String,
    object: Object,
    parts: BTreeMap<i32, Vec<u8>>,
}

#[derive(Default)]
pub struct MockState {
    pub objects: Mutex<BTreeMap<String, Object>>,
    uploads: Mutex<HashMap<String, Upload>>,
    /// Simulates Object Ownership "bucket owner enforced".
    pub acl_disabled: AtomicBool,
    pub multipart_completed: AtomicUsize,
    pub multipart_aborted: AtomicUsize,
    pub batch_deletes: AtomicUsize,
    /// Fails the n-th UploadPart (1-based, counted across uploads) with a
    /// non-retryable error when non-zero.
    pub fail_part: AtomicUsize,
    parts_seen: AtomicUsize,
}

impl MockState {
    pub fn open_uploads(&self) -> usize {
        self.uploads.lock().unwrap().len()
    }
}

pub async fn server() -> (String, Arc<MockState>, tokio::task::JoinHandle<()>) {
    let state = Arc::new(MockState::default());
    let router = Router::new()
        .route("/{bucket}", any(bucket))
        .route("/{bucket}/", any(bucket))
        .route("/{bucket}/{*key}", any(object))
        .with_state(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    (endpoint, state, task)
}

async fn bucket(
    State(state): State<Arc<MockState>>,
    method: Method,
    Path(_bucket): Path<String>,
    Query(query): Query<HashMap<String, String>>,
    body: Bytes,
) -> Response<Body> {
    match method {
        Method::PUT => status(StatusCode::OK),
        Method::DELETE => status(StatusCode::NO_CONTENT),
        Method::GET if query.get("list-type").map(String::as_str) == Some("2") => {
            list(&state, &query)
        }
        Method::POST if query.contains_key("delete") => delete_objects(&state, &body),
        _ => error(StatusCode::BAD_REQUEST, "InvalidRequest"),
    }
}

async fn object(
    State(state): State<Arc<MockState>>,
    method: Method,
    Path((_bucket, key)): Path<(String, String)>,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response<Body> {
    let acl_header = header(&headers, "x-amz-acl");
    if acl_header.is_some() && state.acl_disabled.load(Ordering::SeqCst) {
        return error(StatusCode::BAD_REQUEST, "AccessControlListNotSupported");
    }
    match method {
        Method::PUT if query.contains_key("acl") => {
            let mut objects = state.objects.lock().unwrap();
            match objects.get_mut(&key) {
                Some(object) => {
                    object.acl = acl_header;
                    status(StatusCode::OK)
                }
                None => error(StatusCode::NOT_FOUND, "NoSuchKey"),
            }
        }
        Method::GET if query.contains_key("acl") => match state.objects.lock().unwrap().get(&key) {
            Some(object) => xml(acl_policy(object.acl.as_deref() == Some("public-read"))),
            None => error(StatusCode::NOT_FOUND, "NoSuchKey"),
        },
        Method::POST if query.contains_key("uploads") => {
            let id = uuid::Uuid::new_v4().simple().to_string();
            state.uploads.lock().unwrap().insert(
                id.clone(),
                Upload {
                    key: key.clone(),
                    object: attributes(&headers, Vec::new()),
                    parts: BTreeMap::new(),
                },
            );
            xml(format!(
                "<InitiateMultipartUploadResult><Bucket>bucket</Bucket><Key>{}</Key><UploadId>{id}</UploadId></InitiateMultipartUploadResult>",
                escape(&key)
            ))
        }
        Method::PUT if query.contains_key("uploadId") => {
            let seen = state.parts_seen.fetch_add(1, Ordering::SeqCst) + 1;
            if state.fail_part.load(Ordering::SeqCst) == seen {
                return error(StatusCode::BAD_REQUEST, "InvalidRequest");
            }
            let number: i32 = query["partNumber"].parse().unwrap();
            let mut uploads = state.uploads.lock().unwrap();
            let Some(upload) = uploads.get_mut(&query["uploadId"]) else {
                return error(StatusCode::NOT_FOUND, "NoSuchUpload");
            };
            upload.parts.insert(number, body.to_vec());
            Response::builder()
                .status(StatusCode::OK)
                .header("etag", format!("\"part-{number}\""))
                .body(Body::empty())
                .unwrap()
        }
        Method::POST if query.contains_key("uploadId") => {
            let Some(upload) = state.uploads.lock().unwrap().remove(&query["uploadId"]) else {
                return error(StatusCode::NOT_FOUND, "NoSuchUpload");
            };
            let mut object = upload.object;
            object.bytes = upload.parts.into_values().flatten().collect();
            state
                .objects
                .lock()
                .unwrap()
                .insert(upload.key.clone(), object);
            state.multipart_completed.fetch_add(1, Ordering::SeqCst);
            xml(format!(
                "<CompleteMultipartUploadResult><Bucket>bucket</Bucket><Key>{}</Key><ETag>&quot;multipart&quot;</ETag></CompleteMultipartUploadResult>",
                escape(&upload.key)
            ))
        }
        Method::DELETE if query.contains_key("uploadId") => {
            state.uploads.lock().unwrap().remove(&query["uploadId"]);
            state.multipart_aborted.fetch_add(1, Ordering::SeqCst);
            status(StatusCode::NO_CONTENT)
        }
        Method::PUT if headers.contains_key("x-amz-copy-source") => {
            let source = header(&headers, "x-amz-copy-source").unwrap();
            let source = urlencoding::decode(source.trim_start_matches('/'))
                .unwrap()
                .into_owned();
            let source_key = source.split_once('/').map(|(_, key)| key).unwrap_or("");
            let found = state.objects.lock().unwrap().get(source_key).cloned();
            let Some(mut found) = found else {
                return error(StatusCode::NOT_FOUND, "NoSuchKey");
            };
            found.acl = acl_header;
            state.objects.lock().unwrap().insert(key, found);
            xml("<CopyObjectResult><ETag>&quot;etag&quot;</ETag><LastModified>2027-01-01T00:00:00Z</LastModified></CopyObjectResult>".into())
        }
        Method::PUT => {
            let object = attributes(&headers, body.to_vec());
            state.objects.lock().unwrap().insert(key, object);
            Response::builder()
                .status(StatusCode::OK)
                .header("etag", "\"etag\"")
                .body(Body::empty())
                .unwrap()
        }
        Method::GET | Method::HEAD => {
            let Some(object) = state.objects.lock().unwrap().get(&key).cloned() else {
                return if method == Method::HEAD {
                    status(StatusCode::NOT_FOUND)
                } else {
                    error(StatusCode::NOT_FOUND, "NoSuchKey")
                };
            };
            let mut response = Response::builder()
                .status(StatusCode::OK)
                .header("content-length", object.bytes.len())
                .header("etag", "\"etag\"")
                .header("last-modified", "Fri, 01 Jan 2027 00:00:00 GMT");
            let content_type = query
                .get("response-content-type")
                .cloned()
                .or(object.content_type);
            let disposition = query
                .get("response-content-disposition")
                .cloned()
                .or(object.content_disposition);
            for (name, value) in [
                ("content-type", content_type),
                ("cache-control", object.cache_control),
                ("content-disposition", disposition),
            ] {
                if let Some(value) = value {
                    response = response.header(name, value);
                }
            }
            for (name, value) in object.metadata {
                response = response.header(format!("x-amz-meta-{name}"), value);
            }
            let body = if method == Method::HEAD {
                Body::empty()
            } else {
                Body::from(object.bytes)
            };
            response.body(body).unwrap()
        }
        Method::DELETE => {
            state.objects.lock().unwrap().remove(&key);
            status(StatusCode::NO_CONTENT)
        }
        _ => error(StatusCode::BAD_REQUEST, "InvalidRequest"),
    }
}

fn attributes(headers: &HeaderMap, bytes: Vec<u8>) -> Object {
    Object {
        bytes,
        content_type: header(headers, "content-type"),
        cache_control: header(headers, "cache-control"),
        content_disposition: header(headers, "content-disposition"),
        metadata: headers
            .iter()
            .filter_map(|(name, value)| {
                name.as_str()
                    .strip_prefix("x-amz-meta-")
                    .map(|key| (key.to_owned(), value.to_str().unwrap().to_owned()))
            })
            .collect(),
        acl: header(headers, "x-amz-acl"),
    }
}

enum Entry {
    Object(String, usize),
    Prefix(String),
}

fn list(state: &MockState, query: &HashMap<String, String>) -> Response<Body> {
    let prefix = query.get("prefix").cloned().unwrap_or_default();
    let delimiter = query.get("delimiter").cloned();
    let offset = query
        .get("continuation-token")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    let max = query
        .get("max-keys")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(1000);
    let mut entries: Vec<Entry> = Vec::new();
    for (key, object) in state.objects.lock().unwrap().iter() {
        let Some(rest) = key.strip_prefix(&prefix) else {
            continue;
        };
        match delimiter
            .as_deref()
            .and_then(|d| rest.find(d).map(|i| i + d.len()))
        {
            Some(end) => {
                let common = format!("{prefix}{}", &rest[..end]);
                if !matches!(entries.last(), Some(Entry::Prefix(last)) if *last == common) {
                    entries.push(Entry::Prefix(common));
                }
            }
            None => entries.push(Entry::Object(key.clone(), object.bytes.len())),
        }
    }
    let end = (offset + max).min(entries.len());
    let page = &entries[offset.min(entries.len())..end];
    let truncated = end < entries.len();
    let mut body = format!(
        "<ListBucketResult xmlns=\"http://s3.amazonaws.com/doc/2006-03-01/\"><Name>bucket</Name><Prefix>{}</Prefix><KeyCount>{}</KeyCount><MaxKeys>{max}</MaxKeys><IsTruncated>{truncated}</IsTruncated>",
        escape(&prefix),
        page.len()
    );
    for entry in page {
        match entry {
            Entry::Object(key, size) => body.push_str(&format!(
                "<Contents><Key>{}</Key><LastModified>2027-01-01T00:00:00Z</LastModified><ETag>&quot;etag&quot;</ETag><Size>{size}</Size><StorageClass>STANDARD</StorageClass></Contents>",
                escape(key)
            )),
            Entry::Prefix(common) => body.push_str(&format!(
                "<CommonPrefixes><Prefix>{}</Prefix></CommonPrefixes>",
                escape(common)
            )),
        }
    }
    if truncated {
        body.push_str(&format!(
            "<NextContinuationToken>{end}</NextContinuationToken>"
        ));
    }
    body.push_str("</ListBucketResult>");
    xml(body)
}

fn delete_objects(state: &MockState, body: &[u8]) -> Response<Body> {
    state.batch_deletes.fetch_add(1, Ordering::SeqCst);
    let body = String::from_utf8_lossy(body);
    let mut deleted = String::new();
    let mut objects = state.objects.lock().unwrap();
    for part in body.split("<Key>").skip(1) {
        let key = unescape(part.split("</Key>").next().unwrap());
        objects.remove(&key);
        deleted.push_str(&format!("<Deleted><Key>{}</Key></Deleted>", escape(&key)));
    }
    xml(format!("<DeleteResult>{deleted}</DeleteResult>"))
}

fn acl_policy(public: bool) -> String {
    let public_grant = if public {
        "<Grant><Grantee xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" xsi:type=\"Group\"><URI>http://acs.amazonaws.com/groups/global/AllUsers</URI></Grantee><Permission>READ</Permission></Grant>"
    } else {
        ""
    };
    format!(
        "<AccessControlPolicy><Owner><ID>owner</ID></Owner><AccessControlList><Grant><Grantee xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" xsi:type=\"CanonicalUser\"><ID>owner</ID></Grantee><Permission>FULL_CONTROL</Permission></Grant>{public_grant}</AccessControlList></AccessControlPolicy>"
    )
}

fn header(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned)
}

fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn unescape(value: &str) -> String {
    value
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

fn xml(body: String) -> Response<Body> {
    Response::builder()
        .status(StatusCode::OK)
        .header("content-type", "application/xml")
        .body(Body::from(body))
        .unwrap()
}

fn status(code: StatusCode) -> Response<Body> {
    Response::builder()
        .status(code)
        .body(Body::empty())
        .unwrap()
}

fn error(code: StatusCode, name: &str) -> Response<Body> {
    Response::builder()
        .status(code)
        .header("content-type", "application/xml")
        .body(Body::from(format!(
            "<Error><Code>{name}</Code><Message>safe test error</Message></Error>"
        )))
        .unwrap()
}
