use proc_macro::TokenStream;
use quote::format_ident;
use quote::quote;
use syn::{Attribute, Data, DeriveInput, Fields, Ident, LitStr, Path, parse_macro_input};

/// Creates a derive-generated `Create` input without fields managed by the ORM.
/// The model must keep the default input names, so it cannot use
/// `#[model(inputs = "prefixed")]`.
///
/// ```ignore
/// let user = nakara::database::create!(User {
///     email: "ada@example.test".into(),
/// }).exec_on(&db).await?;
/// ```
#[proc_macro]
pub fn create(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as CreateMacroInput);
    let mut create_path = input.model.clone();
    let Some(segment) = create_path.segments.last_mut() else {
        return syn::Error::new_spanned(input.model, "expected a model type path")
            .into_compile_error()
            .into();
    };
    segment.ident = format_ident!("Create");
    let model = input.model;
    let fields = input.fields;
    quote! { #model::create(#create_path { #fields }) }.into()
}

struct CreateMacroInput {
    model: Path,
    fields: proc_macro2::TokenStream,
}

impl syn::parse::Parse for CreateMacroInput {
    fn parse(input: syn::parse::ParseStream<'_>) -> syn::Result<Self> {
        let model = input.parse()?;
        let content;
        syn::braced!(content in input);
        let fields: proc_macro2::TokenStream = content.parse()?;
        Ok(Self { model, fields })
    }
}

/// Derives `Model` for a struct with named fields.
///
/// Struct attributes: `#[model(table = "users")]` (required),
/// `#[model(primary_key = "id")]` (default `id`),
/// `#[model(primary_key_type = "numeric" | "uuid" | "ulid")]`, and
/// `#[model(hooks)]`, which routes lifecycle events to the model's own
/// `ModelHooks` implementation.
///
/// The derive also generates the `Create` and `Update` inputs used by
/// `Model::create` and `Model::update`, so keep one model per module (the
/// usual `users::Model`, `users::Create`). A module that holds several models
/// adds `#[model(inputs = "prefixed")]` to each, which names them `UserCreate`
/// and `UserUpdate` instead.
///
/// Field attributes, all inside `#[column(...)]`:
/// - `name = "column_name"`: database column name when it differs from the
///   field name.
/// - `primary`: marks the primary key field (instead of `primary_key = ..`).
/// - `required`: documents and verifies that the column uses a non-`Option`
///   Rust type.
/// - `optional`: documents and verifies that the column uses `Option<T>` and
///   may contain SQL `NULL`.
/// - `auto_create`: set to the current time when the row is first saved.
/// - `auto_update`: set to the current time on every save.
/// - `hashed`: a `String` or `Option<String>` password column. Plain text is
///   hashed with the default `Hash` on save; an encoded hash is kept. Needs the
///   `hash` feature.
/// - `original`: an `Original` snapshot field. It enables dirty tracking:
///   `save` updates only changed columns. It is not a column.
/// - `soft_delete`: an `Option<DateTime<Utc>>`, `Option<NaiveDateTime>`, or
///   `Option<i64>` (Unix epoch seconds) column. Queries skip rows where it is
///   set, and `delete` sets it instead of removing the row.
/// - `relation`: a relation property such as `Loaded<Vec<Post>>`. It is not a
///   column. It starts empty and is filled by `preload`.
///
/// Relations are declared on their loaded property and generate their preload
/// method automatically:
///
/// ```ignore
/// #[belongs_to(order::Model)]
/// pub order: Loaded<Option<order::Model>>,
///
/// #[has_many(payment::Model)]
/// pub payments: Loaded<Vec<payment::Model>>,
/// ```
///
/// `belongs_to` defaults to `<property>_id` and target `id`; `has_many` and `has_one`
/// default to the singular owner table name plus `_id` and local
/// `id`. Set `foreign_key = "..."` and `local_key = "..."` (or `owner_key`
/// for `belongs_to`) to override them.
///
/// `many_to_many` requires its junction table because no naming convention is
/// reliable across applications. Its junction keys default to singular owner
/// and target model names plus `_id`:
///
/// ```ignore
/// #[many_to_many(Role, junction = "user_roles")]
/// pub roles: Loaded<Vec<Role>>,
/// ```
#[proc_macro_derive(
    Model,
    attributes(
        model,
        column,
        belongs_to,
        has_one,
        has_many,
        many_to_many,
        many_through
    )
)]
pub fn derive_model(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match expand_model(input) {
        Ok(output) => output.into(),
        Err(error) => error.into_compile_error().into(),
    }
}

/// Derives `FromQueryResult`: reads each field from the result column of the
/// same name (or `#[column(name = "name")]`), so a query with a custom
/// projection, join, or aggregate can fill a plain struct.
///
/// ```ignore
/// #[derive(FromQueryResult)]
/// struct StatusCount { status: String, #[column(name = "total")] count: i64 }
/// ```
#[proc_macro_derive(FromQueryResult, attributes(column))]
pub fn derive_from_query_result(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    match expand_from_query_result(input) {
        Ok(output) => output.into(),
        Err(error) => error.into_compile_error().into(),
    }
}

fn expand_from_query_result(input: DeriveInput) -> syn::Result<proc_macro2::TokenStream> {
    let name = input.ident;
    let fields = match input.data {
        Data::Struct(data) => match data.fields {
            Fields::Named(fields) => fields.named,
            _ => {
                return Err(syn::Error::new_spanned(
                    name,
                    "FromQueryResult requires named struct fields",
                ));
            }
        },
        _ => {
            return Err(syn::Error::new_spanned(
                name,
                "FromQueryResult can only be derived for structs",
            ));
        }
    };
    let mut reads = Vec::new();
    for field in &fields {
        let ident = field.ident.clone().expect("named field");
        let attributes = field_attributes(&field.attrs)?;
        if attributes.primary
            || attributes.auto_create
            || attributes.auto_update
            || attributes.relation
            || attributes.original
            || attributes.soft_delete
            || attributes.hashed
        {
            return Err(syn::Error::new_spanned(
                &ident,
                "FromQueryResult fields only accept `column = \"..\"`",
            ));
        }
        let column = attributes.column.unwrap_or_else(|| ident.to_string());
        let read = match option_inner(&field.ty) {
            Some(inner) if special_type(inner).is_some() => {
                let value = hydrate(inner, &column);
                quote! {
                    if row.is_null(#column)? { ::core::option::Option::None } else {
                        ::core::option::Option::Some(#value)
                    }
                }
            }
            _ => hydrate(&field.ty, &column),
        };
        reads.push(quote! { #ident: #read, });
    }
    Ok(quote! {
        impl ::nakara::database::FromQueryResult for #name {
            fn from_query_result(
                row: &::nakara::database::QueryResult,
            ) -> ::nakara::database::DatabaseResult<Self> {
                Ok(Self { #(#reads)* })
            }
        }
    })
}

#[derive(Default)]
struct TableAttributes {
    table: Option<String>,
    primary_key: Option<String>,
    primary_key_type: Option<String>,
    hooks: bool,
    prefixed_inputs: bool,
}

#[derive(Default)]
struct FieldAttributes {
    column: Option<String>,
    primary: bool,
    auto_create: bool,
    auto_update: bool,
    relation: bool,
    original: bool,
    soft_delete: bool,
    hashed: bool,
    primary_type: Option<String>,
    required: bool,
    optional: bool,
}

struct Column {
    ident: Ident,
    name: String,
    ty: syn::Type,
    attributes: FieldAttributes,
}

#[derive(Clone, Copy)]
enum RelationKind {
    BelongsTo,
    HasMany,
    HasOne,
    ManyToMany,
    HasManyThrough,
}

struct Relation {
    ident: Ident,
    target: Path,
    kind: RelationKind,
    foreign_key: String,
    local_key: String,
    junction: Option<String>,
    related_key: Option<String>,
    related_local_key: Option<String>,
    through: Option<Path>,
    through_foreign_key: Option<String>,
    through_local_key: Option<String>,
}

fn expand_model(input: DeriveInput) -> syn::Result<proc_macro2::TokenStream> {
    let name = input.ident;
    let visibility = input.vis;
    let table_attributes = table_attributes(&input.attrs)?;
    let table = table_attributes.table.ok_or_else(|| {
        syn::Error::new_spanned(&name, "Model requires #[model(table = \"table_name\")]")
    })?;
    let fields = match input.data {
        Data::Struct(data) => match data.fields {
            Fields::Named(fields) => fields.named,
            _ => {
                return Err(syn::Error::new_spanned(
                    name,
                    "Model requires named struct fields",
                ));
            }
        },
        _ => {
            return Err(syn::Error::new_spanned(
                name,
                "Model can only be derived for structs",
            ));
        }
    };

    let mut columns = Vec::new();
    let declared_fields: Vec<Ident> = fields
        .iter()
        .filter_map(|field| field.ident.clone())
        .collect();
    let mut relations = Vec::new();
    let mut legacy_relations = Vec::new();
    let mut originals = Vec::new();
    for field in &fields {
        let ident = field.ident.clone().expect("named field");
        let attributes = field_attributes(&field.attrs)?;
        let relation = relation_attribute(&field.attrs, &ident, &table)?;
        if attributes.required && attributes.optional {
            return Err(syn::Error::new_spanned(
                &ident,
                "a field cannot be both `required` and `optional`",
            ));
        }
        let is_optional = option_inner(&field.ty).is_some();
        if attributes.hashed {
            if attributes.primary
                || attributes.auto_create
                || attributes.auto_update
                || attributes.soft_delete
                || attributes.relation
                || attributes.original
                || relation.is_some()
            {
                return Err(syn::Error::new_spanned(
                    &ident,
                    "a `hashed` field is a plain password column and takes only `name`, `required`, or `optional`",
                ));
            }
            let inner = option_inner(&field.ty).unwrap_or(&field.ty);
            if last_segment(inner).as_deref() != Some("String") {
                return Err(syn::Error::new_spanned(
                    &field.ty,
                    "a `hashed` field must be `String` or `Option<String>`",
                ));
            }
        }
        if attributes.required && is_optional {
            return Err(syn::Error::new_spanned(
                &field.ty,
                "a `required` field must not use Option<T>",
            ));
        }
        if attributes.optional && !is_optional {
            return Err(syn::Error::new_spanned(
                &field.ty,
                "an `optional` field must use Option<T>",
            ));
        }
        if attributes.original {
            if attributes.relation
                || attributes.column.is_some()
                || attributes.primary
                || attributes.auto_create
                || attributes.auto_update
            {
                return Err(syn::Error::new_spanned(
                    &ident,
                    "an `original` field is not a column and takes no other model attributes",
                ));
            }
            originals.push(ident);
        } else if let Some(relation) = relation {
            if attributes.column.is_some()
                || attributes.primary
                || attributes.auto_create
                || attributes.auto_update
            {
                return Err(syn::Error::new_spanned(
                    &ident,
                    "a `relation` field is not a column and takes no other model attributes",
                ));
            }
            relations.push(relation);
        } else if attributes.relation {
            legacy_relations.push(ident);
        } else {
            let column = attributes
                .column
                .clone()
                .unwrap_or_else(|| ident.to_string());
            columns.push(Column {
                ident,
                name: column,
                ty: field.ty.clone(),
                attributes,
            });
        }
    }

    for relation in &relations {
        validate_relation(relation, &fields, &declared_fields)?;
    }

    if originals.len() > 1 {
        return Err(syn::Error::new_spanned(
            &name,
            "only one field can be marked `original`",
        ));
    }
    let primary_fields = columns
        .iter()
        .filter(|column| column.attributes.primary)
        .collect::<Vec<_>>();
    if primary_fields.len() > 1 {
        return Err(syn::Error::new_spanned(
            &name,
            "only one field can be marked `primary`",
        ));
    }
    let primary_key = match (primary_fields.first(), &table_attributes.primary_key) {
        (Some(_), Some(_)) => {
            return Err(syn::Error::new_spanned(
                &name,
                "use either a `primary` field or `primary_key = ..`, not both",
            ));
        }
        (Some(field), None) => field.name.clone(),
        (None, Some(key)) => key.clone(),
        (None, None) => "id".to_owned(),
    };
    let primary_field = columns.iter().find(|column| column.name == primary_key);
    let primary_key_type = primary_field
        .and_then(|field| field.attributes.primary_type.as_deref())
        .or(table_attributes.primary_key_type.as_deref())
        .unwrap_or("numeric");
    let primary_key_generation = match primary_key_type {
        "numeric" => quote! {},
        "uuid" => {
            let field = primary_field.ok_or_else(|| {
                syn::Error::new_spanned(
                    &name,
                    "primary_key_type = \"uuid\" requires a primary key field",
                )
            })?;
            if last_segment(&field.ty).as_deref() != Some("Uuid") {
                return Err(syn::Error::new_spanned(
                    &field.ty,
                    "primary_key_type = \"uuid\" requires a uuid::Uuid primary key field",
                ));
            }
            let ident = &field.ident;
            quote! {
                if self.#ident.is_nil() {
                    self.#ident = ::nakara::database::__private::new_uuid();
                }
            }
        }
        "ulid" => {
            let field = primary_field.ok_or_else(|| {
                syn::Error::new_spanned(
                    &name,
                    "primary_key_type = \"ulid\" requires a primary key field",
                )
            })?;
            if last_segment(&field.ty).as_deref() != Some("Ulid") {
                return Err(syn::Error::new_spanned(
                    &field.ty,
                    "primary_key_type = \"ulid\" requires an ulid::Ulid primary key field",
                ));
            }
            let ident = &field.ident;
            quote! {
                if self.#ident == ::ulid::Ulid::nil() {
                    self.#ident = ::nakara::database::__private::new_ulid();
                }
            }
        }
        _ => {
            return Err(syn::Error::new_spanned(
                &name,
                "primary_key_type must be \"numeric\", \"uuid\", or \"ulid\"",
            ));
        }
    };

    let soft_delete = columns
        .iter()
        .filter(|column| column.attributes.soft_delete)
        .collect::<Vec<_>>();
    if soft_delete.len() > 1 {
        return Err(syn::Error::new_spanned(
            &name,
            "only one field can be marked `soft_delete`",
        ));
    }
    let soft_delete_const = match soft_delete.first() {
        Some(column) => {
            let name = &column.name;
            quote! { ::core::option::Option::Some(#name) }
        }
        None => quote! { ::core::option::Option::None },
    };
    let soft_delete_methods = soft_delete.first().map(|column| {
        let ident = &column.ident;
        quote! {
            fn mark_deleted(&mut self) {
                self.#ident = ::nakara::database::__private::AutoNow::auto_now();
            }

            fn mark_restored(&mut self) {
                self.#ident = ::core::default::Default::default();
            }
        }
    });
    let column_enum = format_ident!("{}Column", name);
    let variants = columns
        .iter()
        .map(|column| format_ident!("{}", pascal_case(&column.ident.to_string())))
        .collect::<Vec<_>>();
    let variant_names = columns
        .iter()
        .map(|column| &column.name)
        .collect::<Vec<_>>();
    let column_names = columns.iter().map(|column| &column.name);
    let hydrations = columns.iter().map(|column| {
        let ident = &column.ident;
        let name = &column.name;
        let hydration = match option_inner(&column.ty) {
            // `Option<T>` of a type that needs a conversion: NULL is `None`.
            Some(inner) if special_type(inner).is_some() => {
                let value = hydrate(inner, name);
                quote! {
                    if row.is_null(#name)? { ::core::option::Option::None } else {
                        ::core::option::Option::Some(#value)
                    }
                }
            }
            _ => hydrate(&column.ty, name),
        };
        quote! { #ident: #hydration, }
    });
    let relation_defaults = relations
        .iter()
        .map(|relation| &relation.ident)
        .chain(legacy_relations.iter())
        .chain(originals.iter())
        .map(|ident| quote! { #ident: ::core::default::Default::default(), })
        .collect::<Vec<_>>();
    let relation_methods = relations.iter().map(|relation| {
        let property = &relation.ident;
        let target = &relation.target;
        let foreign_key = &relation.foreign_key;
        let local_key = &relation.local_key;
        let foreign_ident = Ident::new(foreign_key, property.span());
        let local_ident = Ident::new(local_key, property.span());
        match relation.kind {
            RelationKind::BelongsTo => quote! {
                pub fn #property() -> ::nakara::database::BelongsTo<Self, #target> {
                    ::nakara::database::BelongsTo::new(
                        #local_key,
                        |model: &Self| model.#foreign_ident.clone(),
                        |related: &#target| related.#local_ident.clone(),
                        |model, related| model.#property = related.into(),
                    )
                }
            },
            RelationKind::HasMany => quote! {
                pub fn #property() -> ::nakara::database::HasMany<Self, #target> {
                    ::nakara::database::HasMany::new(
                        #foreign_key,
                        |model: &Self| model.#local_ident.clone(),
                        |related: &#target| related.#foreign_ident.clone(),
                        |model, related| model.#property = related.into(),
                    )
                }
            },
            RelationKind::HasOne => quote! {
                pub fn #property() -> ::nakara::database::HasOne<Self, #target> {
                    ::nakara::database::HasOne::new(
                        #foreign_key,
                        |model: &Self| model.#local_ident.clone(),
                        |related: &#target| related.#foreign_ident.clone(),
                        |model, related| model.#property = related.into(),
                    )
                }
            },
            RelationKind::ManyToMany => {
                let junction = relation.junction.as_ref().expect("validated junction");
                let related_key = relation.related_key.as_ref().expect("derived related key");
                let related_local_key = relation
                    .related_local_key
                    .as_ref()
                    .expect("derived related local key");
                let related_local_ident = Ident::new(related_local_key, property.span());
                quote! {
                    pub fn #property() -> ::nakara::database::ManyToMany<Self, #target> {
                        ::nakara::database::ManyToMany::new(
                            #junction,
                            #foreign_key,
                            #related_key,
                            |model: &Self| model.#local_ident.clone(),
                            |related: &#target| related.#related_local_ident.clone(),
                            |model, related| model.#property = related.into(),
                        )
                    }
                }
            }
            RelationKind::HasManyThrough => {
                let through = relation.through.as_ref().expect("validated through model");
                let through_foreign_key = relation
                    .through_foreign_key
                    .as_ref()
                    .expect("derived through foreign key");
                let through_local_key = relation
                    .through_local_key
                    .as_ref()
                    .expect("derived through local key");
                let through_foreign_ident = Ident::new(through_foreign_key, property.span());
                let through_local_ident = Ident::new(through_local_key, property.span());
                quote! {
                    pub fn #property() -> ::nakara::database::HasManyThrough<Self, #through, #target> {
                        ::nakara::database::HasManyThrough::new(
                            #through_foreign_key,
                            #foreign_key,
                            |model: &Self| model.#local_ident.clone(),
                            |through: &#through| through.#through_foreign_ident.clone(),
                            |through: &#through| through.#through_local_ident.clone(),
                            |related: &#target| related.#foreign_ident.clone(),
                            |model, related| model.#property = related.into(),
                        )
                    }
                }
            }
        }
    });
    let hashed_columns = columns
        .iter()
        .filter(|column| column.attributes.hashed)
        .collect::<Vec<_>>();
    let hash_methods = (!hashed_columns.is_empty()).then(|| {
        let hashes = hashed_columns.iter().map(|column| {
            let ident = &column.ident;
            if option_inner(&column.ty).is_some() {
                quote! { ::nakara::database::__private::hash_in_place_option(&mut self.#ident).await?; }
            } else {
                quote! { ::nakara::database::__private::hash_in_place(&mut self.#ident).await?; }
            }
        });
        let checks = hashed_columns.iter().map(|column| {
            let ident = &column.ident;
            let name = &column.name;
            if option_inner(&column.ty).is_some() {
                quote! {
                    if ::nakara::database::__private::is_plain_option(&self.#ident) {
                        plain.push(#name);
                    }
                }
            } else {
                quote! {
                    if ::nakara::database::__private::is_plain(&self.#ident) {
                        plain.push(#name);
                    }
                }
            }
        });
        quote! {
            async fn hash_columns(&mut self) -> ::nakara::database::DatabaseResult<()> {
                #(#hashes)*
                ::core::result::Result::Ok(())
            }

            fn unhashed_columns(&self) -> ::std::vec::Vec<&'static str> {
                let mut plain = ::std::vec::Vec::new();
                #(#checks)*
                plain
            }
        }
    });
    let snapshot_methods = originals.first().map(|ident| {
        quote! {
            fn original(&self) -> ::core::option::Option<&::nakara::database::Original> {
                ::core::option::Option::Some(&self.#ident)
            }

            fn set_original(&mut self, original: ::nakara::database::Original) {
                self.#ident = original;
            }
        }
    });
    let snapshot_on_load = originals.first().map(|_| {
        quote! {
            let snapshot = ::nakara::database::Original::new(
                ::nakara::database::Model::column_values(&model),
            );
            ::nakara::database::Model::set_original(&mut model, snapshot);
        }
    });
    let values = columns.iter().map(|column| {
        let ident = &column.ident;
        let name = &column.name;
        quote! { (#name, ::nakara::database::QueryValue::from(self.#ident.clone())) }
    });
    let primary_value = match primary_field {
        Some(column) => {
            let ident = &column.ident;
            quote! { ::nakara::database::QueryValue::from(self.#ident.clone()) }
        }
        None => quote! { ::nakara::database::QueryValue::Null },
    };
    let touch_always = columns
        .iter()
        .filter(|column| column.attributes.auto_update)
        .map(|column| {
            let ident = &column.ident;
            quote! { self.#ident = ::nakara::database::__private::AutoNow::auto_now(); }
        });
    let touch_creating = columns
        .iter()
        .filter(|column| column.attributes.auto_create)
        .map(|column| {
            let ident = &column.ident;
            quote! { self.#ident = ::nakara::database::__private::AutoNow::auto_now(); }
        });
    let set_columns = columns.iter().map(|column| {
        let ident = &column.ident;
        let name = &column.name;
        quote! {
            #name => {
                self.#ident = ::nakara::database::FromQueryValue::from_query_value(value)?;
                ::core::result::Result::Ok(())
            }
        }
    });
    let run_hook = table_attributes.hooks.then(|| {
        quote! {
            async fn run_hook(
                &mut self,
                hook: ::nakara::database::Hook,
            ) -> ::nakara::database::DatabaseResult<()> {
                use ::nakara::database::{Hook, ModelHooks};
                match hook {
                    Hook::BeforeSave => ModelHooks::before_save(self).await,
                    Hook::AfterSave => ModelHooks::after_save(self).await,
                    Hook::BeforeCreate => ModelHooks::before_create(self).await,
                    Hook::AfterCreate => ModelHooks::after_create(self).await,
                    Hook::BeforeUpdate => ModelHooks::before_update(self).await,
                    Hook::AfterUpdate => ModelHooks::after_update(self).await,
                    Hook::BeforeDelete => ModelHooks::before_delete(self).await,
                    Hook::AfterDelete => ModelHooks::after_delete(self).await,
                }
            }
        }
    });
    let refreshes = columns.iter().map(|column| {
        let ident = &column.ident;
        quote! { self.#ident = fresh.#ident; }
    });
    // One model per module is the convention, so the inputs are `Create` and
    // `Update`. A module that holds several models opts into collision-free
    // `<Model>Create` and `<Model>Update` names.
    let create_name = if table_attributes.prefixed_inputs {
        format_ident!("{}Create", name)
    } else {
        format_ident!("Create")
    };
    let update_name = if table_attributes.prefixed_inputs {
        format_ident!("{}Update", name)
    } else {
        format_ident!("Update")
    };
    let create_fields = columns
        .iter()
        .filter(|column| {
            column.name != primary_key
                && !column.attributes.auto_create
                && !column.attributes.auto_update
                && !column.attributes.soft_delete
        })
        .map(|column| {
            let ident = &column.ident;
            let ty = &column.ty;
            quote! { pub #ident: #ty, }
        });
    let create_assignments = columns.iter().map(|column| {
        let ident = &column.ident;
        if column.name == primary_key
            || column.attributes.auto_create
            || column.attributes.auto_update
            || column.attributes.soft_delete
        {
            quote! { #ident: ::core::default::Default::default(), }
        } else {
            quote! { #ident: input.#ident, }
        }
    });
    let update_fields = columns
        .iter()
        .filter(|column| {
            column.name != primary_key
                && !column.attributes.auto_create
                && !column.attributes.auto_update
                && !column.attributes.soft_delete
        })
        .map(|column| {
            let ident = &column.ident;
            let ty = &column.ty;
            quote! { pub #ident: ::core::option::Option<#ty>, }
        });
    let update_assignments = columns
        .iter()
        .filter(|column| {
            column.name != primary_key
                && !column.attributes.auto_create
                && !column.attributes.auto_update
                && !column.attributes.soft_delete
        })
        .map(|column| {
            let ident = &column.ident;
            quote! {
                if let ::core::option::Option::Some(value) = input.#ident {
                    model.#ident = value;
                }
            }
        });

    Ok(quote! {
        /// Input for creating [`#name`]. Fields managed by the ORM, such as
        /// primary keys and automatic timestamps, are deliberately omitted.
        #visibility struct #create_name {
            #(#create_fields)*
        }

        /// Partial input for updating [`#name`]. `None` leaves a field
        /// unchanged; primary keys and ORM-managed timestamps are omitted.
        #[derive(::core::default::Default)]
        #visibility struct #update_name {
            #(#update_fields)*
        }

        impl #name {
            #(#relation_methods)*

            /// Starts an insert using input that excludes ORM-managed fields.
            pub fn create(input: #create_name) -> ::nakara::database::Create<Self> {
                ::nakara::database::Create::new(Self {
                    #(#create_assignments)*
                    #(#relation_defaults)*
                })
            }

            /// Starts an update from partial input. Call `.exec_on(&db)` to
            /// persist the changed fields and refresh automatic timestamps.
            pub fn update(mut model: Self, input: #update_name) -> ::nakara::database::Update<Self> {
                #(#update_assignments)*
                ::nakara::database::Update::new(model)
            }
        }

        /// Typed columns for filters: `Column::Name.eq("x")`.
        #[derive(Clone, Copy, Debug)]
        #visibility enum #column_enum {
            #(#variants),*
        }

        impl ::core::convert::AsRef<str> for #column_enum {
            fn as_ref(&self) -> &str {
                match self {
                    #(Self::#variants => #variant_names,)*
                }
            }
        }

        impl ::nakara::database::ColumnTrait for #column_enum {}

        impl ::nakara::database::Model for #name {
            const TABLE: &'static str = #table;
            const PRIMARY_KEY: &'static str = #primary_key;
            const COLUMNS: &'static [&'static str] = &[#(#column_names),*];
            const SOFT_DELETE: ::core::option::Option<&'static str> = #soft_delete_const;

            #soft_delete_methods

            #hash_methods

            fn from_row(
                row: ::nakara::database::QueryResult,
            ) -> ::nakara::database::DatabaseResult<Self> {
                #[allow(unused_mut)]
                let mut model = Self {
                    #(#hydrations)*
                    #(#relation_defaults)*
                };
                #snapshot_on_load
                Ok(model)
            }

            #snapshot_methods

            fn set_column(
                &mut self,
                column: &str,
                value: ::nakara::database::QueryValue,
            ) -> ::nakara::database::DatabaseResult<()> {
                match column {
                    #(#set_columns)*
                    _ => ::core::result::Result::Err(
                        ::nakara::database::DatabaseError::Configuration(
                            ::std::format!("unknown column `{column}` on `{}`", Self::TABLE),
                        ),
                    ),
                }
            }

            #run_hook

            fn primary_value(&self) -> ::nakara::database::QueryValue {
                #primary_value
            }

            fn column_values(
                &self,
            ) -> ::std::vec::Vec<(&'static str, ::nakara::database::QueryValue)> {
                ::std::vec![#(#values),*]
            }

            fn touch(&mut self, creating: bool) {
                if creating {
                    #primary_key_generation
                    #(#touch_creating)*
                }
                #(#touch_always)*
            }

            fn refresh_from(&mut self, fresh: Self) {
                #(#refreshes)*
            }
        }
    })
}

fn option_inner(ty: &syn::Type) -> Option<&syn::Type> {
    let syn::Type::Path(path) = ty else {
        return None;
    };
    let segment = path.path.segments.last()?;
    if segment.ident != "Option" {
        return None;
    }
    let syn::PathArguments::AngleBracketed(arguments) = &segment.arguments else {
        return None;
    };
    match arguments.args.first()? {
        syn::GenericArgument::Type(inner) => Some(inner),
        _ => None,
    }
}

/// Types hydrated through a dedicated `QueryResult` accessor.
fn special_type(ty: &syn::Type) -> Option<&'static str> {
    match last_segment(ty).as_deref() {
        Some("bool") => Some("bool"),
        Some("Uuid") => Some("Uuid"),
        Some("Ulid") => Some("Ulid"),
        Some("Value") => Some("Value"),
        Some("DateTime") => Some("DateTime"),
        Some("NaiveDateTime") => Some("NaiveDateTime"),
        _ => None,
    }
}

fn hydrate(ty: &syn::Type, name: &str) -> proc_macro2::TokenStream {
    match special_type(ty) {
        Some("bool") => quote! { row.try_get_bool(#name)? },
        Some("Uuid") => quote! { row.try_get_uuid(#name)? },
        Some("Ulid") => quote! { row.try_get_ulid(#name)? },
        Some("Value") => quote! { row.try_get_json(#name)? },
        Some("DateTime") => quote! { row.try_get_datetime_utc(#name)? },
        Some("NaiveDateTime") => quote! { row.try_get_naive_datetime(#name)? },
        _ => quote! { row.try_get(#name)? },
    }
}

fn last_segment(ty: &syn::Type) -> Option<String> {
    match ty {
        syn::Type::Path(path) => path
            .path
            .segments
            .last()
            .map(|segment| segment.ident.to_string()),
        _ => None,
    }
}

fn table_attributes(attributes: &[Attribute]) -> syn::Result<TableAttributes> {
    let mut found = TableAttributes::default();
    for attribute in attributes {
        if !attribute.path().is_ident("model") {
            continue;
        }
        attribute.parse_nested_meta(|meta| {
            if meta.path.is_ident("table") {
                found.table = Some(meta.value()?.parse::<LitStr>()?.value());
            } else if meta.path.is_ident("primary_key") {
                found.primary_key = Some(meta.value()?.parse::<LitStr>()?.value());
            } else if meta.path.is_ident("primary_key_type") {
                found.primary_key_type = Some(meta.value()?.parse::<LitStr>()?.value());
            } else if meta.path.is_ident("hooks") {
                found.hooks = true;
            } else if meta.path.is_ident("inputs") {
                let style = meta.value()?.parse::<LitStr>()?.value();
                if style != "prefixed" {
                    return Err(meta.error("inputs must be \"prefixed\""));
                }
                found.prefixed_inputs = true;
            } else if meta.path.is_ident("relation") {
                return Err(meta.error(
                    "relations are not declared in the macro; define a function on the model \
                     returning HasMany, HasOne, BelongsTo, or ManyToMany, and add a \
                     `#[column(relation)]` field to hold the loaded rows",
                ));
            } else {
                return Err(meta.error(
                    "unknown model attribute; expected `table`, `primary_key`, `primary_key_type`, `hooks`, or `inputs = \"prefixed\"`",
                ));
            }
            Ok(())
        })?;
    }
    Ok(found)
}

fn field_attributes(attributes: &[Attribute]) -> syn::Result<FieldAttributes> {
    let mut found = FieldAttributes::default();
    for attribute in attributes {
        if !attribute.path().is_ident("column") {
            continue;
        }
        attribute.parse_nested_meta(|meta| {
            if meta.path.is_ident("name") {
                found.column = Some(meta.value()?.parse::<LitStr>()?.value());
            } else if meta.path.is_ident("primary") {
                found.primary = true;
            } else if meta.path.is_ident("type") {
                found.primary_type = Some(meta.value()?.parse::<LitStr>()?.value());
            } else if meta.path.is_ident("required") {
                found.required = true;
            } else if meta.path.is_ident("optional") {
                found.optional = true;
            } else if meta.path.is_ident("auto_create") {
                found.auto_create = true;
            } else if meta.path.is_ident("auto_update") {
                found.auto_update = true;
            } else if meta.path.is_ident("relation") {
                found.relation = true;
            } else if meta.path.is_ident("original") {
                found.original = true;
            } else if meta.path.is_ident("soft_delete") {
                found.soft_delete = true;
            } else if meta.path.is_ident("hashed") {
                found.hashed = true;
            } else {
                return Err(meta.error(
                    "unknown column attribute; expected `name`, `primary`, `type`, `required`, \
                       `optional`, `auto_create`, `auto_update`, `soft_delete`, `relation`, `original`, or `hashed`",
                ));
            }
            Ok(())
        })?;
    }
    Ok(found)
}

fn relation_attribute(
    attributes: &[Attribute],
    property: &Ident,
    owner_table: &str,
) -> syn::Result<Option<Relation>> {
    let mut relation = None;
    for attribute in attributes {
        let kind = if attribute.path().is_ident("belongs_to") {
            RelationKind::BelongsTo
        } else if attribute.path().is_ident("has_many") {
            RelationKind::HasMany
        } else if attribute.path().is_ident("has_one") {
            RelationKind::HasOne
        } else if attribute.path().is_ident("many_to_many") {
            RelationKind::ManyToMany
        } else if attribute.path().is_ident("many_through") {
            RelationKind::HasManyThrough
        } else {
            continue;
        };
        if relation.is_some() {
            return Err(syn::Error::new_spanned(
                attribute,
                "a relation property may have only one relation attribute",
            ));
        }
        let arguments = attribute.parse_args::<RelationArguments>()?;
        let default_foreign = match kind {
            RelationKind::BelongsTo => format!("{}_id", property),
            RelationKind::HasMany | RelationKind::HasOne | RelationKind::ManyToMany => {
                format!("{}_id", singular(owner_table))
            }
            RelationKind::HasManyThrough => arguments
                .through
                .as_ref()
                .map(target_table_name)
                .map(|table| format!("{}_id", singular(&table)))
                .unwrap_or_default(),
        };
        if matches!(kind, RelationKind::ManyToMany) && arguments.junction.is_none() {
            return Err(syn::Error::new_spanned(
                attribute,
                "`many_to_many` requires `junction = \"table_name\"`",
            ));
        }
        if matches!(kind, RelationKind::HasManyThrough) && arguments.through.is_none() {
            return Err(syn::Error::new_spanned(
                attribute,
                "`many_through` requires `through = ModelPath`",
            ));
        }
        let target_table = arguments
            .target
            .segments
            .last()
            .map(|segment| snake_case(&segment.ident.to_string()))
            .unwrap_or_default();
        relation = Some(Relation {
            ident: property.clone(),
            target: arguments.target,
            kind,
            foreign_key: arguments.foreign_key.unwrap_or(default_foreign),
            local_key: arguments
                .local_key
                .or(arguments.owner_key)
                .unwrap_or_else(|| "id".into()),
            junction: arguments.junction,
            related_key: arguments.related_key.or_else(|| {
                matches!(kind, RelationKind::ManyToMany)
                    .then(|| format!("{}_id", singular(&target_table)))
            }),
            related_local_key: arguments
                .related_local_key
                .or_else(|| matches!(kind, RelationKind::ManyToMany).then(|| "id".into())),
            through: arguments.through,
            through_foreign_key: arguments.through_foreign_key.or_else(|| {
                matches!(kind, RelationKind::HasManyThrough)
                    .then(|| format!("{}_id", singular(owner_table)))
            }),
            through_local_key: arguments
                .through_local_key
                .or_else(|| matches!(kind, RelationKind::HasManyThrough).then(|| "id".into())),
        });
    }
    Ok(relation)
}

struct RelationArguments {
    target: Path,
    foreign_key: Option<String>,
    local_key: Option<String>,
    owner_key: Option<String>,
    junction: Option<String>,
    related_key: Option<String>,
    related_local_key: Option<String>,
    through: Option<Path>,
    through_foreign_key: Option<String>,
    through_local_key: Option<String>,
}

impl syn::parse::Parse for RelationArguments {
    fn parse(input: syn::parse::ParseStream<'_>) -> syn::Result<Self> {
        let target = input.parse()?;
        let mut foreign_key = None;
        let mut local_key = None;
        let mut owner_key = None;
        let mut junction = None;
        let mut related_key = None;
        let mut related_local_key = None;
        let mut through = None;
        let mut through_foreign_key = None;
        let mut through_local_key = None;
        while !input.is_empty() {
            input.parse::<syn::Token![,]>()?;
            let key: Ident = input.parse()?;
            input.parse::<syn::Token![=]>()?;
            match key.to_string().as_str() {
                "through" => through = Some(input.parse()?),
                "foreign_key" => foreign_key = Some(input.parse::<LitStr>()?.value()),
                "local_key" => local_key = Some(input.parse::<LitStr>()?.value()),
                "owner_key" => owner_key = Some(input.parse::<LitStr>()?.value()),
                "junction" => junction = Some(input.parse::<LitStr>()?.value()),
                "related_key" => related_key = Some(input.parse::<LitStr>()?.value()),
                "related_local_key" => related_local_key = Some(input.parse::<LitStr>()?.value()),
                "through_foreign_key" => {
                    through_foreign_key = Some(input.parse::<LitStr>()?.value())
                }
                "through_local_key" => through_local_key = Some(input.parse::<LitStr>()?.value()),
                _ => {
                    return Err(syn::Error::new_spanned(
                        key,
                        "expected relation key, junction, or `through`",
                    ));
                }
            }
        }
        Ok(Self {
            target,
            foreign_key,
            local_key,
            owner_key,
            junction,
            related_key,
            related_local_key,
            through,
            through_foreign_key,
            through_local_key,
        })
    }
}

fn singular(table: &str) -> String {
    table
        .strip_suffix("ies")
        .map(|prefix| format!("{prefix}y"))
        .or_else(|| table.strip_suffix("ses").map(str::to_owned))
        .or_else(|| table.strip_suffix('s').map(str::to_owned))
        .unwrap_or_else(|| table.to_owned())
}

fn target_table_name(path: &Path) -> String {
    path.segments
        .last()
        .map(|segment| snake_case(&segment.ident.to_string()))
        .unwrap_or_default()
}

fn validate_relation(
    relation: &Relation,
    fields: &syn::punctuated::Punctuated<syn::Field, syn::Token![,]>,
    declared_fields: &[Ident],
) -> syn::Result<()> {
    let property = fields
        .iter()
        .find(|field| field.ident.as_ref() == Some(&relation.ident))
        .expect("relation property comes from model field");
    let valid_property = match relation.kind {
        RelationKind::BelongsTo | RelationKind::HasOne => loaded_inner_is_option(&property.ty),
        RelationKind::HasMany | RelationKind::ManyToMany | RelationKind::HasManyThrough => {
            loaded_inner_is_vec(&property.ty)
        }
    };
    if !valid_property {
        let required = match relation.kind {
            RelationKind::BelongsTo | RelationKind::HasOne => "Loaded<Option<T>>",
            RelationKind::HasMany | RelationKind::ManyToMany | RelationKind::HasManyThrough => {
                "Loaded<Vec<T>>"
            }
        };
        return Err(syn::Error::new_spanned(
            &property.ty,
            format!("this relation property must use `{required}`"),
        ));
    }
    let required_owner_key = match relation.kind {
        RelationKind::BelongsTo => Some(&relation.foreign_key),
        RelationKind::HasMany
        | RelationKind::HasOne
        | RelationKind::ManyToMany
        | RelationKind::HasManyThrough => Some(&relation.local_key),
    };
    if let Some(key) = required_owner_key
        && !declared_fields.iter().any(|field| field == key)
    {
        return Err(syn::Error::new_spanned(
            &relation.ident,
            format!("relation requires owner field `{key}`; add it or configure the relation key"),
        ));
    }
    Ok(())
}

fn loaded_inner_is_option(ty: &syn::Type) -> bool {
    generic_inner(ty, "Loaded").is_some_and(|inner| generic_inner(inner, "Option").is_some())
}

fn loaded_inner_is_vec(ty: &syn::Type) -> bool {
    generic_inner(ty, "Loaded").is_some_and(|inner| generic_inner(inner, "Vec").is_some())
}

fn generic_inner<'a>(ty: &'a syn::Type, name: &str) -> Option<&'a syn::Type> {
    let syn::Type::Path(path) = ty else {
        return None;
    };
    let segment = path.path.segments.last()?;
    if segment.ident != name {
        return None;
    }
    let syn::PathArguments::AngleBracketed(arguments) = &segment.arguments else {
        return None;
    };
    match arguments.args.first()? {
        syn::GenericArgument::Type(inner) => Some(inner),
        _ => None,
    }
}

fn snake_case(name: &str) -> String {
    let mut output = String::new();
    for (index, character) in name.chars().enumerate() {
        if character.is_ascii_uppercase() {
            if index > 0 {
                output.push('_');
            }
            output.push(character.to_ascii_lowercase());
        } else {
            output.push(character);
        }
    }
    output
}

fn pascal_case(name: &str) -> String {
    name.trim_start_matches("r#")
        .split('_')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut characters = part.chars();
            characters
                .next()
                .map(|first| first.to_uppercase().collect::<String>() + characters.as_str())
                .unwrap_or_default()
        })
        .collect()
}
