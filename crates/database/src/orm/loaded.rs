use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A relation property on a model, empty until a `preload` fills it.
///
/// ```ignore
/// #[has_many(Post)]
/// #[serde(skip)]
/// pub posts: Loaded<Vec<Post>>,
/// ```
///
/// `get()` is `None` for a relation that was never loaded and `Some` (possibly
/// an empty list) after `preload`, so "not loaded" and "no rows" stay apart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Loaded<T>(Option<T>);

impl<T> Loaded<T> {
    pub fn new(value: T) -> Self {
        Self(Some(value))
    }

    pub fn is_loaded(&self) -> bool {
        self.0.is_some()
    }

    pub fn get(&self) -> Option<&T> {
        self.0.as_ref()
    }

    pub fn get_mut(&mut self) -> Option<&mut T> {
        self.0.as_mut()
    }

    pub fn take(&mut self) -> Option<T> {
        self.0.take()
    }

    pub fn into_inner(self) -> Option<T> {
        self.0
    }
}

impl<T> Default for Loaded<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<T> From<T> for Loaded<T> {
    fn from(value: T) -> Self {
        Self::new(value)
    }
}

impl<T: Serialize> Serialize for Loaded<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(serializer)
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Loaded<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Option::<T>::deserialize(deserializer).map(Self)
    }
}
