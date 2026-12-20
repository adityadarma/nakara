use proc_macro2::TokenStream;
use quote::quote;

use super::expand;

fn expanded(args: TokenStream, item: TokenStream) -> String {
    expand(args, item)
        .expect("controller expands")
        .to_string()
        .replace(' ', "")
}

fn error(args: TokenStream, item: TokenStream) -> String {
    expand(args, item)
        .expect_err("controller is rejected")
        .to_string()
}

#[test]
fn registers_each_route_under_the_prefix() {
    let output = expanded(
        quote!("/todos"),
        quote! {
            impl Todos {
                #[get("/")]
                async fn index() {}
                #[delete("/{id}")]
                async fn destroy() {}
                fn helper() {}
            }
        },
    );
    assert!(output.contains("group(\"/todos\""), "{output}");
    assert!(
        output.contains("__group.get(\"/\",Self::index)"),
        "{output}"
    );
    assert!(
        output.contains("__group.delete(\"/{id}\",Self::destroy)"),
        "{output}"
    );
    assert!(!output.contains("Self::helper"), "{output}");
    assert!(output.contains("ControllerforTodos"), "{output}");
}

#[test]
fn route_attributes_are_removed_from_the_impl() {
    let output = expanded(
        quote!("/a"),
        quote! {
            impl A {
                #[get("/")]
                #[middleware_group("web")]
                #[inline]
                async fn index() {}
            }
        },
    );
    assert!(!output.contains("#[get"), "{output}");
    assert!(!output.contains("#[middleware"), "{output}");
    assert!(output.contains("#[inline]"), "{output}");
}

#[test]
fn prefix_defaults_to_the_root() {
    let output = expanded(
        quote!(),
        quote! { impl A { #[get("/")] async fn index() {} } },
    );
    assert!(output.contains("group(\"/\""), "{output}");
}

#[test]
fn middleware_keeps_the_written_order() {
    let output = expanded(
        quote!("/a"),
        quote! {
            #[middleware_group("web")]
            #[middleware(HttpMiddleware::new(audit))]
            impl A {
                #[post("/")]
                #[middleware(first())]
                #[middleware_group("api")]
                #[middleware(second())]
                async fn store() {}
            }
        },
    );
    assert!(
        output.contains(
            "__group.post(\"/\",Self::store).middleware(first()).middleware_group(\"api\").middleware(second())"
        ),
        "{output}"
    );
    assert!(
        output.contains(".middleware_group(\"web\").middleware(HttpMiddleware::new(audit))"),
        "{output}"
    );
}

#[test]
fn one_function_can_serve_several_routes() {
    let output = expanded(
        quote!("/a"),
        quote! { impl A { #[get("/")] #[head("/")] async fn index() {} } },
    );
    assert!(
        output.contains("__group.get(\"/\",Self::index)"),
        "{output}"
    );
    assert!(
        output.contains("__group.head(\"/\",Self::index)"),
        "{output}"
    );
}

#[test]
fn rejects_paths_without_a_leading_slash() {
    let message = error(quote!("todos"), quote! { impl A {} });
    assert!(message.contains("start with `/`"), "{message}");
    let message = error(
        quote!("/a"),
        quote! { impl A { #[get("index")] async fn index() {} } },
    );
    assert!(message.contains("start with `/`"), "{message}");
}

#[test]
fn rejects_a_route_without_a_path() {
    let message = error(
        quote!("/a"),
        quote! { impl A { #[get] async fn index() {} } },
    );
    assert!(message.contains("#[get(\"/\")]"), "{message}");
}

#[test]
fn rejects_handlers_that_take_self() {
    let message = error(
        quote!("/a"),
        quote! { impl A { #[get("/")] async fn index(&self) {} } },
    );
    assert!(message.contains("cannot take `self`"), "{message}");
}

#[test]
fn rejects_middleware_without_a_route() {
    let message = error(
        quote!("/a"),
        quote! { impl A { #[middleware_group("web")] async fn index() {} } },
    );
    assert!(message.contains("needs a route attribute"), "{message}");
}

#[test]
fn rejects_trait_impls_and_other_items() {
    let message = error(quote!("/a"), quote! { impl Clone for A {} });
    assert!(message.contains("inherent `impl`"), "{message}");
    assert!(!error(quote!("/a"), quote! { fn index() {} }).is_empty());
}

#[test]
fn skip_middleware_keeps_its_place_in_the_written_order() {
    let output = expanded(
        quote!("/a"),
        quote! {
            #[middleware_group("web")]
            #[skip_middleware("csrf")]
            impl A {
                #[post("/")]
                #[middleware(first())]
                #[skip_middleware("tag")]
                async fn store() {}
            }
        },
    );
    assert!(
        output.contains(
            "__group.post(\"/\",Self::store).middleware(first()).skip_middleware(\"tag\")"
        ),
        "{output}"
    );
    assert!(
        output.contains(".middleware_group(\"web\").skip_middleware(\"csrf\")"),
        "{output}"
    );
    assert!(!output.contains("#[skip_middleware"), "{output}");
}

#[test]
fn rejects_skip_middleware_without_a_route() {
    let message = error(
        quote!("/a"),
        quote! { impl A { #[skip_middleware("tag")] async fn index() {} } },
    );
    assert!(message.contains("needs a route attribute"), "{message}");
}
