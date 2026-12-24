use std::{
    any::{Any, TypeId},
    collections::HashMap,
    fmt,
    marker::PhantomData,
};

use crate::{Decision, Denied, Policy, PolicyFuture};

type Rule<U> = Box<dyn Fn(&U, Option<&(dyn Any + Send + Sync)>) -> Decision + Send + Sync>;
type Before<U> = Box<dyn Fn(&U, &str) -> Option<Decision> + Send + Sync>;
type Resource<'a> = Option<(TypeId, &'a (dyn Any + Send + Sync))>;

/// An ability ready to store, made by `IntoAbility`.
pub struct Ability<U> {
    resource: Option<TypeId>,
    rule: Rule<U>,
}

/// Marks an ability that takes only the user.
pub struct NoResource;

/// Marks an ability that takes the user and a resource of type `R`.
pub struct OnResource<R>(PhantomData<fn() -> R>);

/// A closure `Fn(&U) -> D` or `Fn(&U, &R) -> D`, where `D` is a `bool` or a
/// `Decision`. `Gate::define` takes either. Annotate the parameter types of
/// the closure so the compiler can pick the form.
pub trait IntoAbility<U, Marker>: Send + Sync + 'static {
    fn into_ability(self) -> Ability<U>;
}

impl<U, D, F> IntoAbility<U, NoResource> for F
where
    F: Fn(&U) -> D + Send + Sync + 'static,
    D: Into<Decision>,
{
    fn into_ability(self) -> Ability<U> {
        Ability {
            resource: None,
            rule: Box::new(move |user, _| self(user).into()),
        }
    }
}

impl<U, R, D, F> IntoAbility<U, OnResource<R>> for F
where
    F: Fn(&U, &R) -> D + Send + Sync + 'static,
    R: Any + Send + Sync,
    D: Into<Decision>,
{
    fn into_ability(self) -> Ability<U> {
        Ability {
            resource: Some(TypeId::of::<R>()),
            rule: Box::new(move |user, resource| {
                match resource.and_then(|resource| resource.downcast_ref::<R>()) {
                    Some(resource) => self(user, resource).into(),
                    None => Decision::deny(),
                }
            }),
        }
    }
}

trait ErasedPolicy<U>: Send + Sync {
    fn check<'a>(
        &'a self,
        user: &'a U,
        action: &'a str,
        resource: &'a (dyn Any + Send + Sync),
    ) -> PolicyFuture<'a>;
}

struct PolicyEntry<P, R> {
    policy: P,
    resource: PhantomData<fn() -> R>,
}

impl<U, R, P> ErasedPolicy<U> for PolicyEntry<P, R>
where
    P: Policy<U, R>,
    R: Any + Send + Sync,
{
    fn check<'a>(
        &'a self,
        user: &'a U,
        action: &'a str,
        resource: &'a (dyn Any + Send + Sync),
    ) -> PolicyFuture<'a> {
        match resource.downcast_ref::<R>() {
            Some(resource) => self.policy.check(user, action, resource),
            None => Box::pin(std::future::ready(Decision::deny())),
        }
    }
}

/// The abilities, policies, and `before` hooks of an application, for users
/// of type `U`. Only authenticated users are checked: every method takes the
/// user, and there is no rule for a guest.
///
/// ```ignore
/// let gate = Gate::<User>::new()
///     .before(|user, _ability| user.is_admin.then(Decision::allow))
///     .define("view-dashboard", |user: &User| user.is_staff)
///     .define("edit-post", |user: &User, post: &Post| post.user_id == user.id)
///     .policy(CommentPolicy);
///
/// if gate.allows_for(&user, "edit-post", &post).await { /* ... */ }
/// gate.authorize(&user, "view-dashboard").await?;
/// ```
///
/// A check runs in this order, and the first answer wins:
///
/// 1. The `before` hooks, in the order added. A hook that returns `Some`
///    decides.
/// 2. The ability defined with `define` under that name for that resource
///    type.
/// 3. The policy registered for that resource type.
///
/// A check that nothing answers is denied and logged at `warn`, so a
/// misspelled ability never opens access.
pub struct Gate<U> {
    before: Vec<Before<U>>,
    abilities: HashMap<Option<TypeId>, HashMap<String, Rule<U>>>,
    policies: HashMap<TypeId, Box<dyn ErasedPolicy<U>>>,
}

impl<U> Default for Gate<U> {
    fn default() -> Self {
        Self {
            before: Vec::new(),
            abilities: HashMap::new(),
            policies: HashMap::new(),
        }
    }
}

impl<U> fmt::Debug for Gate<U> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Gate")
            .field("before", &self.before.len())
            .field(
                "abilities",
                &self.abilities.values().map(HashMap::len).sum::<usize>(),
            )
            .field("policies", &self.policies.len())
            .finish()
    }
}

impl<U: Send + Sync + 'static> Gate<U> {
    pub fn new() -> Self {
        Self::default()
    }

    /// Runs before every check, with the ability name. Return
    /// `Some(Decision::allow())` to allow everything, for example for a super
    /// admin, `Some(Decision::deny())` to refuse everything, or `None` to
    /// continue. Hooks run in the order added.
    pub fn before(
        mut self,
        hook: impl Fn(&U, &str) -> Option<Decision> + Send + Sync + 'static,
    ) -> Self {
        self.before.push(Box::new(hook));
        self
    }

    /// Defines ability `name`. The closure takes the user, or the user and a
    /// resource, and returns a `bool` or a `Decision`:
    ///
    /// ```ignore
    /// gate.define("view-dashboard", |user: &User| user.is_staff)
    ///     .define("edit-post", |user: &User, post: &Post| {
    ///         if post.user_id == user.id {
    ///             Decision::allow()
    ///         } else {
    ///             Decision::deny_with("You can only edit your own posts")
    ///         }
    ///     })
    /// ```
    ///
    /// The same name can be defined once without a resource and once per
    /// resource type. A later definition of the same name and type replaces
    /// the earlier one.
    pub fn define<M>(mut self, name: impl Into<String>, ability: impl IntoAbility<U, M>) -> Self {
        let ability = ability.into_ability();
        self.abilities
            .entry(ability.resource)
            .or_default()
            .insert(name.into(), ability.rule);
        self
    }

    /// Registers the policy for resources of type `R`. A later policy for the
    /// same type replaces the earlier one.
    pub fn policy<R, P>(mut self, policy: P) -> Self
    where
        R: Any + Send + Sync,
        P: Policy<U, R>,
    {
        self.policies.insert(
            TypeId::of::<R>(),
            Box::new(PolicyEntry {
                policy,
                resource: PhantomData,
            }),
        );
        self
    }

    /// The decision for an ability that takes no resource.
    pub async fn inspect(&self, user: &U, ability: &str) -> Decision {
        self.evaluate(user, ability, None).await
    }

    /// The decision for an ability on `resource`.
    pub async fn inspect_for<R: Any + Send + Sync>(
        &self,
        user: &U,
        ability: &str,
        resource: &R,
    ) -> Decision {
        let resource: &(dyn Any + Send + Sync) = resource;
        self.evaluate(user, ability, Some((TypeId::of::<R>(), resource)))
            .await
    }

    pub async fn allows(&self, user: &U, ability: &str) -> bool {
        self.inspect(user, ability).await.is_allowed()
    }

    pub async fn allows_for<R: Any + Send + Sync>(
        &self,
        user: &U,
        ability: &str,
        resource: &R,
    ) -> bool {
        self.inspect_for(user, ability, resource).await.is_allowed()
    }

    pub async fn denies(&self, user: &U, ability: &str) -> bool {
        self.inspect(user, ability).await.is_denied()
    }

    pub async fn denies_for<R: Any + Send + Sync>(
        &self,
        user: &U,
        ability: &str,
        resource: &R,
    ) -> bool {
        self.inspect_for(user, ability, resource).await.is_denied()
    }

    /// `Ok` when allowed, `Denied` with the message of the denial otherwise.
    pub async fn authorize(&self, user: &U, ability: &str) -> Result<(), Denied> {
        self.inspect(user, ability).await.into_result()
    }

    pub async fn authorize_for<R: Any + Send + Sync>(
        &self,
        user: &U,
        ability: &str,
        resource: &R,
    ) -> Result<(), Denied> {
        self.inspect_for(user, ability, resource)
            .await
            .into_result()
    }

    async fn evaluate(&self, user: &U, ability: &str, resource: Resource<'_>) -> Decision {
        for hook in &self.before {
            if let Some(decision) = hook(user, ability) {
                return decision;
            }
        }
        let type_id = resource.map(|(type_id, _)| type_id);
        if let Some(rule) = self
            .abilities
            .get(&type_id)
            .and_then(|rules| rules.get(ability))
        {
            return rule(user, resource.map(|(_, resource)| resource));
        }
        if let Some((type_id, resource)) = resource
            && let Some(policy) = self.policies.get(&type_id)
        {
            return policy.check(user, ability, resource).await;
        }
        tracing::warn!(
            target: "nakara.authorization",
            ability,
            with_resource = resource.is_some(),
            "no ability or policy answers this check; denied"
        );
        Decision::deny()
    }
}

#[cfg(test)]
#[path = "../tests/unit/gate.rs"]
mod tests;
