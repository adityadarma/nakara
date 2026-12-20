// Compiled as a child module to retain access to crate-private details.
use super::*;

#[tokio::test]
async fn file_store_keeps_private_files_and_rejects_unsafe_keys() {
    let directory = std::env::temp_dir().join(format!(
        "nakara-session-files-{}-{}",
        std::process::id(),
        uuid::Uuid::new_v4().simple()
    ));
    let store = FileStore::new(&directory);
    super::super::test_support::exercise(&store).await;
    assert!(
        !directory.join("b".repeat(64)).exists(),
        "expired file deleted"
    );

    let key = "c".repeat(64);
    store.write(&key, "{}", now() + 60).await.unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(directory.join(&key))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(
            mode & 0o077,
            0,
            "session files must not be group/world readable"
        );
    }
    for key in ["../../etc/passwd", "short"] {
        assert!(store.read(key).await.is_err());
        assert!(store.write(key, "{}", now() + 60).await.is_err());
    }
    std::fs::remove_dir_all(directory).unwrap();
}

fn scratch() -> PathBuf {
    std::env::temp_dir().join(format!(
        "nakara-session-prune-{}",
        uuid::Uuid::new_v4().simple()
    ))
}

/// Sets a file's modification time `seconds` in the past.
fn backdate(path: &Path, seconds: u64) {
    let file = std::fs::File::options().write(true).open(path).unwrap();
    file.set_modified(std::time::SystemTime::now() - Duration::from_secs(seconds))
        .unwrap();
}

#[tokio::test]
async fn prune_removes_expired_and_orphaned_files_only() {
    let directory = scratch();
    let store = FileStore::new(&directory);
    assert_eq!(store.prune(now()).await.unwrap(), 0, "missing directory");
    super::super::test_support::exercise_prune(&store, PRUNE_BATCH + 5).await;

    let key = |c: char| c.to_string().repeat(64);
    let id = "1".repeat(32);
    // Corrupt session files and abandoned temporary files go.
    std::fs::write(directory.join(key('c')), "not a session").unwrap();
    let abandoned = directory.join(format!("{}.tmp-{id}", key('d')));
    std::fs::write(&abandoned, "1\n{}").unwrap();
    backdate(&abandoned, 700);
    // A write in progress, files the store did not write, and a
    // directory stay.
    let writing = directory.join(format!("{}.tmp-{id}", key('f')));
    std::fs::write(&writing, "1\n{}").unwrap();
    std::fs::write(directory.join(".gitignore"), "*").unwrap();
    std::fs::write(directory.join("z".repeat(64)), "1\n{}").unwrap();
    std::fs::create_dir(directory.join("nested")).unwrap();
    // A live session set aside by a prune that stopped half-way comes
    // back; an expired one is removed.
    let live = "{\"live\":true}".to_owned();
    let stranded = directory.join(format!("{}.gc-{id}", key('7')));
    std::fs::write(&stranded, format!("{}\n{live}", now() + 3_600)).unwrap();
    backdate(&stranded, 700);
    let expired = directory.join(format!("{}.gc-{id}", key('8')));
    std::fs::write(&expired, "1\n{}").unwrap();
    backdate(&expired, 700);

    assert_eq!(store.prune(now()).await.unwrap(), 2);
    assert!(!directory.join(key('c')).exists());
    assert!(!abandoned.exists() && !stranded.exists() && !expired.exists());
    assert_eq!(store.read(&key('7')).await.unwrap().unwrap().payload, live);
    assert!(writing.exists());
    assert!(directory.join(".gitignore").exists());
    assert!(directory.join("z".repeat(64)).exists());
    assert!(directory.join("nested").is_dir());
    std::fs::remove_dir_all(directory).unwrap();
}

#[tokio::test]
async fn file_store_without_fsync_round_trips_and_stays_private() {
    let directory = scratch();
    let store = FileStore::new(&directory).with_fsync(false);
    super::super::test_support::exercise(&store).await;
    let key = "d".repeat(64);
    store.write(&key, "{\"a\":1}", now() + 60).await.unwrap();
    assert_eq!(
        store.read(&key).await.unwrap().unwrap().payload,
        "{\"a\":1}"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(directory.join(&key))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o077, 0);
    }
    let _ = std::fs::remove_dir_all(directory);
}

/// The race `prune_session` guards against: a request renews the
/// session after the first expiry check. The renewed file survives.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn prune_keeps_a_session_renewed_during_the_check() {
    let directory = scratch();
    let store = FileStore::new(&directory);
    let key = "a".repeat(64);
    store.write(&key, "{}", now() - 10).await.unwrap();
    let path = directory.join(&key);
    // Renewed after `stale` but before the rename: the renamed file is
    // live, so it goes back.
    assert_eq!(stale(&path, now()).await.unwrap(), Some(true));
    store
        .write(&key, "{\"renewed\":1}", now() + 60)
        .await
        .unwrap();
    let aside = directory.join(format!("{key}.gc-{}", "2".repeat(32)));
    tokio::fs::rename(&path, &aside).await.unwrap();
    assert_eq!(stale(&aside, now()).await.unwrap(), Some(false));
    restore(&aside, &path).await.unwrap();
    // Renewed while set aside: the newer file wins over the restore.
    let aside = directory.join(format!("{key}.gc-{}", "3".repeat(32)));
    tokio::fs::rename(&path, &aside).await.unwrap();
    store
        .write(&key, "{\"newer\":1}", now() + 90)
        .await
        .unwrap();
    restore(&aside, &path).await.unwrap();
    assert_eq!(
        store.read(&key).await.unwrap().unwrap().payload,
        "{\"newer\":1}"
    );
    assert!(!aside.exists());
    // Many concurrent renewals and prunes: every session stays live.
    let keys: Vec<String> = (0..200).map(|index| format!("{index:064x}")).collect();
    for key in &keys {
        store.write(key, "{}", now() - 1).await.unwrap();
    }
    let renew = async {
        for key in &keys {
            store.write(key, "{}", now() + 60).await.unwrap();
        }
    };
    let (_, pruned) = tokio::join!(renew, store.prune(now() - 1));
    pruned.unwrap();
    // A session pruned before its renewal is written again by it; one
    // renewed before or during its prune is kept. Either way every
    // session is live now.
    for key in &keys {
        assert!(store.read(key).await.unwrap().is_some(), "{key} lost");
    }
    std::fs::remove_dir_all(directory).unwrap();
}
