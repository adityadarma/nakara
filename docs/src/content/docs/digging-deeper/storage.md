---
title: Storage
description: Named file storage disks on the local filesystem or S3-compatible object storage, with one async API.
---

The `nakara-storage` package gives the application named disks. Each disk is either a directory on the local filesystem (`local`) or a bucket on Amazon S3 or an S3-compatible service (`s3`). Code works through the `Storage` trait, so the same code runs against either.

## Installing

```bash
nakara new media --with storage --driver storage=local --driver storage=s3
# or, in an existing project
nakara add storage --driver storage=s3
```

Without a `--driver`, the CLI installs the `local` disk. The CLI writes `src/config/storage.rs`, registers `StorageProvider` in `src/providers/mod.rs`, and adds the disk's variables to `.env.example`.

| Disk | Kind | Facade features | Notes |
| --- | --- | --- | --- |
| `local` | `StorageDiskConfig::Local` | `storage` | Always available. |
| `s3` | `StorageDiskConfig::S3` | `storage`, `storage-s3` | Only `storage-s3` pulls in the AWS SDK. |

## Configuration

`src/config/storage.rs` returns a `StorageConfig` struct literal. With both disks it looks like this:

```rust
use nakara::core::env::{self, EnvError};
use nakara::storage::StorageConfig;

pub fn storage() -> Result<StorageConfig, EnvError> {
    Ok(StorageConfig {
        default: env::string("STORAGE_DISK").default("local").into(),
        disks: [
            (
                "local".into(),
                nakara::storage::StorageDiskConfig::Local(nakara::storage::LocalDiskConfig {
                    root: env::string("STORAGE_LOCAL_ROOT").into(),
                    url: env::string("STORAGE_LOCAL_URL").into(),
                    ..Default::default()
                }),
            ),
            (
                "s3".into(),
                nakara::storage::StorageDiskConfig::S3(Box::new(nakara::storage::S3DiskConfig {
                    bucket: env::string("AWS_BUCKET").into(),
                    region: env::string("AWS_DEFAULT_REGION").into(),
                    endpoint: env::string("AWS_ENDPOINT").into(),
                    url: env::string("AWS_URL").into(),
                    prefix: env::string("AWS_PREFIX").into(),
                    force_path_style: env::parse("AWS_USE_PATH_STYLE_ENDPOINT").into(),
                    access_key_id: env::string("AWS_ACCESS_KEY_ID").into(),
                    secret_access_key: env::string("AWS_SECRET_ACCESS_KEY").into(),
                    session_token: env::string("AWS_SESSION_TOKEN").into(),
                    ..Default::default()
                })),
            ),
        ]
        .into(),
    })
}
```

Disk names use 1 to 32 characters of `a-z`, `0-9`, or `_`, and `default` must name one of `disks`.

### Validation of non-default disks

At startup the default disk's settings are fully checked, and an invalid default disk stops the application. Every other disk is checked when `StorageManager` opens it during boot. If that check fails, only that disk becomes unavailable, and the application still starts. An `s3` disk without a bucket therefore does not stop an application that writes to `local`.

Asking for an unavailable disk returns `NamedResourceError::Unavailable` with the reason:

```text
storage disk `s3` is not available: disk `s3`: bucket is required
```

An unknown name returns `NamedResourceError::NotDefined`.

### Environment variables

| Variable | Disk | Default | Meaning |
| --- | --- | --- | --- |
| `STORAGE_DISK` | all | the disk chosen at `nakara new` | Name of the default disk. |
| `STORAGE_LOCAL_ROOT` | `local` | `storage/app` | Root directory of the disk. |
| `STORAGE_LOCAL_URL` | `local` | unset | Base of `url()`, for example `/storage` or `https://app.test/storage`. Serving the files is up to the application. |
| `AWS_BUCKET` | `s3` | required | Bucket name. |
| `AWS_DEFAULT_REGION` | `s3` | from the AWS SDK | Region. |
| `AWS_ENDPOINT` | `s3` | unset | Endpoint of an S3-compatible service such as MinIO or Cloudflare R2. Must be an `http` or `https` URL without credentials, query, or fragment. |
| `AWS_USE_PATH_STYLE_ENDPOINT` | `s3` | `true` when `AWS_ENDPOINT` is set, else `false` | Path-style addressing (`endpoint/bucket/key`). |
| `AWS_URL` | `s3` | unset | Public base URL for `url()`, for example a CDN. The disk prefix is appended. |
| `AWS_PREFIX` | `s3` | empty | Key prefix. Every object of the disk lives under it, and the disk never reads or writes outside it. |
| `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY` | `s3` | unset | Explicit credentials. Set both or neither. When neither is set, the AWS SDK's default chain is used (environment, profile, instance or task role). |
| `AWS_SESSION_TOKEN` | `s3` | unset | Session token for temporary credentials. |

:::caution
An empty value is not the same as an unset one. `AWS_SESSION_TOKEN=` sets the token to an empty string, which the `s3` disk rejects. `.env.example` lists `AWS_BUCKET=`, `AWS_ACCESS_KEY_ID=`, and `AWS_SECRET_ACCESS_KEY=` with empty values: fill them in, or delete the lines to use the default credential chain.
:::

Settings without an env variable in the generated file:

| Field | Unset means |
| --- | --- |
| `LocalDiskConfig::visibility` | Written files keep the process umask. |
| `S3DiskConfig::visibility` | No ACL is sent, so buckets with ACLs disabled work. |
| `S3DiskConfig::multipart_part_size` | 8 MiB. Allowed range 5 MiB to 5 GiB. |

Both `visibility` fields accept `env::parse("...")` with the values `public` and `private`.

## Using a disk

`StorageProvider` binds two values in every execution mode (HTTP, worker, scheduler, console):

- `StorageManager`, with every disk by name;
- the default disk as `Arc<dyn Storage>`.

```rust
use std::sync::Arc;

use nakara::storage::{Storage, StorageManager, WriteOptions};

async fn archive(container: &nakara::core::Container, pdf: Vec<u8>) -> anyhow::Result<()> {
    let disk = container.resolve::<Arc<dyn Storage>>()?;
    disk.write(
        "reports/2027.pdf",
        pdf,
        WriteOptions::new().content_type("application/pdf"),
    )
    .await?;

    let bytes = disk.read("reports/2027.pdf").await?;
    let info = disk.metadata("reports/2027.pdf").await?;
    println!("{} bytes, modified {:?}", info.size, info.modified);

    let archive = container.resolve::<StorageManager>()?.disk("s3")?;
    archive.write("archive/2027.pdf", bytes, WriteOptions::new()).await?;
    disk.delete("reports/2027.pdf").await?;
    Ok(())
}
```

In an HTTP handler, take the services with `Inject<StorageManager>` or `Inject<Arc<dyn Storage>>`.

### Paths

Paths are relative object names separated by `/`. Absolute paths, `.`, `..`, empty segments, backslashes, control characters, and paths over 1024 bytes are rejected before the disk or network is touched.

### Methods

| Group | Methods | `local` | `s3` |
| --- | --- | --- | --- |
| Basic | `read`, `write`, `delete`, `exists`, `metadata`, `list`, `copy`, `move_object` | yes | yes. `move_object` copies, then deletes. `copy` uses `CopyObject` (up to 5 GB). |
| URLs | `url(path)` | needs `STORAGE_LOCAL_URL` | `AWS_URL`, or the bucket URL from endpoint and region |
| | `temporary_url(path, expires, TemporaryUrlOptions)` | `Unsupported` | presigned GET |
| | `temporary_upload_url(path, expires, WriteOptions)` | `Unsupported` | presigned PUT |
| Visibility | `visibility`, `set_visibility` | file mode `0644` or `0600` | canned ACL `public-read` or `private` |
| Streaming | `read_stream`, `write_stream` | streams through a temporary file, then renames | multipart upload |
| Directories | `files`, `all_files`, `directories`, `all_directories`, `make_directory`, `delete_directory` | real directories | prefixes. `make_directory` writes a `dir/` marker. |
| Helpers | `delete_many`, `append`, `prepend`, `missing`, `size`, `last_modified`, `mime_type` | yes | yes. Deletes use `DeleteObjects` in batches of 1000. |

Notes on the methods:

- `delete` of a missing object is not an error.
- `list(prefix)` is recursive and returns `StorageMetadata` values. An empty prefix lists the whole disk. On `local`, it never follows symlinks.
- `metadata` returns `path`, `size`, `modified`, `etag`, `content_type`, `cache_control`, `content_disposition`, and the user `metadata` map. The last three, and the map, are always empty on `local`.
- `url()` does not check whether the object exists.
- `delete_directory("")` is refused so the disk root cannot be deleted. A missing directory is not an error.
- `append` and `prepend` read the whole object and write it again. They are not atomic across processes, and on S3 they do not keep the object's attributes.
- On `local`, `write` is atomic: it writes a temporary file and renames it, so readers never see a partial file. Symlinks anywhere in a path are refused.

### Write options

`WriteOptions` carries optional attributes of the written object:

```rust
use nakara::storage::{Visibility, WriteOptions};

let options = WriteOptions::new()
    .content_type("application/pdf")
    .visibility(Visibility::Private)
    .cache_control("private, max-age=60")
    .content_disposition("attachment; filename=\"invoice-1.pdf\"")
    .metadata("owner-id", "42");
```

`local` applies only `visibility`. `s3` stores every attribute, and guesses the content type from the file extension when it is not set. Values are checked so they cannot inject HTTP headers: they must be printable ASCII, metadata keys use `a-z`, `0-9`, and `-`, and metadata keys and values total at most 2 KiB.

## Visibility

`Visibility` is `Public` or `Private`. The disk's default comes from `LocalDiskConfig::visibility` or `S3DiskConfig::visibility`, and `WriteOptions::visibility` overrides it for one write.

- On `local`, `Public` is file mode `0644` and `Private` is `0600`. Without a default, new files keep the process umask, and overwriting a file without a visibility keeps its old permissions.
- On `s3`, visibility is the canned ACL `public-read` or `private`. Without a default no ACL is sent. Buckets with ACLs disabled (Object Ownership "bucket owner enforced", the AWS default) reject `set_visibility` with `Unsupported`, and public access is set with a bucket policy instead.

## Temporary URLs

On `s3`, `temporary_url` creates a presigned download URL, and `temporary_upload_url` creates a presigned upload request. Both are valid for 1 second to 7 days (`MAX_TEMPORARY_URL_LIFETIME`).

```rust
use std::time::Duration;

use nakara::storage::{TemporaryUrlOptions, WriteOptions};

let link = disk
    .temporary_url(
        "invoices/1.pdf",
        Duration::from_secs(300),
        TemporaryUrlOptions::new().response_content_disposition("attachment; filename=\"invoice.pdf\""),
    )
    .await?;

let upload = disk
    .temporary_upload_url(
        "uploads/avatar.png",
        Duration::from_secs(600),
        WriteOptions::new().content_type("image/png"),
    )
    .await?;
// Send upload.url, upload.method, and upload.headers to the client.
```

The client must send `upload.method` to `upload.url` with every header in `upload.headers`, or the signature does not match. A presigned URL cannot be revoked before it expires, except by revoking the credentials that signed it. With temporary credentials, the URL also stops working when the session token expires. `Debug` output of `TemporaryUploadUrl` hides the URL.

## Streaming and multipart uploads

`read_stream` returns a `StorageReader` (an `AsyncRead`), and `write_stream` takes one:

```rust
let file = tokio::fs::File::open("video.mp4").await?;
disk.write_stream("videos/intro.mp4", Box::pin(file), WriteOptions::new()).await?;

let mut reader = disk.read_stream("videos/intro.mp4").await?;
```

On `s3`, a stream smaller than one part is sent as a single `PutObject`. A larger stream uses multipart upload with parts of `multipart_part_size` bytes, so memory use is about one part. An object can have at most 10,000 parts. With the default 8 MiB parts, that is about 78 GiB, and a larger object needs a bigger part size. If a part or the source stream fails, the upload is aborted so no unfinished parts are left in the bucket.

## Errors

Every method returns `StorageError`. `error.kind()` is one of `InvalidPath`, `InvalidOptions`, `NotFound`, `AlreadyExists`, `Unsupported`, or `Backend`. Error messages never contain local absolute paths, bucket names, endpoints, credentials, SDK messages, or object contents. `Debug` output of `S3DiskConfig` hides the access key, secret, and session token.

## Custom disks

Implement `Storage` for another backend and register a factory for its kind. Name the kind in the config with `StorageDiskConfig::Custom`:

```rust
// src/providers/mod.rs
StorageProvider::new().extend("ftp", |ctx| Ok(Arc::new(FtpStorage::new(ctx.name())) as Arc<dyn Storage>))

// src/config/storage.rs
("backups".into(), StorageDiskConfig::Custom("ftp".into())),
```

A custom driver must implement `read`, `write`, `delete`, `exists`, `metadata`, `list`, `copy`, and `move_object`. The other methods have default implementations: streaming buffers through `read` and `write`, directories are derived from file paths, and URL and visibility methods return `Unsupported`. The factory receives a `DiskContext` with `name()`, `config()`, `container()`, and `app_config::<T>()`.
