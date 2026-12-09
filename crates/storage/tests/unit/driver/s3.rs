use std::{sync::atomic::Ordering, time::Duration};

use axum::{
    body::Bytes,
    http::{HeaderMap, Request},
};
use http_body_util::{BodyExt, Full};

use super::*;
use crate::{
    StorageErrorKind, TemporaryUrlOptions, Visibility, WriteOptions,
    test_support::{PatternReader, directory_contract, pattern},
};

mod mock;

impl S3Storage {
    fn with_page_size(mut self, page_size: i32) -> Self {
        self.page_size = page_size;
        self
    }

    /// Tests use parts below the S3 minimum against the mock only.
    fn with_part_size(mut self, part_size: usize) -> Self {
        self.part_size = part_size;
        self
    }
}

/// Minimal HTTP(S) client to follow presigned URLs like a browser would.
async fn http(
    method: &str,
    url: &str,
    headers: &[(String, String)],
    body: Vec<u8>,
) -> (u16, HeaderMap, Vec<u8>) {
    let connector = hyper_rustls::HttpsConnectorBuilder::new()
        .with_provider_and_native_roots(rustls::crypto::aws_lc_rs::default_provider())
        .unwrap()
        .https_or_http()
        .enable_http1()
        .build();
    let client: hyper_util::client::legacy::Client<_, Full<Bytes>> =
        hyper_util::client::legacy::Client::builder(hyper_util::rt::TokioExecutor::new())
            .build(connector);
    let mut request = Request::builder().method(method).uri(url);
    for (name, value) in headers {
        if !name.eq_ignore_ascii_case("host") {
            request = request.header(name, value);
        }
    }
    let response = client
        .request(request.body(Full::new(Bytes::from(body))).unwrap())
        .await
        .unwrap();
    let status = response.status().as_u16();
    let headers = response.headers().clone();
    let body = response
        .into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes()
        .to_vec();
    (status, headers, body)
}

fn config(endpoint: String) -> S3DiskConfig {
    S3DiskConfig::new("bucket")
        .region("us-east-1")
        .endpoint(endpoint)
        .force_path_style(true)
        .access_key_id("admin")
        .secret_access_key("supersecret")
        .prefix(format!("test/{}/", uuid::Uuid::new_v4().simple()))
}

#[tokio::test]
async fn s3_operations_prefix_metadata_and_pagination() {
    let (endpoint, _state, server) = mock::server().await;
    let store = S3Storage::new(&config(endpoint)).unwrap().with_page_size(2);

    assert!(!store.exists("reports/a.txt").await.unwrap());
    store
        .write(
            "reports/a.txt",
            b"first".to_vec(),
            WriteOptions::new().content_type("text/plain"),
        )
        .await
        .unwrap();
    for index in 0..5 {
        store
            .write(
                &format!("reports/page-{index}.txt"),
                vec![index],
                WriteOptions::new(),
            )
            .await
            .unwrap();
    }
    assert_eq!(store.read("reports/a.txt").await.unwrap(), b"first");
    let metadata = store.metadata("reports/a.txt").await.unwrap();
    assert_eq!(metadata.size, 5);
    assert_eq!(metadata.content_type.as_deref(), Some("text/plain"));
    assert!(metadata.etag.is_some() && metadata.modified.is_some());
    assert_eq!(store.list("reports").await.unwrap().len(), 6);

    store.copy("reports/a.txt", "archive/a.txt").await.unwrap();
    store
        .move_object("archive/a.txt", "archive/moved.txt")
        .await
        .unwrap();
    assert!(!store.exists("archive/a.txt").await.unwrap());
    assert_eq!(store.read("archive/moved.txt").await.unwrap(), b"first");
    store
        .move_object("archive/moved.txt", "archive/moved.txt/")
        .await
        .unwrap();
    assert_eq!(store.read("archive/moved.txt").await.unwrap(), b"first");
    assert_eq!(
        store
            .move_object("missing", "missing")
            .await
            .unwrap_err()
            .kind(),
        StorageErrorKind::NotFound
    );
    assert_eq!(
        store.read("missing").await.unwrap_err().kind(),
        StorageErrorKind::NotFound
    );
    store.delete("missing").await.unwrap();
    assert_eq!(
        store.copy("missing", "x").await.unwrap_err().kind(),
        StorageErrorKind::NotFound
    );

    for entry in store.list("").await.unwrap() {
        store.delete(&entry.path).await.unwrap();
    }
    assert!(store.list("").await.unwrap().is_empty());
    server.abort();
}

#[tokio::test]
async fn s3_write_options_urls_and_visibility() {
    let (endpoint, state, server) = mock::server().await;
    let config = config(endpoint.clone());
    let prefix = config.key_prefix().unwrap();
    let store = S3Storage::new(&config).unwrap();

    store
        .write(
            "docs/laporan akhir.pdf",
            b"pdf".to_vec(),
            WriteOptions::new()
                .cache_control("max-age=60")
                .content_disposition("attachment; filename=\"laporan.pdf\"")
                .metadata("owner-id", "42"),
        )
        .await
        .unwrap();
    let metadata = store.metadata("docs/laporan akhir.pdf").await.unwrap();
    assert_eq!(metadata.content_type.as_deref(), Some("application/pdf"));
    assert_eq!(metadata.cache_control.as_deref(), Some("max-age=60"));
    assert_eq!(
        metadata.content_disposition.as_deref(),
        Some("attachment; filename=\"laporan.pdf\"")
    );
    assert_eq!(
        metadata.metadata.get("owner-id").map(String::as_str),
        Some("42")
    );
    let stored = state.objects.lock().unwrap()[&format!("{prefix}docs/laporan akhir.pdf")].clone();
    assert_eq!(stored.acl, None, "no ACL unless visibility is requested");
    assert_eq!(
        store
            .write("bad.txt", vec![1], WriteOptions::new().metadata("Bad", "x"))
            .await
            .unwrap_err()
            .kind(),
        StorageErrorKind::InvalidOptions
    );

    // url(): endpoint path style, virtual-hosted, configured base URL, AWS host.
    assert_eq!(
        store.url("docs/laporan akhir.pdf").await.unwrap(),
        format!("{endpoint}/bucket/{prefix}docs/laporan%20akhir.pdf")
    );
    let virtual_hosted = S3Storage::new(
        &S3DiskConfig::new("bucket")
            .endpoint("https://objects.example.test")
            .force_path_style(false),
    )
    .unwrap();
    assert_eq!(
        virtual_hosted.url("a.txt").await.unwrap(),
        "https://bucket.objects.example.test/a.txt"
    );
    let cdn = S3Storage::new(
        &S3DiskConfig::new("bucket")
            .prefix("tenant")
            .url("https://cdn.example.test/"),
    )
    .unwrap();
    assert_eq!(
        cdn.url("a b.txt").await.unwrap(),
        "https://cdn.example.test/tenant/a%20b.txt"
    );
    for (bucket, expected) in [
        (
            "plain",
            "https://plain.s3.ap-southeast-1.amazonaws.com/a.txt",
        ),
        (
            "dotted.name",
            "https://s3.ap-southeast-1.amazonaws.com/dotted.name/a.txt",
        ),
    ] {
        let aws = S3Storage::new(&S3DiskConfig::new(bucket).region("ap-southeast-1")).unwrap();
        assert_eq!(aws.url("a.txt").await.unwrap(), expected);
    }
    assert_eq!(
        store.url("../x").await.unwrap_err().kind(),
        StorageErrorKind::InvalidPath
    );

    // temporary_url(): signed GET with response overrides.
    let signed = store
        .temporary_url(
            "docs/laporan akhir.pdf",
            Duration::from_secs(60),
            TemporaryUrlOptions::new().response_content_disposition("inline"),
        )
        .await
        .unwrap();
    assert!(signed.contains("X-Amz-Signature=") && signed.contains("X-Amz-Expires=60"));
    let (status, headers, body) = http("GET", &signed, &[], Vec::new()).await;
    assert_eq!((status, body.as_slice()), (200, b"pdf".as_slice()));
    assert_eq!(headers["content-disposition"], "inline");
    for expires in [Duration::ZERO, MAX_LIFETIME_PLUS_ONE] {
        assert_eq!(
            store
                .temporary_url("a.txt", expires, TemporaryUrlOptions::new())
                .await
                .unwrap_err()
                .kind(),
            StorageErrorKind::InvalidOptions
        );
    }

    // temporary_upload_url(): signed PUT whose headers must be sent.
    let upload = store
        .temporary_upload_url(
            "uploads/photo.png",
            Duration::from_secs(300),
            WriteOptions::new().metadata("source", "browser"),
        )
        .await
        .unwrap();
    assert_eq!(upload.method, "PUT");
    assert!(
        upload
            .headers
            .iter()
            .any(|(name, value)| name == "content-type" && value == "image/png")
    );
    let (status, _, _) = http("PUT", &upload.url, &upload.headers, b"png".to_vec()).await;
    assert_eq!(status, 200);
    let uploaded = store.metadata("uploads/photo.png").await.unwrap();
    assert_eq!(uploaded.content_type.as_deref(), Some("image/png"));
    assert_eq!(
        uploaded.metadata.get("source").map(String::as_str),
        Some("browser")
    );
    assert!(!format!("{upload:?}").contains("X-Amz-Signature"));

    // Visibility via canned ACLs, default visibility, and ACL-disabled buckets.
    assert_eq!(
        store.visibility("uploads/photo.png").await.unwrap(),
        Visibility::Private
    );
    store
        .set_visibility("uploads/photo.png", Visibility::Public)
        .await
        .unwrap();
    assert_eq!(
        store.visibility("uploads/photo.png").await.unwrap(),
        Visibility::Public
    );
    assert_eq!(
        store.visibility("missing.png").await.unwrap_err().kind(),
        StorageErrorKind::NotFound
    );
    let public_disk = S3Storage::new(&config.clone().visibility(Visibility::Public)).unwrap();
    public_disk
        .write("public.txt", vec![1], WriteOptions::new())
        .await
        .unwrap();
    public_disk
        .write(
            "private.txt",
            vec![1],
            WriteOptions::new().visibility(Visibility::Private),
        )
        .await
        .unwrap();
    {
        let objects = state.objects.lock().unwrap();
        assert_eq!(
            objects[&format!("{prefix}public.txt")].acl.as_deref(),
            Some("public-read")
        );
        assert_eq!(
            objects[&format!("{prefix}private.txt")].acl.as_deref(),
            Some("private")
        );
    }
    state.acl_disabled.store(true, Ordering::SeqCst);
    let error = store
        .set_visibility("uploads/photo.png", Visibility::Private)
        .await
        .unwrap_err();
    assert_eq!(error.kind(), StorageErrorKind::Unsupported);
    assert!(error.to_string().contains("ACLs disabled"));
    store
        .write("no-acl.txt", vec![1], WriteOptions::new())
        .await
        .expect("writes without visibility never send an ACL");
    server.abort();
}

#[tokio::test]
async fn s3_directories_and_batch_deletes() {
    let (endpoint, state, server) = mock::server().await;
    let config = config(endpoint);
    let prefix = config.key_prefix().unwrap();
    // A page size of 2 exercises delimiter and continuation handling.
    let store = S3Storage::new(&config).unwrap().with_page_size(2);
    // Another disk prefix in the same bucket must stay untouched.
    state
        .objects
        .lock()
        .unwrap()
        .insert("outside/docs/a.txt".into(), mock::Object::default());
    directory_contract(&store).await;
    assert!(
        state.batch_deletes.load(Ordering::SeqCst) >= 2,
        "DeleteObjects used"
    );
    let objects = state.objects.lock().unwrap();
    assert!(objects.contains_key("outside/docs/a.txt"));
    assert!(
        objects.keys().all(|key| !key.starts_with(&prefix)),
        "{objects:?}"
    );
    drop(objects);
    server.abort();
}

#[tokio::test]
async fn s3_streams_use_bounded_multipart_uploads() {
    let (endpoint, state, server) = mock::server().await;
    let config = config(endpoint);
    let prefix = config.key_prefix().unwrap();
    let part = 64 * 1024;
    let store = S3Storage::new(&config).unwrap().with_part_size(part);

    // Small streams use one PutObject.
    store
        .write_stream(
            "small.bin",
            Box::pin(PatternReader::new(part - 1)),
            WriteOptions::new(),
        )
        .await
        .unwrap();
    assert_eq!(state.multipart_completed.load(Ordering::SeqCst), 0);
    assert_eq!(store.read("small.bin").await.unwrap(), pattern(part - 1));

    // Larger streams are uploaded part by part with the object attributes.
    let size = 3 * part + 123;
    store
        .write_stream(
            "big/video.mp4",
            Box::pin(PatternReader::new(size)),
            WriteOptions::new()
                .metadata("owner-id", "7")
                .visibility(Visibility::Private),
        )
        .await
        .unwrap();
    assert_eq!(state.multipart_completed.load(Ordering::SeqCst), 1);
    let mut reader = store.read_stream("big/video.mp4").await.unwrap();
    let mut found = Vec::new();
    reader.read_to_end(&mut found).await.unwrap();
    assert_eq!(found, pattern(size));
    let stored = state.objects.lock().unwrap()[&format!("{prefix}big/video.mp4")].clone();
    assert_eq!(stored.content_type.as_deref(), Some("video/mp4"));
    assert_eq!(
        stored.metadata.get("owner-id").map(String::as_str),
        Some("7")
    );
    assert_eq!(stored.acl.as_deref(), Some("private"));

    // A failing part or a failing source aborts the upload.
    state.fail_part.store(6, Ordering::SeqCst);
    let error = store
        .write_stream(
            "failed.bin",
            Box::pin(PatternReader::new(size)),
            WriteOptions::new(),
        )
        .await
        .unwrap_err();
    assert_eq!(error.kind(), StorageErrorKind::Backend);
    let error = store
        .write_stream(
            "source.bin",
            Box::pin(PatternReader::failing(2 * part)),
            WriteOptions::new(),
        )
        .await
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "storage write_stream: reading the source stream failed"
    );
    assert_eq!(state.multipart_aborted.load(Ordering::SeqCst), 2);
    assert_eq!(state.open_uploads(), 0);
    assert!(!store.exists("failed.bin").await.unwrap());
    assert!(!store.exists("source.bin").await.unwrap());
    assert_eq!(
        store.read_stream("missing.bin").await.err().unwrap().kind(),
        StorageErrorKind::NotFound
    );
    server.abort();
}

const MAX_LIFETIME_PLUS_ONE: Duration =
    Duration::from_secs(crate::MAX_TEMPORARY_URL_LIFETIME.as_secs() + 1);

#[tokio::test]
async fn s3_errors_never_show_endpoint_or_credentials() {
    let config = S3DiskConfig::new("bucket")
        .region("us-east-1")
        .endpoint("http://127.0.0.1:1")
        .force_path_style(true)
        .access_key_id("admin")
        .secret_access_key("supersecret");
    let store = S3Storage::new(&config).unwrap();
    let error = store.read("object").await.unwrap_err().to_string();
    assert_eq!(error, "storage read: backend operation failed");
    assert!(!error.contains("admin") && !error.contains("supersecret"));
    assert!(!error.contains("127.0.0.1"));
}

/// Opt-in test against a real S3 bucket. Runs only when
/// `NAKARA_TEST_S3_BUCKET` is set; credentials and region come from the
/// standard AWS provider chain. Uses a random prefix, deletes every object
/// under it afterwards (even on failure), never creates or deletes the
/// bucket, and never makes an object public.
#[tokio::test]
async fn live_s3_bucket_when_configured() {
    let Ok(bucket) = std::env::var("NAKARA_TEST_S3_BUCKET") else {
        return;
    };
    let prefix = format!("nakara-storage-test/{}", uuid::Uuid::new_v4());
    eprintln!("live S3 scenario using prefix {prefix}/");
    let mut config = S3DiskConfig::new(bucket.clone()).prefix(prefix.clone());
    if let Ok(region) = std::env::var("AWS_REGION") {
        config = config.region(region);
    }
    let store = Arc::new(
        S3Storage::new(&config)
            .unwrap()
            .with_page_size(2)
            .with_part_size(S3DiskConfig::MIN_PART_SIZE as usize),
    );

    let body = tokio::spawn({
        let store = store.clone();
        async move { live_scenario(&store).await }
    })
    .await;

    let client = store.client().await;
    let full_prefix = format!("{prefix}/");
    let mut leftovers = 0;
    loop {
        let page = client
            .list_objects_v2()
            .bucket(&bucket)
            .prefix(&full_prefix)
            .send()
            .await
            .expect("cleanup listing failed");
        if page.contents().is_empty() {
            break;
        }
        for object in page.contents() {
            leftovers += 1;
            client
                .delete_object()
                .bucket(&bucket)
                .key(object.key().unwrap())
                .send()
                .await
                .expect("cleanup delete failed");
        }
    }
    // Needs s3:ListBucketMultipartUploads; drivers abort their own failed
    // uploads, so a key without that permission only skips this check.
    let uploads = match client
        .list_multipart_uploads()
        .bucket(&bucket)
        .prefix(&full_prefix)
        .send()
        .await
    {
        Ok(uploads) => uploads.uploads().to_vec(),
        Err(_) => {
            eprintln!("note: cannot list multipart uploads with this key; skipped");
            Vec::new()
        }
    };
    for upload in &uploads {
        leftovers += 1;
        client
            .abort_multipart_upload()
            .bucket(&bucket)
            .key(upload.key().unwrap())
            .upload_id(upload.upload_id().unwrap())
            .send()
            .await
            .expect("cleanup multipart abort failed");
    }
    if let Err(panic) = body {
        std::panic::resume_unwind(panic.into_panic());
    }
    assert_eq!(leftovers, 0, "scenario should leave the prefix empty");
}

async fn live_scenario(store: &S3Storage) {
    let odd = "reports/laporan akhir+ü (1).txt";
    assert!(!store.exists("reports/a.txt").await.unwrap());
    store
        .write(
            "reports/a.txt",
            b"first".to_vec(),
            WriteOptions::new().content_type("text/plain"),
        )
        .await
        .unwrap();
    store
        .write(odd, b"odd".to_vec(), WriteOptions::new())
        .await
        .unwrap();
    for index in 0..4 {
        store
            .write(
                &format!("reports/page-{index}.txt"),
                vec![index],
                WriteOptions::new(),
            )
            .await
            .unwrap();
    }
    assert!(store.exists("reports/a.txt").await.unwrap());
    assert_eq!(store.read("reports/a.txt").await.unwrap(), b"first");
    assert_eq!(store.read(odd).await.unwrap(), b"odd");
    let metadata = store.metadata("reports/a.txt").await.unwrap();
    assert_eq!(metadata.size, 5);
    assert_eq!(metadata.content_type.as_deref(), Some("text/plain"));
    assert!(metadata.etag.is_some() && metadata.modified.is_some());

    let listed = store.list("reports").await.unwrap();
    assert_eq!(listed.len(), 6, "pagination with page size 2");
    assert!(listed.iter().any(|entry| entry.path == odd));
    assert!(store.list("rep").await.unwrap().is_empty());

    store.copy(odd, "archive/copied.txt").await.unwrap();
    assert_eq!(store.read("archive/copied.txt").await.unwrap(), b"odd");
    store
        .move_object("reports/a.txt", "archive/moved.txt")
        .await
        .unwrap();
    assert!(!store.exists("reports/a.txt").await.unwrap());
    assert_eq!(store.read("archive/moved.txt").await.unwrap(), b"first");

    let missing = store.read("missing.txt").await.unwrap_err();
    assert_eq!(missing.kind(), StorageErrorKind::NotFound);
    assert_eq!(
        store.metadata("missing.txt").await.unwrap_err().kind(),
        StorageErrorKind::NotFound
    );
    store.delete("missing.txt").await.unwrap();
    assert_eq!(
        store.copy("missing.txt", "x.txt").await.unwrap_err().kind(),
        StorageErrorKind::NotFound
    );

    live_urls_and_attributes(store).await;
    live_streams(store).await;
    for entry in store.list("").await.unwrap() {
        store.delete(&entry.path).await.unwrap();
    }
    directory_contract(store).await;

    let secrets: Vec<String> = ["AWS_ACCESS_KEY_ID", "AWS_SECRET_ACCESS_KEY"]
        .into_iter()
        .filter_map(|name| std::env::var(name).ok())
        .collect();
    let bad = S3Storage::new(
        &S3DiskConfig::new(store.bucket.clone())
            .region(store.region.clone().unwrap_or_else(|| "us-east-1".into()))
            .access_key_id("AKIANAKARAINVALIDKEY0")
            .secret_access_key("nakara-invalid-secret-value"),
    )
    .unwrap();
    let denied = bad.read("reports/page-0.txt").await.unwrap_err();
    assert_eq!(denied.kind(), StorageErrorKind::Backend);
    for message in [missing.to_string(), denied.to_string()] {
        assert!(!message.contains("nakara-invalid-secret-value"));
        assert!(!message.contains("AKIANAKARAINVALIDKEY0"));
        assert!(!message.contains(&store.bucket));
        for secret in &secrets {
            assert!(!message.contains(secret.as_str()));
        }
    }

    for entry in store.list("").await.unwrap() {
        store.delete(&entry.path).await.unwrap();
    }
    assert!(store.list("").await.unwrap().is_empty());
}

async fn live_streams(store: &S3Storage) {
    // 5 MiB parts (the S3 minimum): 11 MiB + 7 bytes needs three parts.
    let size = 11 * 1024 * 1024 + 7;
    store
        .write_stream(
            "streams/big.bin",
            Box::pin(PatternReader::new(size)),
            WriteOptions::new().metadata("kind", "multipart"),
        )
        .await
        .unwrap();
    let metadata = store.metadata("streams/big.bin").await.unwrap();
    assert_eq!(metadata.size, size as u64);
    assert!(
        metadata.etag.as_deref().unwrap_or("").contains("-3"),
        "three parts"
    );
    assert_eq!(
        metadata.metadata.get("kind").map(String::as_str),
        Some("multipart")
    );
    let mut reader = store.read_stream("streams/big.bin").await.unwrap();
    let mut found = Vec::new();
    reader.read_to_end(&mut found).await.unwrap();
    assert!(found == pattern(size), "streamed bytes differ");

    store
        .write_stream(
            "streams/small.txt",
            Box::pin(PatternReader::new(10)),
            WriteOptions::new(),
        )
        .await
        .unwrap();
    assert_eq!(store.read("streams/small.txt").await.unwrap(), pattern(10));

    let error = store
        .write_stream(
            "streams/failed.bin",
            Box::pin(PatternReader::failing(6 * 1024 * 1024)),
            WriteOptions::new(),
        )
        .await
        .unwrap_err();
    assert_eq!(error.kind(), StorageErrorKind::Backend);
    assert!(!store.exists("streams/failed.bin").await.unwrap());
}

async fn live_urls_and_attributes(store: &S3Storage) {
    store
        .write(
            "docs/laporan akhir.pdf",
            b"pdf".to_vec(),
            WriteOptions::new()
                .cache_control("max-age=60")
                .content_disposition("attachment; filename=\"laporan.pdf\"")
                .metadata("owner-id", "42"),
        )
        .await
        .unwrap();
    let metadata = store.metadata("docs/laporan akhir.pdf").await.unwrap();
    assert_eq!(metadata.content_type.as_deref(), Some("application/pdf"));
    assert_eq!(metadata.cache_control.as_deref(), Some("max-age=60"));
    assert_eq!(
        metadata.metadata.get("owner-id").map(String::as_str),
        Some("42")
    );

    let region = store.region.clone().expect("live test sets AWS_REGION");
    let url = store.url("docs/laporan akhir.pdf").await.unwrap();
    assert!(
        url.starts_with(&format!(
            "https://{}.s3.{region}.amazonaws.com/",
            store.bucket
        )) || url.starts_with(&format!("https://s3.{region}.amazonaws.com/"))
    );
    assert!(url.ends_with("/docs/laporan%20akhir.pdf"));
    // The object is private, so the unsigned URL must be refused.
    assert_eq!(http("GET", &url, &[], Vec::new()).await.0, 403);

    let signed = store
        .temporary_url(
            "docs/laporan akhir.pdf",
            Duration::from_secs(60),
            TemporaryUrlOptions::new().response_content_disposition("inline"),
        )
        .await
        .unwrap();
    let (status, headers, body) = http("GET", &signed, &[], Vec::new()).await;
    assert_eq!((status, body.as_slice()), (200, b"pdf".as_slice()));
    assert_eq!(headers["content-disposition"], "inline");

    let short = store
        .temporary_url(
            "docs/laporan akhir.pdf",
            Duration::from_secs(1),
            TemporaryUrlOptions::new(),
        )
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(
        http("GET", &short, &[], Vec::new()).await.0,
        403,
        "expired URL"
    );

    let upload = store
        .temporary_upload_url(
            "uploads/photo.png",
            Duration::from_secs(300),
            WriteOptions::new().metadata("source", "browser"),
        )
        .await
        .unwrap();
    let (status, _, _) = http("PUT", &upload.url, &upload.headers, b"png".to_vec()).await;
    assert_eq!(status, 200);
    let uploaded = store.metadata("uploads/photo.png").await.unwrap();
    assert_eq!(uploaded.content_type.as_deref(), Some("image/png"));
    assert_eq!(
        uploaded.metadata.get("source").map(String::as_str),
        Some("browser")
    );
    assert_eq!(store.read("uploads/photo.png").await.unwrap(), b"png");
    // Tampering with the signed headers must be rejected.
    let tampered: Vec<_> = upload
        .headers
        .iter()
        .map(|(name, value)| {
            if name == "content-type" {
                (name.clone(), "text/html".to_owned())
            } else {
                (name.clone(), value.clone())
            }
        })
        .collect();
    assert_eq!(
        http("PUT", &upload.url, &tampered, b"<html>".to_vec())
            .await
            .0,
        403
    );

    assert_eq!(
        store.visibility("uploads/photo.png").await.unwrap(),
        Visibility::Private
    );
    // Only ever set private: either applied, or ACLs are disabled.
    match store
        .set_visibility("uploads/photo.png", Visibility::Private)
        .await
    {
        Ok(()) => {}
        Err(error) => assert_eq!(error.kind(), StorageErrorKind::Unsupported, "{error}"),
    }
}
