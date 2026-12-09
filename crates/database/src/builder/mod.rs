//! Fluent, parameterized SQL builder backed by SeaQuery and executed by SQLx.
//!
//! Chainable methods are defined once, as default methods of two traits:
//! [`Conditions`] (`where_*`) and [`QueryChain`] (projection, joins, order,
//! limits). Import them to chain on any builder.

mod conditions;
mod dialect;
mod executor;
mod identifier;
mod mutation;
mod select;
mod selector;

pub use conditions::{Comparison, Cond, ConditionBuilder, Conditions, Subquery, WhereClause};
pub use executor::{DynExecutor, ErasedExecutor, Executor};
pub use identifier::Identifier;
pub use mutation::{
    DeleteBuilder, InsertBuilder, MutationResult, OnConflict, TransactionDeleteBuilder,
    TransactionInsertBuilder, TransactionUpdateBuilder, UpdateBuilder,
};
pub use select::{Aggregate, Join, Order, QueryBuilder, QueryChain, QueryResult, QueryValue};
pub use selector::{FromQueryResult, Selector};
