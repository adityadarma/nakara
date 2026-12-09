use std::{sync::Arc, time::Duration, time::SystemTime};

use aws_credential_types::Credentials;
use aws_sdk_s3::{
    Client,
    error::ProvideErrorMetadata,
    presigning::PresigningConfig,
    primitives::ByteStream,
    types::{
        ChecksumAlgorithm, CompletedMultipartUpload, CompletedPart, Delete, ObjectCannedAcl,
        ObjectIdentifier, Permission,
    },
};
use tokio::{io::AsyncReadExt, sync::OnceCell};

use crate::{
    DiskContext, S3DiskConfig, Storage, StorageDiskConfig, StorageError, StorageErrorKind,
    StorageFuture, StorageMetadata, StorageReader, TemporaryUploadUrl, TemporaryUrlOptions,
    Visibility, WriteOptions, options, path,
};

const MAX_PARTS: i32 = 10_000;

const ALL_USERS: &str = "http://acs.amazonaws.com/groups/global/AllUsers";

/// S3-compatible disk. Client initialization is lazy; explicit typed
/// credentials are used when configured, otherwise the standard AWS
/// provider chain (environment/profile/instance role) is used.
///
/// Visibility uses canned ACLs (`public-read`/`private`). An ACL is sent
/// only when a visibility is configured or requested, so buckets with
/// Object Ownership "bucket owner enforced" (ACLs disabled) keep working;
/// on those buckets `set_visibility` reports `Unsupported`.
pub struct S3Storage {
    bucket: String,
    prefix: String,
    region: Option<String>,
    endpoint: Option<String>,
    path_style: bool,
    credentials: Option<(String, String, Option<String>)>,
    url: Option<String>,
    visibility: Option<Visibility>,
    client: OnceCell<Client>,
    page_size: i32,
    part_size: usize,
}

impl S3Storage {
    pub fn new(config: &S3DiskConfig) -> Result<Self, String> {
        Ok(Self {
            bucket: config.bucket_name()?.to_owned(),
            prefix: config.key_prefix()?,
            region: config.region_name()?.map(str::to_owned),
            endpoint: config.endpoint_url()?.map(str::to_owned),
            path_style: config.path_style()?,
            credentials: config
                .explicit_credentials()?
                .map(|(access, secret, token)| {
                    (
                        access.to_owned(),
                        secret.to_owned(),
                        token.map(str::to_owned),
                    )
                }),
            url: config.base_url()?.map(str::to_owned),
            visibility: config.default_visibility()?,
            client: OnceCell::new(),
            page_size: 1_000,
            part_size: usize::try_from(config.part_size()?)
                .map_err(|_| "multipart_part_size does not fit this platform")?,
        })
    }

    pub fn factory(context: &DiskContext<'_>) -> Result<Arc<dyn Storage>, String> {
        let StorageDiskConfig::S3(config) = context.config() else {
            return Err("expected an S3 disk config".into());
        };
        Ok(Arc::new(Self::new(config.as_ref())?))
    }

    async fn client(&self) -> &Client {
        self.client
            .get_or_init(|| async {
                let mut loader = aws_config::defaults(aws_config::BehaviorVersion::latest());
                if let Some(region) = &self.region {
                    loader = loader.region(aws_sdk_s3::config::Region::new(region.clone()));
                }
                if let Some((access, secret, token)) = &self.credentials {
                    loader = loader.credentials_provider(Credentials::new(
                        access,
                        secret,
                        token.clone(),
                        None,
                        "nakara-storage",
                    ));
                }
                let shared = loader.load().await;
                let mut builder =
                    aws_sdk_s3::config::Builder::from(&shared).force_path_style(self.path_style);
                if let Some(endpoint) = &self.endpoint {
                    builder = builder.endpoint_url(endpoint);
                }
                Client::from_conf(builder.build())
            })
            .await
    }

    fn key(&self, object: &str) -> String {
        format!("{}{object}", self.prefix)
    }

    fn relative(&self, key: &str) -> Option<String> {
        key.strip_prefix(&self.prefix).map(str::to_owned)
    }

    async fn head(&self, object: &str) -> Result<StorageMetadata, StorageError> {
        let output = self
            .client()
            .await
            .head_object()
            .bucket(&self.bucket)
            .key(self.key(object))
            .send()
            .await
            .map_err(|error| {
                if error
                    .as_service_error()
                    .is_some_and(|error| error.is_not_found())
                {
                    StorageError::not_found("metadata")
                } else {
                    StorageError::backend("metadata")
                }
            })?;
        Ok(StorageMetadata {
            path: object.to_owned(),
            size: u64::try_from(output.content_length().unwrap_or(0)).unwrap_or(0),
            modified: output
                .last_modified()
                .and_then(|value| SystemTime::try_from(*value).ok()),
            etag: output.e_tag().map(str::to_owned),
            content_type: output.content_type().map(str::to_owned),
            cache_control: output.cache_control().map(str::to_owned),
            content_disposition: output.content_disposition().map(str::to_owned),
            metadata: output
                .metadata()
                .map(|values| {
                    values
                        .iter()
                        .map(|(key, value)| (key.to_ascii_lowercase(), value.clone()))
                        .collect()
                })
                .unwrap_or_default(),
        })
    }

    fn visibility_for(&self, options: &WriteOptions) -> Option<ObjectCannedAcl> {
        options.visibility.or(self.visibility).map(canned_acl)
    }

    /// Public URL without signing. Configured `url` wins; otherwise the
    /// endpoint (path or virtual-hosted style) or the regional AWS host.
    async fn public_url(&self, object: &str) -> Result<String, StorageError> {
        let key = self.key(object);
        if let Some(base) = &self.url {
            return Ok(path::join_url(base, &key));
        }
        let encoded = path::encode_url_path(&key);
        if let Some(endpoint) = &self.endpoint {
            let endpoint = endpoint.trim_end_matches('/');
            if self.path_style {
                return Ok(format!("{endpoint}/{}/{encoded}", self.bucket));
            }
            let (scheme, rest) = endpoint
                .split_once("://")
                .ok_or_else(|| StorageError::backend("url"))?;
            return Ok(format!("{scheme}://{}.{rest}/{encoded}", self.bucket));
        }
        let region = match &self.region {
            Some(region) => region.clone(),
            None => self
                .client()
                .await
                .config()
                .region()
                .map(|region| region.to_string())
                .ok_or_else(|| {
                    StorageError::unsupported("url", "configure a region or `url` for this disk")
                })?,
        };
        // Dotted bucket names do not match the wildcard TLS certificate.
        Ok(if self.bucket.contains('.') {
            format!(
                "https://s3.{region}.amazonaws.com/{}/{encoded}",
                self.bucket
            )
        } else {
            format!(
                "https://{}.s3.{region}.amazonaws.com/{encoded}",
                self.bucket
            )
        })
    }

    /// Key prefix for a directory (`""` = disk root).
    fn directory_key(&self, directory: &str) -> String {
        if directory.is_empty() {
            self.prefix.clone()
        } else {
            format!("{}{directory}/", self.prefix)
        }
    }

    /// One directory level: (files, directories) relative to the disk.
    async fn level(
        &self,
        directory: &str,
        operation: &'static str,
    ) -> Result<(Vec<String>, Vec<String>), StorageError> {
        let search = self.directory_key(directory);
        let mut files = Vec::new();
        let mut directories = Vec::new();
        let mut token: Option<String> = None;
        loop {
            let output = self
                .client()
                .await
                .list_objects_v2()
                .bucket(&self.bucket)
                .prefix(&search)
                .delimiter("/")
                .max_keys(self.page_size)
                .set_continuation_token(token)
                .send()
                .await
                .map_err(|_| StorageError::backend(operation))?;
            files.extend(
                output
                    .contents()
                    .iter()
                    .filter_map(|object| object.key().and_then(|key| self.relative(key)))
                    .filter(|key| !key.is_empty() && !key.ends_with('/')),
            );
            directories.extend(
                output
                    .common_prefixes()
                    .iter()
                    .filter_map(|common| common.prefix().and_then(|key| self.relative(key)))
                    .map(|key| key.trim_end_matches('/').to_owned())
                    .filter(|key| !key.is_empty()),
            );
            if output.is_truncated() != Some(true) {
                break;
            }
            token = output.next_continuation_token().map(str::to_owned);
            if token.is_none() {
                break;
            }
        }
        files.sort();
        directories.sort();
        Ok((files, directories))
    }

    /// Every key under `directory`, including `dir/` markers, relative to
    /// the disk.
    async fn keys_under(
        &self,
        directory: &str,
        operation: &'static str,
    ) -> Result<Vec<String>, StorageError> {
        let search = self.directory_key(directory);
        let mut keys = Vec::new();
        let mut token: Option<String> = None;
        loop {
            let output = self
                .client()
                .await
                .list_objects_v2()
                .bucket(&self.bucket)
                .prefix(&search)
                .max_keys(self.page_size)
                .set_continuation_token(token)
                .send()
                .await
                .map_err(|_| StorageError::backend(operation))?;
            keys.extend(
                output
                    .contents()
                    .iter()
                    .filter_map(|object| object.key().and_then(|key| self.relative(key)))
                    .filter(|key| !key.is_empty()),
            );
            if output.is_truncated() != Some(true) {
                break;
            }
            token = output.next_continuation_token().map(str::to_owned);
            if token.is_none() {
                break;
            }
        }
        Ok(keys)
    }

    /// `DeleteObjects` in batches of 1000 relative keys.
    async fn delete_keys(
        &self,
        keys: Vec<String>,
        operation: &'static str,
    ) -> Result<(), StorageError> {
        for batch in keys.chunks(1_000) {
            let objects = batch
                .iter()
                .map(|key| ObjectIdentifier::builder().key(self.key(key)).build())
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| StorageError::backend(operation))?;
            let delete = Delete::builder()
                .set_objects(Some(objects))
                .quiet(true)
                .build()
                .map_err(|_| StorageError::backend(operation))?;
            let output = self
                .client()
                .await
                .delete_objects()
                .bucket(&self.bucket)
                .delete(delete)
                .send()
                .await
                .map_err(|_| StorageError::backend(operation))?;
            if !output.errors().is_empty() {
                return Err(StorageError::backend(operation));
            }
        }
        Ok(())
    }

    /// Uploads parts after `CreateMultipartUpload`; the caller aborts on
    /// error so no unfinished upload keeps billing storage.
    async fn upload_parts(
        &self,
        key: &str,
        upload_id: &str,
        first: Vec<u8>,
        contents: &mut StorageReader,
    ) -> Result<(), StorageError> {
        const OPERATION: &str = "write_stream";
        let client = self.client().await;
        let mut parts = Vec::new();
        let mut chunk = first;
        let mut number = 1;
        loop {
            let output = client
                .upload_part()
                .bucket(&self.bucket)
                .key(key)
                .upload_id(upload_id)
                .part_number(number)
                .checksum_algorithm(ChecksumAlgorithm::Crc32)
                .body(ByteStream::from(chunk))
                .send()
                .await
                .map_err(|_| StorageError::backend(OPERATION))?;
            parts.push(
                CompletedPart::builder()
                    .part_number(number)
                    .set_e_tag(output.e_tag().map(str::to_owned))
                    .set_checksum_crc32(output.checksum_crc32().map(str::to_owned))
                    .build(),
            );
            chunk = fill(contents, self.part_size).await?;
            if chunk.is_empty() {
                break;
            }
            number += 1;
            if number > MAX_PARTS {
                return Err(StorageError::new(
                    OPERATION,
                    StorageErrorKind::InvalidOptions,
                    "object needs more than 10000 parts; raise multipart_part_size",
                ));
            }
        }
        client
            .complete_multipart_upload()
            .bucket(&self.bucket)
            .key(key)
            .upload_id(upload_id)
            .multipart_upload(
                CompletedMultipartUpload::builder()
                    .set_parts(Some(parts))
                    .build(),
            )
            .send()
            .await
            .map(|_| ())
            .map_err(|_| StorageError::backend(OPERATION))
    }
}

/// Reads up to `size` bytes; shorter only at the end of the stream.
async fn fill(contents: &mut StorageReader, size: usize) -> Result<Vec<u8>, StorageError> {
    let mut chunk = Vec::with_capacity(size);
    AsyncReadExt::take(contents, size as u64)
        .read_to_end(&mut chunk)
        .await
        .map_err(|_| StorageError::source_failed("write_stream"))?;
    Ok(chunk)
}

fn canned_acl(visibility: Visibility) -> ObjectCannedAcl {
    match visibility {
        Visibility::Public => ObjectCannedAcl::PublicRead,
        Visibility::Private => ObjectCannedAcl::Private,
    }
}

fn content_type(object: &str, options: &WriteOptions) -> Option<String> {
    options
        .content_type
        .clone()
        .or_else(|| options::guess_content_type(object))
}

fn user_metadata(options: &WriteOptions) -> Option<std::collections::HashMap<String, String>> {
    (!options.metadata.is_empty()).then(|| options.metadata.clone().into_iter().collect())
}

fn acl_error<E: ProvideErrorMetadata>(operation: &'static str, error: &E) -> StorageError {
    match error.code() {
        Some("AccessControlListNotSupported") => StorageError::unsupported(
            operation,
            "this bucket has ACLs disabled; manage public access with a bucket policy",
        ),
        Some("NoSuchKey" | "NotFound") => StorageError::not_found(operation),
        _ => StorageError::backend(operation),
    }
}

fn presigning(
    operation: &'static str,
    expires: Duration,
) -> Result<PresigningConfig, StorageError> {
    PresigningConfig::expires_in(options::expiry(operation, expires)?)
        .map_err(|_| StorageError::backend(operation))
}

impl Storage for S3Storage {
    fn read<'a>(&'a self, object: &'a str) -> StorageFuture<'a, Vec<u8>> {
        Box::pin(async move {
            let object = path::object_path(object)?;
            let output = self
                .client()
                .await
                .get_object()
                .bucket(&self.bucket)
                .key(self.key(&object))
                .send()
                .await
                .map_err(|error| {
                    if error
                        .as_service_error()
                        .is_some_and(|error| error.is_no_such_key())
                    {
                        StorageError::not_found("read")
                    } else {
                        StorageError::backend("read")
                    }
                })?;
            output
                .body
                .collect()
                .await
                .map(|body| body.into_bytes().to_vec())
                .map_err(|_| StorageError::backend("read"))
        })
    }

    fn write<'a>(
        &'a self,
        object: &'a str,
        contents: Vec<u8>,
        options: WriteOptions,
    ) -> StorageFuture<'a, ()> {
        Box::pin(async move {
            let object = path::object_path(object)?;
            options.validate("write")?;
            self.client()
                .await
                .put_object()
                .bucket(&self.bucket)
                .key(self.key(&object))
                .body(ByteStream::from(contents))
                .set_content_type(content_type(&object, &options))
                .set_cache_control(options.cache_control.clone())
                .set_content_disposition(options.content_disposition.clone())
                .set_metadata(user_metadata(&options))
                .set_acl(self.visibility_for(&options))
                .send()
                .await
                .map(|_| ())
                .map_err(|error| acl_error("write", &error))
        })
    }

    fn read_stream<'a>(&'a self, object: &'a str) -> StorageFuture<'a, StorageReader> {
        Box::pin(async move {
            let object = path::object_path(object)?;
            let output = self
                .client()
                .await
                .get_object()
                .bucket(&self.bucket)
                .key(self.key(&object))
                .send()
                .await
                .map_err(|error| {
                    if error
                        .as_service_error()
                        .is_some_and(|error| error.is_no_such_key())
                    {
                        StorageError::not_found("read_stream")
                    } else {
                        StorageError::backend("read_stream")
                    }
                })?;
            Ok(Box::pin(output.body.into_async_read()) as StorageReader)
        })
    }

    fn write_stream<'a>(
        &'a self,
        object: &'a str,
        contents: StorageReader,
        options: WriteOptions,
    ) -> StorageFuture<'a, ()> {
        Box::pin(async move {
            const OPERATION: &str = "write_stream";
            let object = path::object_path(object)?;
            options.validate(OPERATION)?;
            let mut contents = contents;
            let first = fill(&mut contents, self.part_size).await?;
            if first.len() < self.part_size {
                // Fits in one part: a single PutObject is cheaper.
                return self.write(&object, first, options).await;
            }
            let key = self.key(&object);
            let client = self.client().await;
            let created = client
                .create_multipart_upload()
                .bucket(&self.bucket)
                .key(&key)
                .checksum_algorithm(ChecksumAlgorithm::Crc32)
                .set_content_type(content_type(&object, &options))
                .set_cache_control(options.cache_control.clone())
                .set_content_disposition(options.content_disposition.clone())
                .set_metadata(user_metadata(&options))
                .set_acl(self.visibility_for(&options))
                .send()
                .await
                .map_err(|error| acl_error(OPERATION, &error))?;
            let upload_id = created
                .upload_id()
                .ok_or_else(|| StorageError::backend(OPERATION))?
                .to_owned();
            let result = self
                .upload_parts(&key, &upload_id, first, &mut contents)
                .await;
            if result.is_err() {
                let _ = client
                    .abort_multipart_upload()
                    .bucket(&self.bucket)
                    .key(&key)
                    .upload_id(&upload_id)
                    .send()
                    .await;
            }
            result
        })
    }

    fn delete<'a>(&'a self, object: &'a str) -> StorageFuture<'a, ()> {
        Box::pin(async move {
            let object = path::object_path(object)?;
            self.client()
                .await
                .delete_object()
                .bucket(&self.bucket)
                .key(self.key(&object))
                .send()
                .await
                .map(|_| ())
                .map_err(|_| StorageError::backend("delete"))
        })
    }

    fn exists<'a>(&'a self, object: &'a str) -> StorageFuture<'a, bool> {
        Box::pin(async move {
            let object = path::object_path(object)?;
            match self.head(&object).await {
                Ok(_) => Ok(true),
                Err(error) if error.kind() == StorageErrorKind::NotFound => Ok(false),
                Err(error) => Err(error),
            }
        })
    }

    fn metadata<'a>(&'a self, object: &'a str) -> StorageFuture<'a, StorageMetadata> {
        Box::pin(async move {
            let object = path::object_path(object)?;
            self.head(&object).await
        })
    }

    fn list<'a>(&'a self, requested: &'a str) -> StorageFuture<'a, Vec<StorageMetadata>> {
        Box::pin(async move {
            let requested = path::prefix(requested)?;
            let mut files = Vec::new();
            if !requested.is_empty() {
                match self.head(&requested).await {
                    Ok(metadata) => files.push(metadata),
                    Err(error) if error.kind() == StorageErrorKind::NotFound => {}
                    Err(error) => return Err(error),
                }
            }
            let search = if requested.is_empty() {
                self.prefix.clone()
            } else {
                format!("{}{requested}/", self.prefix)
            };
            let mut token: Option<String> = None;
            loop {
                let output = self
                    .client()
                    .await
                    .list_objects_v2()
                    .bucket(&self.bucket)
                    .prefix(&search)
                    .max_keys(self.page_size)
                    .set_continuation_token(token)
                    .send()
                    .await
                    .map_err(|_| StorageError::backend("list"))?;
                for object in output.contents() {
                    let Some(key) = object.key().and_then(|key| self.relative(key)) else {
                        continue;
                    };
                    if key.is_empty() || key.ends_with('/') || key == requested {
                        continue;
                    }
                    files.push(StorageMetadata {
                        path: key,
                        size: u64::try_from(object.size().unwrap_or(0)).unwrap_or(0),
                        modified: object
                            .last_modified()
                            .and_then(|value| SystemTime::try_from(*value).ok()),
                        etag: object.e_tag().map(str::to_owned),
                        ..StorageMetadata::default()
                    });
                }
                if output.is_truncated() != Some(true) {
                    break;
                }
                token = output.next_continuation_token().map(str::to_owned);
                if token.is_none() {
                    break;
                }
            }
            files.sort_by(|left, right| left.path.cmp(&right.path));
            files.dedup_by(|left, right| left.path == right.path);
            Ok(files)
        })
    }

    fn copy<'a>(&'a self, from: &'a str, to: &'a str) -> StorageFuture<'a, ()> {
        Box::pin(async move {
            let from = path::object_path(from)?;
            let to = path::object_path(to)?;
            let source = format!("{}/{}", self.bucket, urlencoding::encode(&self.key(&from)));
            self.client()
                .await
                .copy_object()
                .bucket(&self.bucket)
                .key(self.key(&to))
                .copy_source(source)
                .set_acl(self.visibility.map(canned_acl))
                .send()
                .await
                .map(|_| ())
                .map_err(|error| acl_error("copy", &error))
        })
    }

    fn move_object<'a>(&'a self, from: &'a str, to: &'a str) -> StorageFuture<'a, ()> {
        Box::pin(async move {
            let from = path::object_path(from)?;
            let to = path::object_path(to)?;
            if from == to {
                return self.head(&from).await.map(|_| ());
            }
            self.copy(&from, &to).await?;
            self.delete(&from).await
        })
    }

    fn files<'a>(&'a self, directory: &'a str) -> StorageFuture<'a, Vec<String>> {
        Box::pin(async move {
            let directory = path::prefix(directory)?;
            Ok(self.level(&directory, "files").await?.0)
        })
    }

    fn directories<'a>(&'a self, directory: &'a str) -> StorageFuture<'a, Vec<String>> {
        Box::pin(async move {
            let directory = path::prefix(directory)?;
            Ok(self.level(&directory, "directories").await?.1)
        })
    }

    fn all_directories<'a>(&'a self, directory: &'a str) -> StorageFuture<'a, Vec<String>> {
        Box::pin(async move {
            let directory = path::prefix(directory)?;
            let keys = self.keys_under(&directory, "all_directories").await?;
            // A `dir/` marker counts as a directory even when empty.
            let paths: Vec<String> = keys
                .into_iter()
                .map(|key| match key.strip_suffix('/') {
                    Some(marker) => format!("{marker}/."),
                    None => key,
                })
                .collect();
            Ok(path::ancestors_under(
                &directory,
                paths.iter().map(String::as_str),
            ))
        })
    }

    fn make_directory<'a>(&'a self, directory: &'a str) -> StorageFuture<'a, ()> {
        Box::pin(async move {
            let directory = path::directory("make_directory", directory)?;
            self.client()
                .await
                .put_object()
                .bucket(&self.bucket)
                .key(self.directory_key(&directory))
                .body(ByteStream::from(Vec::new()))
                .set_acl(self.visibility.map(canned_acl))
                .send()
                .await
                .map(|_| ())
                .map_err(|error| acl_error("make_directory", &error))
        })
    }

    fn delete_directory<'a>(&'a self, directory: &'a str) -> StorageFuture<'a, ()> {
        Box::pin(async move {
            let directory = path::directory("delete_directory", directory)?;
            let keys = self.keys_under(&directory, "delete_directory").await?;
            self.delete_keys(keys, "delete_directory").await
        })
    }

    fn delete_many<'a>(&'a self, paths: &'a [&'a str]) -> StorageFuture<'a, ()> {
        Box::pin(async move {
            let keys = paths
                .iter()
                .map(|value| path::object_path(value))
                .collect::<Result<Vec<_>, _>>()?;
            self.delete_keys(keys, "delete_many").await
        })
    }

    fn url<'a>(&'a self, object: &'a str) -> StorageFuture<'a, String> {
        Box::pin(async move {
            let object = path::object_path(object)?;
            self.public_url(&object).await
        })
    }

    fn temporary_url<'a>(
        &'a self,
        object: &'a str,
        expires: Duration,
        options: TemporaryUrlOptions,
    ) -> StorageFuture<'a, String> {
        Box::pin(async move {
            let object = path::object_path(object)?;
            options.validate("temporary_url")?;
            let config = presigning("temporary_url", expires)?;
            self.client()
                .await
                .get_object()
                .bucket(&self.bucket)
                .key(self.key(&object))
                .set_response_content_type(options.response_content_type)
                .set_response_content_disposition(options.response_content_disposition)
                .presigned(config)
                .await
                .map(|request| request.uri().to_owned())
                .map_err(|_| StorageError::backend("temporary_url"))
        })
    }

    fn temporary_upload_url<'a>(
        &'a self,
        object: &'a str,
        expires: Duration,
        options: WriteOptions,
    ) -> StorageFuture<'a, TemporaryUploadUrl> {
        Box::pin(async move {
            let object = path::object_path(object)?;
            options.validate("temporary_upload_url")?;
            let config = presigning("temporary_upload_url", expires)?;
            let request = self
                .client()
                .await
                .put_object()
                .bucket(&self.bucket)
                .key(self.key(&object))
                .set_content_type(content_type(&object, &options))
                .set_cache_control(options.cache_control.clone())
                .set_content_disposition(options.content_disposition.clone())
                .set_metadata(user_metadata(&options))
                .set_acl(self.visibility_for(&options))
                .presigned(config)
                .await
                .map_err(|_| StorageError::backend("temporary_upload_url"))?;
            Ok(TemporaryUploadUrl {
                url: request.uri().to_owned(),
                method: request.method().to_owned(),
                headers: request
                    .headers()
                    .map(|(name, value)| (name.to_owned(), value.to_owned()))
                    .collect(),
            })
        })
    }

    fn visibility<'a>(&'a self, object: &'a str) -> StorageFuture<'a, Visibility> {
        Box::pin(async move {
            let object = path::object_path(object)?;
            let output = self
                .client()
                .await
                .get_object_acl()
                .bucket(&self.bucket)
                .key(self.key(&object))
                .send()
                .await
                .map_err(|error| acl_error("visibility", &error))?;
            let public = output.grants().iter().any(|grant| {
                grant
                    .grantee()
                    .and_then(|grantee| grantee.uri())
                    .is_some_and(|uri| uri == ALL_USERS)
                    && matches!(
                        grant.permission(),
                        Some(Permission::Read | Permission::FullControl)
                    )
            });
            Ok(if public {
                Visibility::Public
            } else {
                Visibility::Private
            })
        })
    }

    fn set_visibility<'a>(
        &'a self,
        object: &'a str,
        visibility: Visibility,
    ) -> StorageFuture<'a, ()> {
        Box::pin(async move {
            let object = path::object_path(object)?;
            self.client()
                .await
                .put_object_acl()
                .bucket(&self.bucket)
                .key(self.key(&object))
                .acl(canned_acl(visibility))
                .send()
                .await
                .map(|_| ())
                .map_err(|error| acl_error("set_visibility", &error))
        })
    }
}

#[cfg(test)]
#[path = "../../tests/unit/driver/s3.rs"]
mod tests;
