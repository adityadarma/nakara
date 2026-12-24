use std::sync::RwLock;

use nakara_hash::Hash;

use crate::{DatabaseError, DatabaseResult};

static DEFAULT_HASH: RwLock<Option<Hash>> = RwLock::new(None);

/// Registers the hasher `#[column(hashed)]` fields use on save.
/// `DatabaseProvider` calls this at startup with the container's `Hash`.
pub fn set_default_hash(hash: Hash) {
    *DEFAULT_HASH
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(hash);
}

fn default_hash() -> DatabaseResult<Hash> {
    DEFAULT_HASH
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone()
        .ok_or_else(|| {
            DatabaseError::Configuration(
                "no default hasher for a `hashed` column; enable a `hash-*` driver or call set_default_hash"
                    .into(),
            )
        })
}

pub(crate) async fn hash_value(value: &mut String) -> DatabaseResult<()> {
    if Hash::is_hashed(value) {
        return Ok(());
    }
    let hash = default_hash()?;
    *value = hash
        .make(value.clone())
        .await
        .map_err(|error| DatabaseError::Configuration(error.to_string()))?;
    Ok(())
}

pub(crate) fn is_plain(value: &str) -> bool {
    !Hash::is_hashed(value)
}
