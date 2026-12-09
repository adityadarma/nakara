//! Typed ORM layer built on the SQL builder.
//!
//! Models own row hydration, metadata, and persistence. Relations are declared
//! with derive field attributes and loaded with `preload`, in one batched query each;
//! they never create implicit lazy loads.

mod column;
mod convert;
mod hooks;
mod loaded;
mod model;
mod original;
mod query;
mod relations;

pub use column::ColumnTrait;
pub use convert::FromQueryValue;
pub use hooks::{Hook, ModelHooks};
pub use loaded::Loaded;
pub use model::{Create, Model, Page, PageRequest, Update};
pub use original::Original;
pub use query::{Cursor, JoinedQuery, ModelQuery, Paginator};
pub use relations::{
    BelongsTo, HasMany, HasManyCount, HasManyThrough, HasOne, ManyToMany, ManyToManyCount, Preload,
    PreloadExt, PreloadFuture,
};
