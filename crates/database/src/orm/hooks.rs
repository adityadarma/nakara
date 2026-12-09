use crate::DatabaseResult;

/// A point in a model's lifecycle, in the order Lucid runs them.
///
/// `save` on a new model runs `BeforeSave`, `BeforeCreate`, the insert,
/// `AfterCreate`, `AfterSave`. On a changed existing model it runs the
/// `Update` pair instead of `Create`. `delete` runs `BeforeDelete` and
/// `AfterDelete`. An existing model with nothing to write runs no hooks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hook {
    BeforeSave,
    AfterSave,
    BeforeCreate,
    AfterCreate,
    BeforeUpdate,
    AfterUpdate,
    BeforeDelete,
    AfterDelete,
}

/// Lifecycle callbacks of a model. Implement the ones you need and add
/// `#[model(hooks)]` to the struct so `#[derive(Model)]` calls them. A hook
/// that returns `Err` aborts the operation; for `Before*` hooks nothing is
/// written yet.
///
/// ```ignore
/// #[derive(Model)]
/// #[model(table = "users", hooks)]
/// struct User { /* ... */ }
///
/// impl ModelHooks for User {
///     async fn before_save(&mut self) -> DatabaseResult<()> {
///         self.email = self.email.trim().to_lowercase();
///         Ok(())
///     }
/// }
/// ```
#[allow(async_fn_in_trait)]
pub trait ModelHooks: Sized {
    async fn before_save(&mut self) -> DatabaseResult<()> {
        Ok(())
    }

    async fn after_save(&mut self) -> DatabaseResult<()> {
        Ok(())
    }

    async fn before_create(&mut self) -> DatabaseResult<()> {
        Ok(())
    }

    async fn after_create(&mut self) -> DatabaseResult<()> {
        Ok(())
    }

    async fn before_update(&mut self) -> DatabaseResult<()> {
        Ok(())
    }

    async fn after_update(&mut self) -> DatabaseResult<()> {
        Ok(())
    }

    async fn before_delete(&mut self) -> DatabaseResult<()> {
        Ok(())
    }

    async fn after_delete(&mut self) -> DatabaseResult<()> {
        Ok(())
    }
}
