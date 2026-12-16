use super::expand;

fn expanded(input: syn::DeriveInput) -> String {
    expand(input)
        .expect("derive expands")
        .to_string()
        .replace(' ', "")
}

fn error(input: syn::DeriveInput) -> String {
    expand(input).expect_err("derive is rejected").to_string()
}

#[test]
fn uses_the_field_named_id() {
    let output = expanded(syn::parse_quote! {
        struct User { id: i64, email: String }
    });
    assert!(output.contains("typeId=i64;"));
    assert!(output.contains("&self.id"));
}

#[test]
fn auth_id_marks_another_field() {
    let output = expanded(syn::parse_quote! {
        struct User { id: i64, #[auth(id)] uuid: uuid::Uuid }
    });
    assert!(output.contains("typeId=uuid::Uuid;"));
    assert!(output.contains("&self.uuid"));
}

#[test]
fn follows_the_model_primary_field() {
    let output = expanded(syn::parse_quote! {
        struct User { id: i64, #[column(primary, type = "numeric")] account: u64 }
    });
    assert!(output.contains("typeId=u64;"));
    assert!(output.contains("&self.account"));
}

#[test]
fn follows_the_model_primary_key_by_column_name() {
    let output = expanded(syn::parse_quote! {
        #[model(table = "users", primary_key = "user_pk")]
        struct User { id: i64, #[column(name = "user_pk")] pk: i64 }
    });
    assert!(output.contains("&self.pk"));

    let output = expanded(syn::parse_quote! {
        #[model(table = "users", primary_key = "pk")]
        struct User { id: i64, pk: i64 }
    });
    assert!(output.contains("&self.pk"));
}

#[test]
fn auth_id_may_repeat_the_model_primary_key() {
    let output = expanded(syn::parse_quote! {
        struct User { #[auth(id)] #[column(primary)] account: i64 }
    });
    assert!(output.contains("&self.account"));
}

#[test]
fn keeps_generics_and_where_clause() {
    let output = expanded(syn::parse_quote! {
        struct User<T> where T: Clone { id: i64, extra: T }
    });
    assert!(output.contains("impl<T>"));
    assert!(output.contains("forUser<T>whereT:Clone"));
}

#[test]
fn rejects_auth_id_that_disagrees_with_the_model_primary_key() {
    let message = error(syn::parse_quote! {
        struct User { #[auth(id)] uuid: uuid::Uuid, #[column(primary)] id: i64 }
    });
    assert!(message.contains("must be the model's primary key"));
}

#[test]
fn rejects_missing_identifier() {
    let message = error(syn::parse_quote! {
        struct User { email: String }
    });
    assert!(message.contains("no identifier field"));
}

#[test]
fn rejects_unknown_model_primary_key() {
    let message = error(syn::parse_quote! {
        #[model(table = "users", primary_key = "missing")]
        struct User { id: i64 }
    });
    assert!(message.contains("matches no field"));
}

#[test]
fn rejects_repeated_markers() {
    let message = error(syn::parse_quote! {
        struct User { #[auth(id)] a: i64, #[auth(id)] b: i64 }
    });
    assert!(message.contains("only one field"));
    let message = error(syn::parse_quote! {
        struct User { #[column(primary)] a: i64, #[column(primary)] b: i64 }
    });
    assert!(message.contains("only one field"));
}

#[test]
fn rejects_unknown_auth_attribute() {
    let message = error(syn::parse_quote! {
        struct User { #[auth(key)] id: i64 }
    });
    assert!(message.contains("expected `id`"));
}

#[test]
fn rejects_enums_and_tuple_structs() {
    assert!(error(syn::parse_quote! { enum User { A } }).contains("only be derived for structs"));
    assert!(error(syn::parse_quote! { struct User(i64); }).contains("named fields"));
}
