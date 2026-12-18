use super::dto::State;
use super::pairing::{app_scope, error};
use crate::application::pairing::{Consent, CONSENT_TIMEOUT};
use crate::application::revisions::{Error, Revision};
use actix_web::{http::StatusCode, web, HttpRequest, HttpResponse};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Registration {
    design: serde_json::Value,
}

pub(super) fn failure(err: Error) -> HttpResponse {
    use StatusCode as S;
    match err {
        Error::Invalid(message) => error(S::UNPROCESSABLE_ENTITY, "validation_failed", &message),
        Error::HashMismatch => error(
            S::UNPROCESSABLE_ENTITY,
            "revision_mismatch",
            "Hash the canonical design object, not the bundle.",
        ),
        Error::Missing => error(S::NOT_FOUND, "preset_missing", "Register the requested design first."),
        Error::Storage => error(
            S::INTERNAL_SERVER_ERROR,
            "preset_storage_failed",
            "Check the local preset store.",
        ),
        Error::Limit => error(
            S::INSUFFICIENT_STORAGE,
            "preset_storage_full",
            "The local revision store is full.",
        ),
        Error::Changed | Error::Confirm { .. } => error(
            S::CONFLICT,
            "preset_changed",
            "The active design changed. Check it before retrying.",
        ),
    }
}

pub(super) async fn list(req: HttpRequest, state: State) -> HttpResponse {
    let app = match app_scope(&req, &state) {
        Ok(app) => app,
        Err(response) => return response,
    };
    match state.revisions.list(&app) {
        Ok(items) => HttpResponse::Ok().json(items),
        Err(err) => failure(err),
    }
}

pub(super) async fn register(
    req: HttpRequest,
    state: State,
    path: web::Path<(String, String)>,
    body: Result<web::Json<Registration>, actix_web::Error>,
) -> HttpResponse {
    let app = match app_scope(&req, &state) {
        Ok(app) => app,
        Err(response) => return response,
    };
    let (name, hash) = path.into_inner();
    let Ok(body) = body else {
        return failure(Error::Invalid(
            "Send a JSON object containing only design (up to 5 MiB).".into(),
        ));
    };
    let store = state.clone();
    let scope = app.clone();
    let key = name.clone();
    let result = web::block(move || {
        let revision = Revision::verified(&key, &hash, body.into_inner().design)?;
        Ok((store.revisions.register(&scope, &key, &revision, None), revision))
    })
    .await;
    let (result, revision) = match result {
        Ok(Ok(parts)) => parts,
        Ok(Err(err)) => return failure(err),
        Err(_) => return failure(Error::Storage),
    };
    let (current, from, to) = match result {
        Ok(reference) => return HttpResponse::Ok().json(reference),
        Err(Error::Confirm { current, from, to }) => (current, from, to),
        Err(err) => return failure(err),
    };
    let Ok(reply) = state.pairing.confirm(Consent::Media {
        app: &app,
        name: &name,
        from: &from,
        to: &to,
    }) else {
        return error(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limited",
            "Wait before requesting a media change.",
        );
    };
    if !matches!(actix_web::rt::time::timeout(CONSENT_TIMEOUT, reply).await, Ok(Ok(true))) {
        return error(
            StatusCode::FORBIDDEN,
            "media_change_denied",
            "The operator did not approve the new media.",
        );
    }
    if let Err(response) = app_scope(&req, &state) {
        return response;
    }
    match web::block(move || state.revisions.register(&app, &name, &revision, Some(&current))).await {
        Ok(Ok(reference)) => HttpResponse::Ok().json(reference),
        Ok(Err(err)) => failure(err),
        Err(_) => failure(Error::Storage),
    }
}

#[cfg(test)]
mod tests;
