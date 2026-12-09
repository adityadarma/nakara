use crate::builder::QueryValue;

/// The column values a model had when it was loaded or last saved.
///
/// Add one `#[column(original)] original: Original` field (with
/// `#[serde(skip)]` if the model is serialized) to get dirty tracking, like
/// Lucid's `$dirty`: `save` then updates only the columns that changed, and
/// skips the query when nothing did. Without the field, `save` writes every
/// column.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Original(Vec<(&'static str, QueryValue)>);

impl Original {
    pub fn new(values: Vec<(&'static str, QueryValue)>) -> Self {
        Self(values)
    }

    pub fn get(&self, column: &str) -> Option<&QueryValue> {
        self.0
            .iter()
            .find(|(name, _)| *name == column)
            .map(|(_, value)| value)
    }

    /// True for a model that was never loaded or saved.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}
