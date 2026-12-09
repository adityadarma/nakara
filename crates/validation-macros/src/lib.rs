use proc_macro::TokenStream;
use proc_macro_crate::{FoundCrate, crate_name};
use quote::{ToTokens, quote};
use syn::{
    Data, DeriveInput, Field, Fields, LitInt, LitStr, Token, parse::Parse, parse::ParseStream,
    parse_macro_input,
};

/// Derives Nakara validation. Standard `validator` rules are delegated to its
/// runtime while `file(...)` fields receive Nakara multipart mapping.
///
/// ```ignore
/// #[derive(nakara::validation::Validate)]
/// struct UploadAvatar {
///     #[validate(file(required, max_size = 2_000_000, image))]
///     avatar: nakara::validation::File,
/// }
/// ```
#[proc_macro_derive(Validate, attributes(validate))]
pub fn derive_validate(input: TokenStream) -> TokenStream {
    match expand(parse_macro_input!(input as DeriveInput)) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.into_compile_error().into(),
    }
}

fn validation_path() -> proc_macro2::TokenStream {
    match crate_name("nakara-validation") {
        Ok(FoundCrate::Itself) => quote!(::nakara_validation),
        Ok(FoundCrate::Name(name)) => {
            let name = syn::Ident::new(&name, proc_macro2::Span::call_site());
            quote!(::#name)
        }
        Err(_) => quote!(::nakara::validation),
    }
}

fn validator_path() -> LitStr {
    let path = match crate_name("nakara-validation") {
        Ok(FoundCrate::Itself) => "nakara_validation::validator".to_owned(),
        Ok(FoundCrate::Name(name)) => format!("{name}::validator"),
        Err(_) => "nakara::validation::validator".to_owned(),
    };
    LitStr::new(&path, proc_macro2::Span::call_site())
}

fn expand(input: DeriveInput) -> syn::Result<proc_macro2::TokenStream> {
    let name = input.ident;
    let fields = match input.data {
        Data::Struct(data) => match data.fields {
            Fields::Named(fields) => fields.named,
            _ => {
                return Err(syn::Error::new_spanned(
                    name,
                    "Validate requires named fields",
                ));
            }
        },
        _ => {
            return Err(syn::Error::new_spanned(
                name,
                "Validate can only be derived for structs",
            ));
        }
    };
    let validation = validation_path();
    let validator = validator_path();
    let mut assignments = Vec::new();
    let mut identifiers = Vec::new();
    let mut standard_fields = Vec::new();
    let mut standard_initializers = Vec::new();
    let mut database_rules = Vec::new();
    let mut conditional_checks = Vec::new();
    for field in fields {
        let ident = field.ident.clone().expect("named fields");
        let field_name = ident.to_string();
        let conditionals = conditional_rules(&field)?;
        let sometimes = conditionals
            .iter()
            .any(|rule| matches!(rule, ConditionalRule::Sometimes));
        if sometimes
            && field.attrs.iter().any(|attribute| {
                attribute
                    .meta
                    .to_token_stream()
                    .to_string()
                    .contains("email")
            })
        {
            conditional_checks.push(quote! {
                if #validation::is_present(&self.#ident)
                    && self.#ident.as_ref().is_some_and(|value| !#validation::validator::ValidateEmail::validate_email(value)) {
                    errors.add(#field_name, #validation::validator::ValidationError::new("email"));
                }
            });
        }
        for rule in conditionals {
            match rule {
                ConditionalRule::RequiredIf {
                    other,
                    value,
                    message,
                } => {
                    let other_ident = syn::Ident::new(&other, ident.span());
                    let message = message.unwrap_or_else(|| {
                        format!("{field_name} is required when {other} is {value}")
                    });
                    conditional_checks.push(quote! {
                        if #validation::matches_value(&self.#other_ident, #value)
                            && !#validation::is_present(&self.#ident) {
                            errors.add(#field_name, #validation::validator::ValidationError::new("required_if").with_message(#message.into()));
                        }
                    });
                }
                ConditionalRule::RequiredWith { other, message } => {
                    let other_ident = syn::Ident::new(&other, ident.span());
                    let message =
                        message.unwrap_or_else(|| format!("{field_name} is required with {other}"));
                    conditional_checks.push(quote! {
                        if #validation::is_present(&self.#other_ident)
                            && !#validation::is_present(&self.#ident) {
                            errors.add(#field_name, #validation::validator::ValidationError::new("required_with").with_message(#message.into()));
                        }
                    });
                }
                ConditionalRule::Sometimes => {}
            }
        }
        if let Some(rule) = database_rule(&field)? {
            let table = rule.table;
            let column = rule.column;
            let message = rule
                .message
                .map(|message| quote!(::core::option::Option::Some(#message)))
                .unwrap_or_else(|| quote!(::core::option::Option::None));
            let ignore = rule
                .ignore
                .map(|ignore| {
                    let parameter = ignore.parameter;
                    let column = ignore.column;
                    let kind = match ignore.kind.as_str() {
                        "string" => quote!(#validation::RouteValueKind::String),
                        "i64" => quote!(#validation::RouteValueKind::I64),
                        "u32" => quote!(#validation::RouteValueKind::U32),
                        "uuid" => quote!(#validation::RouteValueKind::Uuid),
                        "ulid" => quote!(#validation::RouteValueKind::Ulid),
                        _ => unreachable!("validated database ignore kind"),
                    };
                    quote!(::core::option::Option::Some(#validation::DatabaseIgnore {
                        parameter: #parameter,
                        column: #column,
                        value_kind: #kind,
                    }))
                })
                .unwrap_or_else(|| quote!(::core::option::Option::None));
            let kind = if rule.unique {
                quote!(#validation::DatabaseRuleKind::Unique)
            } else {
                quote!(#validation::DatabaseRuleKind::Exists)
            };
            database_rules.push(quote! {
                #validation::DatabaseRule {
                    field: #field_name,
                    table: #table,
                    column: #column,
                    value: self.#ident.clone().into(),
                    kind: #kind,
                    message: #message,
                    ignore: #ignore,
                }
            });
        }
        identifiers.push(ident.clone());
        if let Some(rule) = file_rule(&field)? {
            let is_many = is_vec(&field.ty);
            let required = rule.required.then(|| quote!(.required()));
            let max_size = rule.max_size.map(|value| quote!(.max_size(#value)));
            let max_count = rule
                .max_count
                .map(|value| quote!(::core::option::Option::Some(#value)))
                .unwrap_or_else(|| quote!(::core::option::Option::None));
            let mime = (!rule.mime.is_empty()).then(|| {
                let values = rule.mime;
                quote!(.mime_types([#(#values),*]))
            });
            let extensions = (!rule.extensions.is_empty()).then(|| {
                let values = rule.extensions;
                quote!(.extensions([#(#values),*]))
            });
            let image = rule.image.then(|| quote!(.image()));
            let message = rule.message.map(|value| quote!(.message(#value)));
            if is_many {
                assignments.push(quote! {
                    let #ident = data.files(#field_name).to_vec();
                    #validation::FileRules::default()
                        #required #max_size #mime #extensions #image #message
                        .validate_all(#field_name, &#ident, #max_count)?;
                });
            } else {
                assignments.push(quote! {
                    let #ident = data.file(#field_name).cloned();
                    #validation::FileRules::default()
                        #required #max_size #mime #extensions #image #message
                        .validate(#field_name, #ident.as_ref())?;
                    let #ident = #ident.ok_or_else(|| #validation::MultipartFormError::field(#field_name, "is required"))?;
                });
            }
        } else {
            let ty = field.ty.clone();
            assignments.push(quote! {
                let #ident: #ty = #validation::multipart_value(data, #field_name)?;
            });
            let attrs = field.attrs.into_iter().filter(|attribute| {
                attribute.path().is_ident("validate")
                    && !attribute
                        .meta
                        .to_token_stream()
                        .to_string()
                        .contains("required_if")
                    && !attribute
                        .meta
                        .to_token_stream()
                        .to_string()
                        .contains("required_with")
                    && !attribute
                        .meta
                        .to_token_stream()
                        .to_string()
                        .contains("sometimes")
                    && !attribute
                        .meta
                        .to_token_stream()
                        .to_string()
                        .contains("unique")
                    && !attribute
                        .meta
                        .to_token_stream()
                        .to_string()
                        .contains("exists")
            });
            standard_fields.push(quote! { #(#attrs)* #ident: &'a #ty });
            standard_initializers.push(quote! { #ident: &self.#ident });
        }
    }
    let proxy = syn::Ident::new(
        &format!("__Nakara{}Validator", name),
        proc_macro2::Span::call_site(),
    );
    let standard_validation = if standard_fields.is_empty() {
        quote! { Ok(()) }
    } else {
        quote! {
            #[allow(unused_imports)]
            use #validation::validator::Validate as _;
            #[allow(non_camel_case_types, dead_code)]
            #[derive(#validation::validator::Validate)]
            #[validate(crate = #validator)]
            struct #proxy<'a> {
                #(#standard_fields,)*
            }
            #validation::validator::Validate::validate(&#proxy {
                #(#standard_initializers,)*
            })
        }
    };
    let multipart_form = if assignments.is_empty() {
        quote! {}
    } else {
        quote! {
            impl #validation::MultipartForm for #name {
                fn from_multipart(data: &#validation::MultipartData) -> ::core::result::Result<Self, #validation::MultipartFormError> {
                    #(#assignments)*
                    Ok(Self { #(#identifiers),* })
                }
            }
        }
    };
    let database_validation = if database_rules.is_empty() {
        quote! { impl #validation::DatabaseValidate for #name {} }
    } else {
        quote! {
            impl #validation::DatabaseValidate for #name {
                fn database_rules(&self) -> ::std::vec::Vec<#validation::DatabaseRule> {
                    vec![#(#database_rules),*]
                }
            }
        }
    };
    Ok(quote! {
        #multipart_form

        impl #validation::validator::Validate for #name {
            fn validate(&self) -> ::core::result::Result<(), #validation::validator::ValidationErrors> {
                let _ = (#(&self.#identifiers,)*);
                let standard = { #standard_validation };
                let mut errors = match standard {
                    Ok(()) => #validation::validator::ValidationErrors::new(),
                    Err(errors) => errors,
                };
                #(#conditional_checks)*
                if errors.is_empty() { Ok(()) } else { Err(errors) }
            }
        }

        #database_validation
    })
}

enum ConditionalRule {
    RequiredIf {
        other: String,
        value: String,
        message: Option<String>,
    },
    RequiredWith {
        other: String,
        message: Option<String>,
    },
    Sometimes,
}

fn conditional_rules(field: &Field) -> syn::Result<Vec<ConditionalRule>> {
    let mut rules = Vec::new();
    for attribute in &field.attrs {
        if !attribute.path().is_ident("validate") {
            continue;
        }
        attribute.parse_nested_meta(|meta| {
            if meta.path.is_ident("sometimes") {
                rules.push(ConditionalRule::Sometimes);
                return Ok(());
            }
            let kind = if meta.path.is_ident("required_if") {
                1
            } else if meta.path.is_ident("required_with") {
                2
            } else {
                if meta.input.peek(syn::token::Paren) {
                    let content;
                    syn::parenthesized!(content in meta.input);
                    let _: proc_macro2::TokenStream = content.parse()?;
                }
                return Ok(());
            };
            let content;
            syn::parenthesized!(content in meta.input);
            let other: LitStr = content.parse()?;
            if kind == 1 {
                content.parse::<Token![,]>()?;
                let value: LitStr = content.parse()?;
                rules.push(ConditionalRule::RequiredIf {
                    other: other.value(),
                    value: value.value(),
                    message: conditional_message(&content)?,
                });
            } else {
                rules.push(ConditionalRule::RequiredWith {
                    other: other.value(),
                    message: conditional_message(&content)?,
                });
            }
            Ok(())
        })?;
    }
    Ok(rules)
}

fn conditional_message(input: ParseStream<'_>) -> syn::Result<Option<String>> {
    if input.is_empty() {
        return Ok(None);
    }
    input.parse::<Token![,]>()?;
    let key: syn::Ident = input.parse()?;
    if key != "message" {
        return Err(syn::Error::new_spanned(key, "expected `message`"));
    }
    input.parse::<Token![=]>()?;
    Ok(Some(input.parse::<LitStr>()?.value()))
}

struct DatabaseRule {
    unique: bool,
    table: LitStr,
    column: LitStr,
    message: Option<LitStr>,
    ignore: Option<DatabaseIgnoreRule>,
}

struct DatabaseIgnoreRule {
    parameter: LitStr,
    column: LitStr,
    kind: String,
}

fn database_rule(field: &Field) -> syn::Result<Option<DatabaseRule>> {
    let mut found = None;
    for attribute in &field.attrs {
        if !attribute.path().is_ident("validate") {
            continue;
        }
        attribute.parse_nested_meta(|meta| {
            let unique = meta.path.is_ident("unique");
            let exists = meta.path.is_ident("exists");
            if !unique && !exists {
                if meta.input.peek(syn::token::Paren) {
                    let content;
                    syn::parenthesized!(content in meta.input);
                    let _: proc_macro2::TokenStream = content.parse()?;
                }
                return Ok(());
            }
            let content;
            syn::parenthesized!(content in meta.input);
            let mut table = None;
            let mut column = None;
            let mut message = None;
            let mut ignore = None;
            let mut ignore_column = LitStr::new("id", proc_macro2::Span::call_site());
            while !content.is_empty() {
                let key: syn::Ident = content.parse()?;
                content.parse::<Token![=]>()?;
                let value: LitStr = content.parse()?;
                match key.to_string().as_str() {
                    "table" => table = Some(value),
                    "column" => column = Some(value),
                    "message" => message = Some(value),
                    "ignore" => {
                        let raw = value.value();
                        let (parameter, kind) = raw.split_once(':').unwrap_or((&raw, "string"));
                        if !matches!(kind, "string" | "i64" | "u32" | "uuid" | "ulid") {
                            return Err(syn::Error::new_spanned(
                                value,
                                "ignore type must be `string`, `i64`, `u32`, `uuid`, or `ulid`",
                            ));
                        }
                        ignore = Some((LitStr::new(parameter, value.span()), kind.to_owned()));
                    }
                    "ignore_column" => ignore_column = value,
                    _ => {
                        return Err(syn::Error::new_spanned(
                            key,
                            "expected `table`, `column`, `message`, `ignore`, or `ignore_column`",
                        ));
                    }
                }
                if !content.is_empty() {
                    content.parse::<Token![,]>()?;
                }
            }
            found = Some(DatabaseRule {
                unique,
                table: table.ok_or_else(|| meta.error("missing `table`"))?,
                column: column.ok_or_else(|| meta.error("missing `column`"))?,
                message,
                ignore: ignore.map(|(parameter, kind)| DatabaseIgnoreRule {
                    parameter,
                    column: ignore_column,
                    kind,
                }),
            });
            Ok(())
        })?;
    }
    Ok(found)
}

#[derive(Default)]
struct FileRule {
    required: bool,
    max_size: Option<LitInt>,
    max_count: Option<LitInt>,
    mime: Vec<LitStr>,
    extensions: Vec<LitStr>,
    image: bool,
    message: Option<LitStr>,
}

fn file_rule(field: &Field) -> syn::Result<Option<FileRule>> {
    let Some(attribute) = field
        .attrs
        .iter()
        .find(|attribute| attribute.path().is_ident("validate"))
    else {
        return Ok(None);
    };
    let mut found = None;
    attribute.parse_nested_meta(|meta| {
        if !meta.path.is_ident("file") && !meta.path.is_ident("files") {
            if meta.input.peek(syn::token::Paren) {
                let content;
                syn::parenthesized!(content in meta.input);
                let _: proc_macro2::TokenStream = content.parse()?;
            }
            return Ok(());
        }
        let content;
        syn::parenthesized!(content in meta.input);
        let mut rule = content.parse::<FileRule>()?;
        if meta.path.is_ident("files") && !rule.required {
            // An array can be empty unless it explicitly uses `required`.
            rule.required = false;
        }
        found = Some(rule);
        Ok(())
    })?;
    Ok(found)
}

fn is_vec(ty: &syn::Type) -> bool {
    matches!(ty, syn::Type::Path(path) if path.path.segments.last().is_some_and(|segment| segment.ident == "Vec"))
}

impl Parse for FileRule {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut rule = Self::default();
        while !input.is_empty() {
            let key: syn::Ident = input.parse()?;
            match key.to_string().as_str() {
                "required" => rule.required = true,
                "image" => rule.image = true,
                "message" => {
                    input.parse::<Token![=]>()?;
                    rule.message = Some(input.parse()?);
                }
                "max_size" => {
                    input.parse::<Token![=]>()?;
                    rule.max_size = Some(input.parse()?);
                }
                "max_count" => {
                    input.parse::<Token![=]>()?;
                    rule.max_count = Some(input.parse()?);
                }
                "mime" => {
                    input.parse::<Token![=]>()?;
                    let values;
                    syn::bracketed!(values in input);
                    rule.mime = values
                        .parse_terminated(|input| input.parse::<LitStr>(), Token![,])?
                        .into_iter()
                        .collect();
                }
                "extensions" => {
                    input.parse::<Token![=]>()?;
                    let values;
                    syn::bracketed!(values in input);
                    rule.extensions = values
                        .parse_terminated(|input| input.parse::<LitStr>(), Token![,])?
                        .into_iter()
                        .collect();
                }
                _ => {
                    return Err(syn::Error::new_spanned(
                        key,
                        "expected `required`, `max_size`, `max_count`, `mime`, `extensions`, `image`, or `message`",
                    ));
                }
            }
            if !input.is_empty() {
                input.parse::<Token![,]>()?;
            }
        }
        Ok(rule)
    }
}
