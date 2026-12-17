use proc_macro::TokenStream;
use proc_macro_crate::{FoundCrate, crate_name};
use proc_macro2::{Span, TokenStream as TokenStream2};
use quote::{ToTokens, quote};
use syn::{Attribute, Expr, Ident, ImplItem, ItemImpl, LitStr, spanned::Spanned};

/// Turns an inherent `impl` into a `RouteModule`.
///
/// ```ignore
/// #[controller("/todos")]
/// #[middleware_group("web")]
/// impl TodosController {
///     #[get("/")]
///     async fn index() -> HttpResult<Json<Vec<Todo>>> { /* ... */ }
///
///     #[post("/")]
///     #[middleware(HttpMiddleware::new(audit))]
///     async fn store(/* extractors */) -> HttpResult<StatusCode> { /* ... */ }
/// }
/// ```
///
/// - `#[controller("/prefix")]` sets the path prefix of every route; without
///   an argument the prefix is `/`.
/// - `#[get("/path")]`, `#[post]`, `#[put]`, `#[patch]`, `#[delete]`, and
///   `#[head]` on an associated function register it as that route's handler.
///   A function may carry several of them.
/// - `#[middleware(expr)]` and `#[middleware_group("name")]` on the `impl`
///   wrap every route; on a function they wrap that route only. They run in
///   the order written, and the `impl`'s run before a function's. `expr` is
///   any expression of type `HttpMiddleware`.
///
/// Place the other attributes below `#[controller]`: it removes them. Register
/// the controller like any route module, for example
/// `Box::new(TodosController)` in `modules::routes()`, or call
/// `TodosController.routes(router)` from another module's `routes()`.
/// Handlers written with `router.get(...)` keep working next to it.
#[proc_macro_attribute]
pub fn controller(args: TokenStream, item: TokenStream) -> TokenStream {
    match expand(args.into(), item.into()) {
        Ok(tokens) => tokens.into(),
        Err(error) => error.into_compile_error().into(),
    }
}

const VERBS: [&str; 6] = ["get", "post", "put", "patch", "delete", "head"];

fn http_path() -> TokenStream2 {
    match crate_name("nakara-http") {
        Ok(FoundCrate::Itself) => quote!(::nakara_http),
        Ok(FoundCrate::Name(name)) => {
            let name = Ident::new(&name, Span::call_site());
            quote!(::#name)
        }
        Err(_) => quote!(::nakara::http),
    }
}

enum Layer {
    Middleware(Expr),
    Group(LitStr),
}

impl Layer {
    fn span(&self) -> Span {
        match self {
            Self::Middleware(expr) => expr.span(),
            Self::Group(name) => name.span(),
        }
    }
}

impl ToTokens for Layer {
    fn to_tokens(&self, tokens: &mut TokenStream2) {
        match self {
            Self::Middleware(expr) => quote!(.middleware(#expr)).to_tokens(tokens),
            Self::Group(name) => quote!(.middleware_group(#name)).to_tokens(tokens),
        }
    }
}

fn expand(args: TokenStream2, item: TokenStream2) -> syn::Result<TokenStream2> {
    let prefix = prefix(args)?;
    let mut item: ItemImpl = syn::parse2(item)?;
    if let Some((_, path, _)) = &item.trait_ {
        return Err(syn::Error::new(
            path.span(),
            "`#[controller]` goes on an inherent `impl`, not on a trait impl",
        ));
    }
    let group = layers(&mut item.attrs)?;
    let mut routes = Vec::new();
    for member in &mut item.items {
        let ImplItem::Fn(method) = member else {
            continue;
        };
        let verbs = route_attributes(&mut method.attrs)?;
        let layers = layers(&mut method.attrs)?;
        if verbs.is_empty() {
            if let Some(layer) = layers.first() {
                return Err(syn::Error::new(
                    layer.span(),
                    "a middleware attribute needs a route attribute such as `#[get(\"/\")]` on the same function",
                ));
            }
            continue;
        }
        if let Some(receiver) = method.sig.receiver() {
            return Err(syn::Error::new(
                receiver.span(),
                "a route handler cannot take `self`; make it an associated function",
            ));
        }
        let name = &method.sig.ident;
        for (verb, path) in verbs {
            routes.push(quote! { __group.#verb(#path, Self::#name) #(#layers)* ; });
        }
    }
    let http = http_path();
    let (generics, _, where_clause) = item.generics.split_for_impl();
    let self_ty = &item.self_ty;
    Ok(quote! {
        #item
        impl #generics #http::RouteModule for #self_ty #where_clause {
            fn routes(&self, __router: &mut #http::AppRouter) {
                __router.group(#prefix, |__group| {
                    #(#routes)*
                }) #(#group)* ;
            }
        }
    })
}

fn prefix(args: TokenStream2) -> syn::Result<String> {
    if args.is_empty() {
        return Ok("/".to_owned());
    }
    let prefix: LitStr = syn::parse2(args).map_err(|error| {
        syn::Error::new(error.span(), "expected a path: `#[controller(\"/todos\")]`")
    })?;
    check_path(&prefix)?;
    Ok(prefix.value())
}

fn check_path(path: &LitStr) -> syn::Result<()> {
    if path.value().starts_with('/') {
        Ok(())
    } else {
        Err(syn::Error::new(
            path.span(),
            "a route path must start with `/`",
        ))
    }
}

/// Removes the route attributes (`#[get("/")]` and the like) and returns them.
fn route_attributes(attrs: &mut Vec<Attribute>) -> syn::Result<Vec<(Ident, LitStr)>> {
    let mut routes = Vec::new();
    let mut kept = Vec::new();
    for attr in std::mem::take(attrs) {
        let verb = attr
            .path()
            .get_ident()
            .filter(|ident| VERBS.contains(&ident.to_string().as_str()))
            .cloned();
        let Some(verb) = verb else {
            kept.push(attr);
            continue;
        };
        let path: LitStr = attr.parse_args().map_err(|error| {
            syn::Error::new(error.span(), format!("expected a path: `#[{verb}(\"/\")]`"))
        })?;
        check_path(&path)?;
        routes.push((verb, path));
    }
    *attrs = kept;
    Ok(routes)
}

/// Removes `#[middleware(..)]` and `#[middleware_group("..")]`, keeping order.
fn layers(attrs: &mut Vec<Attribute>) -> syn::Result<Vec<Layer>> {
    let mut layers = Vec::new();
    let mut kept = Vec::new();
    for attr in std::mem::take(attrs) {
        if attr.path().is_ident("middleware") {
            layers.push(Layer::Middleware(attr.parse_args()?));
        } else if attr.path().is_ident("middleware_group") {
            layers.push(Layer::Group(attr.parse_args()?));
        } else {
            kept.push(attr);
        }
    }
    *attrs = kept;
    Ok(layers)
}

#[cfg(test)]
#[path = "../tests/unit/expand.rs"]
mod tests;
