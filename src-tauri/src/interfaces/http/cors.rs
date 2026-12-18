use crate::application::state::AppState;
use actix_cors::Cors;
use std::sync::Arc;

pub(super) fn cors(state: Arc<AppState>) -> Cors {
    Cors::default()
        .allowed_origin_fn(move |origin, head| {
            let Ok(origin) = origin.to_str() else { return false };
            let registration = head.uri.path().strip_prefix("/v2/presets/").is_some_and(|path| {
                let mut parts = path.split('/');
                matches!((parts.next(), parts.next(), parts.next(), parts.next()),
                    (Some(name), Some("revisions"), Some(hash), None) if !name.is_empty() && !hash.is_empty())
            });
            let put = head.method == actix_web::http::Method::PUT
                || head
                    .headers()
                    .get("access-control-request-method")
                    .is_some_and(|value| value == "PUT");
            if put && !registration {
                return false;
            }
            if head.peer_addr.is_some_and(|addr| addr.ip().is_loopback())
                && super::pairing::valid_origin(origin)
                && (matches!(head.uri.path(), "/v2/capabilities" | "/v2/pairings")
                    || ((registration
                        || head.uri.path().starts_with("/v2/jobs/")
                        || head.uri.path() == "/v2/jobs"
                        || matches!(
                            head.uri.path(),
                            "/v2/printers" | "/v2/presets" | "/v2/preflight" | "/v2/preview"
                        ))
                        && state.config.get().paired_apps.contains_key(origin)))
            {
                return true;
            }
            let host = head.headers().get("host").and_then(|h| h.to_str().ok());
            if host.is_some_and(|h| origin.eq_ignore_ascii_case(&format!("http://{}", h))) {
                return true;
            }
            let origin = origin.to_ascii_lowercase();
            state
                .config
                .get()
                .allowed_origins
                .iter()
                .any(|o| o == crate::domain::settings_config::ANY_ORIGIN || *o == origin)
        })
        .allowed_methods(["GET", "POST", "PUT"])
        .allow_any_header()
        .max_age(600)
        .block_on_origin_mismatch(true)
}
