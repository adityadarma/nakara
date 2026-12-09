// Compiled as a child module to retain access to crate-private details.
use std::sync::Arc;

use super::*;
use crate::test_support::{PatternReader, directory_contract, pattern};

fn scratch(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "nakara-storage-{name}-{}",
        uuid::Uuid::new_v4().simple()
    ))
}

#[tokio::test]
async fn every_local_operation_and_root_isolation() {
    let root = scratch("operations");
    let other_root = scratch("other");
    let disk = LocalStorage::new(&root);
    let other = LocalStorage::new(&other_root);

    assert!(!disk.exists("reports/a.txt").await.unwrap());
    disk.write(
        "reports/a.txt",
        b"first".to_vec(),
        WriteOptions::new().content_type("text/plain"),
    )
    .await
    .unwrap();
    assert_eq!(disk.read("reports/a.txt").await.unwrap(), b"first");
    let metadata = disk.metadata("reports/a.txt").await.unwrap();
    assert_eq!(
        (metadata.path.as_str(), metadata.size),
        ("reports/a.txt", 5)
    );
    assert_eq!(metadata.content_type.as_deref(), Some("text/plain"));

    disk.write("reports/b.txt", b"second".to_vec(), WriteOptions::new())
        .await
        .unwrap();
    disk.copy("reports/a.txt", "archive/a.txt").await.unwrap();
    disk.move_object("reports/b.txt", "archive/b.txt")
        .await
        .unwrap();
    assert!(!disk.exists("reports/b.txt").await.unwrap());
    assert_eq!(disk.read("archive/b.txt").await.unwrap(), b"second");
    assert_eq!(
        disk.list("")
            .await
            .unwrap()
            .into_iter()
            .map(|entry| entry.path)
            .collect::<Vec<_>>(),
        ["archive/a.txt", "archive/b.txt", "reports/a.txt"]
    );
    assert_eq!(disk.list("archive/").await.unwrap().len(), 2);
    assert!(disk.list("missing").await.unwrap().is_empty());

    other
        .write("reports/a.txt", b"other".to_vec(), WriteOptions::new())
        .await
        .unwrap();
    disk.delete("reports/a.txt").await.unwrap();
    disk.delete("reports/a.txt").await.unwrap();
    assert_eq!(other.read("reports/a.txt").await.unwrap(), b"other");
    assert_eq!(
        disk.read("reports/a.txt").await.unwrap_err().kind(),
        StorageErrorKind::NotFound
    );
    let _ = std::fs::remove_dir_all(root);
    let _ = std::fs::remove_dir_all(other_root);
}

#[tokio::test]
async fn rejects_traversal_and_symlink_escape() {
    let root = scratch("security");
    let outside = scratch("outside");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("secret"), "supersecret").unwrap();
    let disk = LocalStorage::new(&root);
    for path in ["../outside/secret", "/etc/passwd", "a/../../b", "a\\b"] {
        assert_eq!(
            disk.read(path).await.unwrap_err().kind(),
            StorageErrorKind::InvalidPath
        );
        assert_eq!(
            disk.write(path, vec![1], WriteOptions::new())
                .await
                .unwrap_err()
                .kind(),
            StorageErrorKind::InvalidPath
        );
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&outside, root.join("link")).unwrap();
        assert_eq!(
            disk.read("link/secret").await.unwrap_err().kind(),
            StorageErrorKind::InvalidPath
        );
        assert_eq!(
            disk.write("link/new", vec![1], WriteOptions::new())
                .await
                .unwrap_err()
                .kind(),
            StorageErrorKind::InvalidPath
        );
        assert!(
            disk.list("").await.unwrap().is_empty(),
            "list followed symlink"
        );
    }
    assert_eq!(
        std::fs::read_to_string(outside.join("secret")).unwrap(),
        "supersecret"
    );
    let _ = std::fs::remove_dir_all(root);
    let _ = std::fs::remove_dir_all(outside);
}

#[tokio::test]
async fn urls_visibility_and_write_options() {
    let root = scratch("urls");
    let plain = LocalStorage::new(&root);
    assert_eq!(
        plain.url("a.txt").await.unwrap_err().kind(),
        StorageErrorKind::Unsupported
    );
    assert_eq!(
        plain
            .temporary_url(
                "a.txt",
                std::time::Duration::from_secs(60),
                crate::TemporaryUrlOptions::new()
            )
            .await
            .unwrap_err()
            .kind(),
        StorageErrorKind::Unsupported
    );
    assert!(LocalStorage::new(&root).with_url("ftp://x").is_err());

    let disk = LocalStorage::from_config(
        &LocalDiskConfig::new()
            .root(root.to_string_lossy().into_owned())
            .url("https://app.test/storage/")
            .visibility(Visibility::Private),
    )
    .unwrap();
    assert_eq!(
        disk.url("reports/laporan akhir.pdf").await.unwrap(),
        "https://app.test/storage/reports/laporan%20akhir.pdf"
    );
    assert_eq!(
        disk.url("../x").await.unwrap_err().kind(),
        StorageErrorKind::InvalidPath
    );

    disk.write("private.pdf", vec![1], WriteOptions::new())
        .await
        .unwrap();
    disk.write(
        "public.pdf",
        vec![1],
        WriteOptions::new().visibility(Visibility::Public),
    )
    .await
    .unwrap();
    assert_eq!(
        disk.write(
            "bad.pdf",
            vec![1],
            WriteOptions::new().content_type("a\r\nb")
        )
        .await
        .unwrap_err()
        .kind(),
        StorageErrorKind::InvalidOptions
    );
    assert!(!disk.exists("bad.pdf").await.unwrap());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |name: &str| {
            std::fs::metadata(root.join(name))
                .unwrap()
                .permissions()
                .mode()
                & 0o777
        };
        assert_eq!(mode("private.pdf"), 0o600);
        assert_eq!(mode("public.pdf"), 0o644);
        assert_eq!(
            disk.visibility("private.pdf").await.unwrap(),
            Visibility::Private
        );
        disk.set_visibility("private.pdf", Visibility::Public)
            .await
            .unwrap();
        assert_eq!(mode("private.pdf"), 0o644);
        assert_eq!(
            disk.visibility("private.pdf").await.unwrap(),
            Visibility::Public
        );
    }
    assert_eq!(
        disk.visibility("missing.pdf").await.unwrap_err().kind(),
        StorageErrorKind::NotFound
    );
    assert_eq!(
        disk.metadata("public.pdf")
            .await
            .unwrap()
            .content_type
            .as_deref(),
        Some("application/pdf")
    );
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn directories_and_convenience_methods() {
    let root = scratch("directories");
    let disk = LocalStorage::new(&root);
    directory_contract(&disk).await;

    // Empty directories are real on local disks.
    disk.make_directory("empty").await.unwrap();
    assert_eq!(disk.directories("").await.unwrap(), ["empty"]);
    assert!(root.join("empty").is_dir());

    // Directory operations never follow symlinks out of the root.
    #[cfg(unix)]
    {
        let outside = scratch("directories-outside");
        std::fs::create_dir_all(outside.join("inner")).unwrap();
        std::fs::write(outside.join("inner/secret"), "keep").unwrap();
        std::os::unix::fs::symlink(&outside, root.join("link")).unwrap();
        for result in [
            disk.delete_directory("link").await,
            disk.make_directory("link/new").await,
        ] {
            assert_eq!(result.unwrap_err().kind(), StorageErrorKind::InvalidPath);
        }
        assert_eq!(
            disk.files("link").await.unwrap_err().kind(),
            StorageErrorKind::InvalidPath
        );
        assert_eq!(
            disk.directories("").await.unwrap(),
            ["empty"],
            "symlink skipped"
        );
        std::fs::create_dir_all(root.join("parent")).unwrap();
        std::os::unix::fs::symlink(&outside, root.join("parent/link")).unwrap();
        disk.delete_directory("parent").await.unwrap();
        assert_eq!(
            std::fs::read_to_string(outside.join("inner/secret")).unwrap(),
            "keep"
        );
        let _ = std::fs::remove_dir_all(outside);
    }

    // Overwrites keep a private file private unless asked otherwise.
    #[cfg(unix)]
    {
        disk.write(
            "secret.txt",
            b"1".to_vec(),
            WriteOptions::new().visibility(Visibility::Private),
        )
        .await
        .unwrap();
        disk.write("secret.txt", b"2".to_vec(), WriteOptions::new())
            .await
            .unwrap();
        disk.append("secret.txt", b"3".to_vec()).await.unwrap();
        assert_eq!(
            disk.visibility("secret.txt").await.unwrap(),
            Visibility::Private
        );
    }
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn streams_without_partial_objects() {
    use tokio::io::AsyncReadExt;
    let root = scratch("streams");
    let disk = LocalStorage::new(&root).with_visibility(Visibility::Private);
    let size = 3 * 1024 * 1024 + 17;
    disk.write_stream(
        "big/object.bin",
        Box::pin(PatternReader::new(size)),
        WriteOptions::new(),
    )
    .await
    .unwrap();
    let mut reader = disk.read_stream("big/object.bin").await.unwrap();
    let mut found = Vec::new();
    reader.read_to_end(&mut found).await.unwrap();
    assert_eq!(found, pattern(size));
    #[cfg(unix)]
    assert_eq!(
        disk.visibility("big/object.bin").await.unwrap(),
        Visibility::Private
    );

    disk.write("big/keep.bin", b"old".to_vec(), WriteOptions::new())
        .await
        .unwrap();
    let error = disk
        .write_stream(
            "big/keep.bin",
            Box::pin(PatternReader::failing(100_000)),
            WriteOptions::new(),
        )
        .await
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "storage write_stream: reading the source stream failed"
    );
    assert_eq!(disk.read("big/keep.bin").await.unwrap(), b"old");
    let leftovers = std::fs::read_dir(root.join("big"))
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(".nakara-tmp-")
        })
        .count();
    assert_eq!(leftovers, 0);
    assert_eq!(
        disk.read_stream("missing.bin").await.err().unwrap().kind(),
        StorageErrorKind::NotFound
    );
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn atomic_replacements_never_expose_partial_contents() {
    let root = scratch("atomic");
    let writer = Arc::new(LocalStorage::new(&root));
    let reader = Arc::new(LocalStorage::new(&root));
    let old = vec![b'a'; 32 * 1024];
    let new = vec![b'b'; 64 * 1024];
    writer
        .write("object.bin", old.clone(), WriteOptions::new())
        .await
        .unwrap();
    let write = {
        let writer = writer.clone();
        let old_write = old.clone();
        let new = new.clone();
        tokio::spawn(async move {
            for _ in 0..50 {
                writer
                    .write("object.bin", new.clone(), WriteOptions::new())
                    .await
                    .unwrap();
                writer
                    .write("object.bin", old_write.clone(), WriteOptions::new())
                    .await
                    .unwrap();
            }
        })
    };
    for _ in 0..200 {
        let found = reader.read("object.bin").await.unwrap();
        assert!(found == old || found == new, "partial object observed");
    }
    write.await.unwrap();
    let temporary: Vec<_> = std::fs::read_dir(&root)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(".nakara-tmp-")
        })
        .collect();
    assert!(temporary.is_empty());
    let _ = std::fs::remove_dir_all(root);
}
