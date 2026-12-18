use super::dto::State;
use crate::application::pairing::{self, ConsentError, CONSENT_TIMEOUT};
use crate::domain::auth;
use actix_web::{http::StatusCode, web, HttpRequest, HttpResponse};
use serde::Deserialize;
use serde_json::json;

pub(super) fn valid_origin(origin: &str) -> bool {
    if origin.len() > 256 {
        return false;
    }
    let Ok(url) = tauri::Url::parse(origin) else {
        return false;
    };
    url.origin().ascii_serialization() == origin
        && (url.scheme() == "https"
            || (url.scheme() == "http" && matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))))
}

fn local_origin(req: &HttpRequest) -> Option<&str> {
    if !req.peer_addr()?.ip().is_loopback() {
        return None;
    }
    let mut hosts = req.headers().get_all("host");
    let host = hosts
        .next()?
        .to_str()
        .ok()?
        .parse::<actix_web::http::uri::Authority>()
        .ok()?;
    if hosts.next().is_some() || !matches!(host.host(), "localhost" | "127.0.0.1" | "[::1]") {
        return None;
    }
    let mut origins = req.headers().get_all("origin");
    let origin = origins.next()?.to_str().ok()?;
    (origins.next().is_none() && valid_origin(origin)).then_some(origin)
}

pub(super) fn error(status: StatusCode, code: &str, message: &str) -> HttpResponse {
    HttpResponse::build(status).json(json!({"code":code,"message":message}))
}

fn denied() -> HttpResponse {
    error(
        StatusCode::FORBIDDEN,
        "forbidden",
        "Start pairing from a trusted site on this computer.",
    )
}

fn busy() -> HttpResponse {
    error(
        StatusCode::TOO_MANY_REQUESTS,
        "rate_limited",
        "Wait before requesting another connection.",
    )
}

pub(super) async fn capabilities(req: HttpRequest, state: State) -> HttpResponse {
    let mut body =
        json!({"protocol":2,"features":["printers", "revisions", "preflight", "preview", "jobs", "pdf_equivalence"]});
    if let Some(origin) = local_origin(&req) {
        let Some(challenge) = state.pairing.challenge(origin) else {
            return busy();
        };
        body["features"] = json!([
            "pairing",
            "printers",
            "revisions",
            "preflight",
            "preview",
            "jobs",
            "pdf_equivalence"
        ]);
        body["challenge"] = json!(challenge);
    }
    HttpResponse::Ok().json(body)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Request {
    challenge: String,
}

pub(super) async fn pair(
    req: HttpRequest,
    state: State,
    body: Result<web::Json<Request>, actix_web::Error>,
) -> HttpResponse {
    let Some(origin) = local_origin(&req) else {
        return denied();
    };
    let Ok(body) = body else {
        return error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation_failed",
            "Send a JSON challenge.",
        );
    };
    let consent = match state.pairing.request(origin, &body.challenge) {
        Ok(reply) => reply,
        Err(ConsentError::Invalid) => {
            return error(StatusCode::FORBIDDEN, "invalid_challenge", "Request a fresh challenge.")
        }
        Err(ConsentError::Busy) => return busy(),
    };
    match actix_web::rt::time::timeout(CONSENT_TIMEOUT, consent).await {
        Ok(Ok(true)) => {}
        Ok(Ok(false)) => {
            return error(
                StatusCode::FORBIDDEN,
                "pairing_denied",
                "Connection denied in ix.print.",
            )
        }
        _ => {
            return error(
                StatusCode::FORBIDDEN,
                "pairing_expired",
                "Start pairing again in your app.",
            )
        }
    }
    let origin = origin.to_owned();
    match web::block(move || pairing::grant(&state, &origin)).await {
        Ok(Ok(secret)) => HttpResponse::Ok().json(json!({"access_token":secret})),
        _ => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "pairing_failed",
            "Could not save access. Check ix.print settings.",
        ),
    }
}

fn bearer(req: &HttpRequest) -> Option<String> {
    let mut headers = req.headers().get_all("authorization");
    let value = headers.next()?.to_str().ok()?;
    if headers.next().is_some() {
        return None;
    }
    auth::extract(Some(value), None, None)
}

pub(super) fn paired_origin<'a>(req: &'a HttpRequest, state: &crate::application::state::AppState) -> Option<&'a str> {
    let origin = local_origin(req)?;
    let secret = bearer(req)?;
    let config = state.config.get();
    let hash = config.paired_apps.get(origin)?;
    auth::ct_eq(hash.as_bytes(), auth::hash(&secret).as_bytes()).then_some(origin)
}

pub(super) fn app_scope(
    req: &HttpRequest,
    state: &crate::application::state::AppState,
) -> Result<String, HttpResponse> {
    let unauthorized = || {
        error(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "Provide a valid Bearer credential.",
        )
    };
    let credential = bearer(req).ok_or_else(unauthorized)?;
    if credential.starts_with("ixp_") {
        local_origin(req).ok_or_else(denied)?;
        return paired_origin(req, state).map(str::to_owned).ok_or_else(unauthorized);
    }
    super::auth_guard::authorize_bearer(req, state)
        .map(|token| format!("token:{}", token.id))
        .map_err(|response| {
            if response.status() == StatusCode::TOO_MANY_REQUESTS {
                busy()
            } else {
                unauthorized()
            }
        })
}

pub(super) async fn printers(req: HttpRequest, state: State) -> HttpResponse {
    if let Err(response) = app_scope(&req, &state) {
        return response;
    }
    match web::block(move || {
        state
            .printer_gateway
            .list_printers()
            .into_iter()
            .map(|p| json!({"name":p.name,"status":p.status}))
            .collect::<Vec<_>>()
    })
    .await
    {
        Ok(printers) => HttpResponse::Ok().json(printers),
        Err(_) => error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "printer_lookup_failed",
            "Could not list local printers.",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application::state::{test_support::state, AppState};
    use crate::interfaces::http::{cors, routes};
    use actix_web::{test, App};
    use std::sync::Arc;

    const SITE: &str = "http://localhost:5173";

    fn setup(allow: bool) -> Arc<AppState> {
        let mut state = Arc::try_unwrap(state()).ok().unwrap();
        state
            .config
            .update(&mut |cfg| {
                cfg.require_token = true;
                cfg.bridge_enabled = true;
                Ok(())
            })
            .unwrap();
        state.pairing = pairing::Pairing::new(move |origin, reply| {
            assert!(matches!(origin, pairing::Consent::Connect(SITE)));
            reply(allow);
        });
        Arc::new(state)
    }

    fn browser(path: &str) -> test::TestRequest {
        test::TestRequest::default()
            .uri(path)
            .peer_addr("127.0.0.1:44321".parse().unwrap())
            .insert_header(("Host", "127.0.0.1:18032"))
            .insert_header(("Origin", SITE))
    }

    #[actix_web::test]
    async fn browser_pair_reconnect_revoke() {
        let state = setup(true);
        let app = test::init_service(
            App::new()
                .wrap(cors::cors(state.clone()))
                .app_data(web::Data::new(state.clone()))
                .configure(routes),
        )
        .await;
        let preflight = browser("/v2/pairings")
            .method(actix_web::http::Method::OPTIONS)
            .insert_header(("Access-Control-Request-Method", "POST"))
            .insert_header(("Access-Control-Request-Headers", "content-type"))
            .to_request();
        let response = test::call_service(&app, preflight).await;
        assert!(response.status().is_success());
        assert_eq!(response.headers().get("access-control-allow-origin").unwrap(), SITE);
        let discovery: serde_json::Value =
            test::call_and_read_body_json(&app, browser("/v2/capabilities").to_request()).await;
        let submit = || {
            browser("/v2/pairings")
                .method(actix_web::http::Method::POST)
                .set_json(json!({"challenge":discovery["challenge"]}))
                .to_request()
        };
        let paired: serde_json::Value = test::call_and_read_body_json(&app, submit()).await;
        let secret = paired["access_token"].as_str().unwrap();
        assert_eq!(test::call_service(&app, submit()).await.status(), 403);
        let config = state.config.get();
        assert!(config.tokens.is_empty() && config.allowed_origins.is_empty());
        assert!(!serde_json::to_string(&config).unwrap().contains(secret));
        let access = || browser("/v2/printers").insert_header(("Authorization", format!("Bearer {secret}")));
        for _ in 0..2 {
            assert_eq!(test::call_service(&app, access().to_request()).await.status(), 200);
        }
        for bad in [
            access().insert_header(("Origin", "http://localhost:5174")),
            access().peer_addr("192.168.1.8:1500".parse().unwrap()),
            access().insert_header(("Host", "fake.example:18032")),
            access().uri("/presets"),
        ] {
            assert!(!test::call_service(&app, bad.to_request()).await.status().is_success());
        }
        let logged = access().to_srv_request();
        let (entry, _) = super::super::api_access::request_entry(&logged, &state);
        assert_eq!(entry.auth, "recognized-token");
        assert!(!serde_json::to_string(&entry).unwrap().contains(secret));

        // Exercise authorization even when the legacy CORS policy permits every site.
        state
            .config
            .update(&mut |cfg| {
                cfg.allowed_origins = vec!["*".into()];
                Ok(())
            })
            .unwrap();
        assert_eq!(
            test::call_service(
                &app,
                access().insert_header(("Origin", "http://localhost:5174")).to_request()
            )
            .await
            .status(),
            401
        );
        assert_eq!(
            test::call_service(&app, access().uri("/list-printer").to_request())
                .await
                .status(),
            401
        );
        pairing::revoke(&state, SITE).unwrap();
        assert!(!test::call_service(&app, access().to_request())
            .await
            .status()
            .is_success());
        assert!(state.config.get().paired_apps.is_empty());
    }

    #[actix_web::test]
    async fn pairing_does_not_replace_manual_access_or_accept_credentials_without_origin() {
        let state = setup(true);
        let manual = crate::application::token_service::create(&state, "Server").unwrap();
        let paired = pairing::grant(&state, SITE).unwrap();
        let app = test::init_service(App::new().app_data(web::Data::new(state.clone())).configure(routes)).await;
        let query = |secret: &str| {
            test::TestRequest::get()
                .uri("/v2/printers")
                .peer_addr("127.0.0.1:8888".parse().unwrap())
                .insert_header(("Host", "localhost:18032"))
                .insert_header(("Authorization", format!("Bearer {secret}")))
                .to_request()
        };
        assert_eq!(test::call_service(&app, query(&paired)).await.status(), 403);
        pairing::revoke(&state, SITE).unwrap();
        assert_eq!(test::call_service(&app, query(&manual.token)).await.status(), 200);
    }

    #[actix_web::test]
    async fn denial_and_mismatched_challenges_grant_nothing() {
        let state = setup(false);
        let app = test::init_service(App::new().app_data(web::Data::new(state.clone())).configure(routes)).await;
        for origin in [
            "null",
            "*",
            "http://example.com",
            "https://example.com/path",
            "https://user@example.com",
            "https://example.com:99999",
        ] {
            assert!(!valid_origin(origin));
        }
        let post = |origin, challenge| {
            browser("/v2/pairings")
                .method(actix_web::http::Method::POST)
                .insert_header(("Origin", origin))
                .set_json(json!({"challenge":challenge}))
        };
        let nonce = state.pairing.challenge(SITE).unwrap();
        let lan = post(SITE, nonce.clone()).peer_addr("10.0.0.2:9000".parse().unwrap());
        assert_eq!(test::call_service(&app, lan.to_request()).await.status(), 403);
        for origin in ["http://localhost:5174", SITE] {
            let body: serde_json::Value =
                test::call_and_read_body_json(&app, post(origin, nonce.clone()).to_request()).await;
            assert_eq!(body["code"], "invalid_challenge");
        }
        let denied: serde_json::Value =
            test::call_and_read_body_json(&app, post(SITE, state.pairing.challenge(SITE).unwrap()).to_request()).await;
        assert_eq!(denied["code"], "pairing_denied");
        assert!(state.config.get().paired_apps.is_empty());
        let repeated = post(SITE, state.pairing.challenge(SITE).unwrap()).to_request();
        assert_eq!(test::call_service(&app, repeated).await.status(), 429);
    }
}
