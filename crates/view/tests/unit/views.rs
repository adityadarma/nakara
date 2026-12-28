use nakara_core::{Application, ExecutionMode, Lifecycle};
use nakara_http::{IntoResponse, StatusCode};
use serde_json::json;

use super::*;
use crate::{ViewConfig, ViewProvider};

fn parts(name: Option<&str>) -> RequestParts {
    let mut request = nakara_http::http::Request::builder().uri("/");
    if let Some(name) = name {
        request = request.header("x-name", name);
    }
    request.body(()).unwrap().into_parts().0
}

fn shared_name<'a>(parts: &'a mut RequestParts, _: &'a Container) -> ComposerFuture<'a> {
    Box::pin(async move {
        let name = parts
            .headers
            .get("x-name")
            .and_then(|name| name.to_str().ok());
        Ok(json!({ "name": name, "site": "Nakara" }))
    })
}

async fn container(provider: ViewProvider) -> Container {
    let app = Application::builder()
        .config(|| Ok::<_, String>(ViewConfig::new()))
        .build()
        .await
        .unwrap();
    let lifecycle = Lifecycle::start(
        ExecutionMode::Worker,
        app.configs().clone(),
        Container::new(),
        vec![Box::new(provider.configure(|env| {
            env.add_template_owned("hi.html", "{{ site }}:{{ name }}:{{ page }}")
                .unwrap();
            env.add_template_owned(
                "flash.html",
                "{{ csrf|default('-', true)|length }}|{{ status|default('-', true) }}|{{ error|default('-', true) }}|{% if errors %}{{ errors.name|join(',') }}{% endif %}",
            )
            .unwrap();
            env.add_template_owned(
                "both.html",
                "{% if auth.user %}{{ auth.user.name }}{% else %}-{% endif %}|{% if auth.admin %}{{ auth.admin.name }}{% else %}-{% endif %}",
            )
            .unwrap();
            env.add_template_owned(
                "who.html",
                "{% if auth and auth.user %}{{ auth.user.name }}:{{ auth.user.secret|default('hidden', true) }}{% else %}guest{% endif %}",
            )
            .unwrap();
        })) as Box<dyn nakara_core::Provider>],
    )
    .await
    .unwrap();
    lifecycle.container().clone()
}

async fn views(provider: ViewProvider, parts: &mut RequestParts) -> Result<Views, HttpError> {
    let container = container(provider).await;
    Views::from_request_parts(parts, &container).await
}

fn body(response: &Response) -> String {
    String::from_utf8(response.body.to_vec()).unwrap()
}

#[tokio::test]
async fn shared_data_reaches_the_page_and_the_request_is_visible_to_the_composer() {
    let provider = ViewProvider::new().share(shared_name);
    let views = views(provider, &mut parts(Some("Ana"))).await.unwrap();
    let response = views.response("hi", json!({ "page": "home" })).unwrap();
    assert_eq!(response.parts.status, StatusCode::OK);
    assert_eq!(body(&response), "Nakara:Ana:home");
}

#[tokio::test]
async fn handler_data_wins_over_shared_data_and_unit_means_no_data() {
    let provider = ViewProvider::new().share(shared_name);
    let views = views(provider, &mut parts(Some("Ana"))).await.unwrap();
    let response = views
        .response("hi", json!({ "site": "Blog", "page": "x" }))
        .unwrap();
    assert_eq!(body(&response), "Blog:Ana:x");
    assert_eq!(body(&views.response("hi", ()).unwrap()), "Nakara:Ana:");
}

#[tokio::test]
async fn later_composers_override_earlier_ones() {
    let provider = ViewProvider::new()
        .share(shared_name)
        .share(|_, _| Box::pin(async { Ok(json!({ "site": "Second" })) }));
    let views = views(provider, &mut parts(None)).await.unwrap();
    assert_eq!(body(&views.response("hi", ()).unwrap()), "Second:None:");
}

#[tokio::test]
async fn a_status_can_wrap_the_response() {
    let views = views(ViewProvider::new(), &mut parts(None)).await.unwrap();
    let page = views.response("hi", json!({ "page": "form" })).unwrap();
    let response = (StatusCode::UNPROCESSABLE_ENTITY, page).into_response();
    assert_eq!(response.parts.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body(&response), "::form");
}

#[tokio::test]
async fn data_that_is_not_an_object_is_a_server_error() {
    let views = views(ViewProvider::new(), &mut parts(None)).await.unwrap();
    assert!(matches!(
        views.html("hi", json!([1, 2])),
        Err(HttpError::Internal(_))
    ));

    let provider = ViewProvider::new().share(|_, _| Box::pin(async { Ok(json!("text")) }));
    assert!(matches!(
        views_error(provider).await,
        HttpError::Internal(_)
    ));
}

async fn views_error(provider: ViewProvider) -> HttpError {
    match views(provider, &mut parts(None)).await {
        Err(error) => error,
        Ok(_) => panic!("a composer that returns text must fail"),
    }
}

#[tokio::test]
async fn a_failing_composer_fails_the_extraction() {
    let provider = ViewProvider::new()
        .share(|_, _| Box::pin(async { Err(HttpError::Forbidden("no".into())) }));
    assert!(matches!(
        views_error(provider).await,
        HttpError::Forbidden(_)
    ));
}

#[tokio::test]
async fn without_a_view_provider_extraction_fails() {
    let result = Views::from_request_parts(&mut parts(None), &Container::new()).await;
    assert!(matches!(result, Err(HttpError::Internal(_))));
}

#[cfg(feature = "session")]
mod session {
    use super::*;
    use nakara_session::{Session, SessionConfig, SessionDriverConfig, SessionManager};

    pub fn manager() -> SessionManager {
        SessionManager::builder(
            SessionConfig::new("memory")
                .driver("memory", SessionDriverConfig::Memory)
                .secure(false),
        )
        .build(&Container::new())
        .unwrap()
    }

    pub async fn session() -> Session {
        manager().load(None).await.unwrap()
    }

    #[tokio::test]
    async fn every_page_gets_the_token_and_the_flash_values() {
        let session = session().await;
        session.flash("status", "saved").unwrap();
        session.flash("error", "name: is required").unwrap();
        session
            .flash("errors", json!({ "name": ["is required", "too short"] }))
            .unwrap();
        let mut parts = parts(None);
        parts.extensions.insert(session.clone());
        let views = views(ViewProvider::new(), &mut parts).await.unwrap();
        let page = body(&views.response("flash", ()).unwrap());
        assert_eq!(page, "64|saved|name: is required|is required,too short");
    }

    #[tokio::test]
    async fn a_request_without_a_session_gets_no_session_data() {
        let views = views(ViewProvider::new(), &mut parts(None)).await.unwrap();
        assert_eq!(body(&views.response("flash", ()).unwrap()), "1|-|-|");
    }

    #[tokio::test]
    async fn a_composer_and_handler_data_win_over_the_session_data() {
        let session = session().await;
        session.flash("status", "saved").unwrap();
        let mut parts = parts(None);
        parts.extensions.insert(session);
        let provider = ViewProvider::new()
            .share(|_, _| Box::pin(async { Ok(json!({ "status": "from composer" })) }));
        let views = views(provider, &mut parts).await.unwrap();
        assert!(body(&views.response("flash", ()).unwrap()).contains("|from composer|"));
        let page = body(
            &views
                .response("flash", json!({ "status": "from handler" }))
                .unwrap(),
        );
        assert!(page.contains("|from handler|"));
    }
}

#[cfg(all(feature = "session", feature = "authentication"))]
mod authentication {
    use std::sync::Arc;

    use nakara_authentication::{
        AuthConfig, AuthFuture, AuthManager, Authenticatable, ProviderConfig,
        SessionDriverConfig as AuthSessionDriverConfig, UserProvider,
    };

    use super::session::manager;
    use super::*;

    #[derive(Clone)]
    struct Member {
        id: i64,
        name: &'static str,
        // Never projected: a page must not see it.
        #[allow(dead_code)]
        secret: &'static str,
    }

    impl Authenticatable for Member {
        type Id = i64;
        fn auth_id(&self) -> i64 {
            self.id
        }
    }

    struct Members;

    impl UserProvider<Member> for Members {
        fn find_by_id(&self, id: i64) -> AuthFuture<'_, Option<Member>> {
            Box::pin(async move {
                Ok((id == 1).then_some(Member {
                    id,
                    name: "Ana",
                    secret: "hash",
                }))
            })
        }

        fn verify_credentials<'a>(
            &'a self,
            _: &'a str,
            _: &'a str,
        ) -> AuthFuture<'a, Option<Member>> {
            Box::pin(async { Ok(None) })
        }
    }

    async fn page(user_id: Option<i64>) -> String {
        let sessions = Arc::new(manager());
        let session = sessions.load(None).await.unwrap();
        if let Some(id) = user_id {
            session.put("login_web", id).unwrap();
        }
        let auth = AuthManager::<Member>::builder(
            AuthConfig::new("web")
                .provider("users", ProviderConfig::custom())
                .driver("session", AuthSessionDriverConfig::new())
                .guard("web", "session", "users"),
        )
        .provider("users", Arc::new(Members))
        .sessions(sessions)
        .build()
        .unwrap();
        let provider = ViewProvider::new()
            .share_user::<Member, _>(|member| json!({ "id": member.id, "name": member.name }));
        let mut container = container(provider).await;
        container.bind(auth);
        let mut parts = parts(None);
        parts.extensions.insert(session);
        let views = Views::from_request_parts(&mut parts, &container)
            .await
            .unwrap();
        body(&views.response("who", ()).unwrap())
    }

    #[tokio::test]
    async fn a_signed_in_user_is_on_every_page_as_the_projection() {
        assert_eq!(page(Some(1)).await, "Ana:hidden");
    }

    #[tokio::test]
    async fn a_guest_has_no_user() {
        assert_eq!(page(None).await, "guest");
    }

    #[derive(Clone)]
    struct Staff {
        id: i64,
        name: &'static str,
    }

    impl Authenticatable for Staff {
        type Id = i64;
        fn auth_id(&self) -> i64 {
            self.id
        }
    }

    struct Staffers;

    impl UserProvider<Staff> for Staffers {
        fn find_by_id(&self, id: i64) -> AuthFuture<'_, Option<Staff>> {
            Box::pin(async move { Ok((id == 2).then_some(Staff { id, name: "Root" })) })
        }

        fn verify_credentials<'a>(
            &'a self,
            _: &'a str,
            _: &'a str,
        ) -> AuthFuture<'a, Option<Staff>> {
            Box::pin(async { Ok(None) })
        }
    }

    fn two_types() -> AuthConfig {
        AuthConfig::new("web")
            .provider("users", ProviderConfig::custom())
            .provider("admins", ProviderConfig::custom())
            .driver("session", AuthSessionDriverConfig::new())
            .guard("web", "session", "users")
            .guard("admin", "session", "admins")
    }

    async fn both(
        user: Option<i64>,
        admin: Option<i64>,
        staff_guard: &str,
    ) -> Result<String, HttpError> {
        let sessions = Arc::new(manager());
        let session = sessions.load(None).await.unwrap();
        if let Some(id) = user {
            session.put("login_web", id).unwrap();
        }
        if let Some(id) = admin {
            session.put("login_admin", id).unwrap();
        }
        let members = AuthManager::<Member>::builder(two_types())
            .provider("users", Arc::new(Members))
            .sessions(sessions.clone())
            .only_provider("users")
            .build()
            .unwrap();
        let staff = AuthManager::<Staff>::builder(two_types())
            .provider("admins", Arc::new(Staffers))
            .sessions(sessions)
            .only_provider("admins")
            .build()
            .unwrap();
        let provider = ViewProvider::new()
            .share_user::<Member, _>(|member| json!({ "name": member.name }))
            .share_user_for::<Staff, _>(
                staff_guard,
                "admin",
                |staff| json!({ "id": staff.id, "name": staff.name }),
            );
        let mut container = container(provider).await;
        container.bind(members);
        container.bind(staff);
        let mut parts = parts(None);
        parts.extensions.insert(session);
        let views = Views::from_request_parts(&mut parts, &container).await?;
        Ok(body(&views.response("both", ()).unwrap()))
    }

    #[tokio::test]
    async fn two_user_types_sit_side_by_side_under_auth() {
        assert_eq!(both(Some(1), Some(2), "admin").await.unwrap(), "Ana|Root");
        assert_eq!(both(Some(1), None, "admin").await.unwrap(), "Ana|-");
        assert_eq!(both(None, Some(2), "admin").await.unwrap(), "-|Root");
        assert_eq!(both(None, None, "admin").await.unwrap(), "-|-");
    }

    #[tokio::test]
    async fn a_guard_of_another_user_type_fails_the_request() {
        let result = both(Some(1), Some(2), "web").await;
        assert!(result.is_err(), "the manager of Staff has no guard `web`");
    }
}
