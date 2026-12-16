use proc_macro::TokenStream;
use proc_macro_crate::{FoundCrate, crate_name};
use proc_macro2::TokenStream as TokenStream2;
use quote::quote;
use syn::punctuated::Punctuated;
use syn::{
    Attribute, Data, DeriveInput, Expr, Field, Fields, Ident, LitStr, Token, parse_macro_input,
};

/// Implements `Authenticatable` for a struct with named fields.
///
/// The identifier field is chosen in this order:
///
/// 1. the field marked `#[auth(id)]`;
/// 2. the primary key of a Nakara `Model` derived on the same struct, from
///    `#[column(primary)]` or `#[model(primary_key = "...")]`;
/// 3. the field named `id`.
///
/// `Authenticatable::Id` is the type of that field. The struct must also be
/// `Clone`, as the trait requires. When both `#[auth(id)]` and a `Model`
/// primary key are given they must name the same field, because the database
/// user provider looks users up by `Model::PRIMARY_KEY`.
#[proc_macro_derive(Authenticatable, attributes(auth))]
pub fn derive_authenticatable(input: TokenStream) -> TokenStream {
    match expand(parse_macro_input!(input as DeriveInput)) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.into_compile_error().into(),
    }
}

fn authentication_path() -> TokenStream2 {
    match crate_name("nakara-authentication") {
        Ok(FoundCrate::Itself) => quote!(::nakara_authentication),
        Ok(FoundCrate::Name(name)) => {
            let name = Ident::new(&name, proc_macro2::Span::call_site());
            quote!(::#name)
        }
        Err(_) => quote!(::nakara::authentication),
    }
}

fn expand(input: DeriveInput) -> syn::Result<TokenStream2> {
    let fields = match &input.data {
        Data::Struct(data) => match &data.fields {
            Fields::Named(named) => &named.named,
            _ => {
                return Err(syn::Error::new_spanned(
                    &input.ident,
                    "`Authenticatable` needs a struct with named fields",
                ));
            }
        },
        _ => {
            return Err(syn::Error::new_spanned(
                &input.ident,
                "`Authenticatable` can only be derived for structs",
            ));
        }
    };

    let field = id_field(&input, fields)?;
    let ident = field.ident.as_ref().expect("named field");
    let ty = &field.ty;
    let path = authentication_path();
    let name = &input.ident;
    let (impl_generics, ty_generics, where_clause) = input.generics.split_for_impl();

    Ok(quote! {
        impl #impl_generics #path::Authenticatable for #name #ty_generics #where_clause {
            type Id = #ty;

            fn auth_id(&self) -> Self::Id {
                ::core::clone::Clone::clone(&self.#ident)
            }
        }
    })
}

fn id_field<'a>(
    input: &DeriveInput,
    fields: &'a Punctuated<Field, Token![,]>,
) -> syn::Result<&'a Field> {
    let mut explicit = Vec::new();
    let mut primary = Vec::new();
    for field in fields {
        if has_auth_id(&field.attrs)? {
            explicit.push(field);
        }
        if column_attributes(&field.attrs).primary {
            primary.push(field);
        }
    }
    if let [_, second, ..] = explicit.as_slice() {
        return Err(syn::Error::new_spanned(
            second,
            "only one field can be marked `#[auth(id)]`",
        ));
    }
    if let [_, second, ..] = primary.as_slice() {
        return Err(syn::Error::new_spanned(
            second,
            "only one field can be marked `#[column(primary)]`",
        ));
    }

    let model_field = match (primary.first(), model_primary_key(&input.attrs)) {
        (Some(field), _) => Some(*field),
        (None, Some(key)) => Some(
            fields
                .iter()
                .find(|field| column_name(field) == key)
                .ok_or_else(|| {
                    syn::Error::new_spanned(
                        &input.ident,
                        format!("model primary key `{key}` matches no field"),
                    )
                })?,
        ),
        (None, None) => None,
    };

    match (explicit.first().copied(), model_field) {
        (Some(explicit), Some(model)) if explicit.ident != model.ident => {
            Err(syn::Error::new_spanned(
                explicit,
                "`#[auth(id)]` must be the model's primary key field, because the database user \
             provider finds users by `Model::PRIMARY_KEY`",
            ))
        }
        (Some(field), _) | (None, Some(field)) => Ok(field),
        (None, None) => fields
            .iter()
            .find(|field| field.ident.as_ref().is_some_and(|ident| ident == "id"))
            .ok_or_else(|| {
                syn::Error::new_spanned(
                    &input.ident,
                    "no identifier field: name a field `id`, mark one with `#[auth(id)]`, or \
                     give the model a primary key",
                )
            }),
    }
}

fn has_auth_id(attributes: &[Attribute]) -> syn::Result<bool> {
    let mut found = false;
    for attribute in attributes {
        if !attribute.path().is_ident("auth") {
            continue;
        }
        attribute.parse_nested_meta(|meta| {
            if meta.path.is_ident("id") {
                found = true;
                Ok(())
            } else {
                Err(meta.error("unknown auth attribute; expected `id`"))
            }
        })?;
    }
    Ok(found)
}

#[derive(Default)]
struct ColumnAttributes {
    primary: bool,
    name: Option<String>,
}

/// Reads the `Model` derive's `#[column(..)]` without validating it; the
/// `Model` derive reports problems with those attributes.
fn column_attributes(attributes: &[Attribute]) -> ColumnAttributes {
    let mut found = ColumnAttributes::default();
    for attribute in attributes {
        if !attribute.path().is_ident("column") {
            continue;
        }
        let _ = attribute.parse_nested_meta(|meta| {
            if meta.path.is_ident("primary") {
                found.primary = true;
            } else if meta.path.is_ident("name") {
                found.name = Some(meta.value()?.parse::<LitStr>()?.value());
            } else if meta.input.peek(Token![=]) {
                meta.value()?.parse::<Expr>()?;
            }
            Ok(())
        });
    }
    found
}

fn model_primary_key(attributes: &[Attribute]) -> Option<String> {
    let mut key = None;
    for attribute in attributes {
        if !attribute.path().is_ident("model") {
            continue;
        }
        let _ = attribute.parse_nested_meta(|meta| {
            if meta.path.is_ident("primary_key") {
                key = Some(meta.value()?.parse::<LitStr>()?.value());
            } else if meta.input.peek(Token![=]) {
                meta.value()?.parse::<Expr>()?;
            }
            Ok(())
        });
    }
    key
}

fn column_name(field: &Field) -> String {
    column_attributes(&field.attrs)
        .name
        .or_else(|| field.ident.as_ref().map(ToString::to_string))
        .unwrap_or_default()
}

#[cfg(test)]
#[path = "../tests/unit/expand.rs"]
mod tests;
