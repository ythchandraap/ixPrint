use super::{
    dto::{State, MAX_JSON_BYTES, MAX_UPLOAD_BYTES, PDF_HEADER_WINDOW},
    pairing::{app_scope, error},
};
use crate::application::{
    physical_jobs::{self, Error, Input, Outcome, Upload},
    ports::JobLookup,
    simulation::Failure,
};
use actix_multipart::Multipart;
use actix_web::{http::StatusCode, web, HttpMessage, HttpRequest, HttpResponse};
use futures::StreamExt;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::io::Write;

fn key(req: &HttpRequest) -> Result<String, HttpResponse> {
    let mut values = req.headers().get_all("idempotency-key");
    let value = values.next().and_then(|v| v.to_str().ok()).unwrap_or("");
    if values.next().is_some() || !(1..=128).contains(&value.len()) || !value.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_key",
            "Send one Idempotency-Key of 1 to 128 visible ASCII characters. Reuse it for the same action.",
        ));
    }
    Ok(value.into())
}

fn respond(result: Result<Outcome, Error>, post: bool) -> HttpResponse {
    match result {
        Ok(job) => {
            let mut body = json!({"job_id": job.id, "status": job.status, "replayed": job.replayed});
            if let Some(printer) = job.printer {
                body["printer"] = json!(printer);
            }
            let status = if post && job.status == "processing" {
                StatusCode::ACCEPTED
            } else {
                StatusCode::OK
            };
            HttpResponse::build(status)
                .insert_header(("Cache-Control", "no-store"))
                .json(body)
        }
        Err(Error::UnsafeFallback) => error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "unsafe_fallback",
            "Check printer availability, PDF page size and page count. No job was submitted.",
        ),
        Err(Error::Expired) => error(
            StatusCode::CONFLICT,
            "outcome_unknown",
            "This key expired. Check History before creating a new print action.",
        ),
        Err(Error::Conflict) => error(
            StatusCode::CONFLICT,
            "idempotency_conflict",
            "This key belongs to different input. Check the original job before printing again.",
        ),
        Err(Error::Unknown(id)) => HttpResponse::Conflict().json(json!({
            "code": "outcome_unknown", "job_id": id,
            "message": crate::domain::job::UNKNOWN_OUTCOME_MESSAGE
        })),
        Err(Error::Missing) => error(
            StatusCode::NOT_FOUND,
            "job_not_found",
            "No matching job. Check History before deciding to print again.",
        ),
        Err(Error::Failed(id)) => HttpResponse::UnprocessableEntity().json(json!({
            "code": "job_failed", "job_id": id,
            "message": "Check the local printer, paper and document in History before starting a new job."
        })),
        Err(Error::Validation(Failure::Preset(e))) => super::revisions::failure(e),
        Err(Error::Validation(Failure::Invalid(fields))) => HttpResponse::UnprocessableEntity().json(json!({
            "code": "validation_failed", "message": "Correct the listed fields.", "fields": fields
        })),
        Err(Error::Busy) => error(
            StatusCode::TOO_MANY_REQUESTS,
            "rate_limited",
            "Wait for a previous request to finish.",
        ),
        Err(Error::Unavailable) => error(
            StatusCode::SERVICE_UNAVAILABLE,
            "job_unavailable",
            "Check History and look up the same key before attempting another print.",
        ),
        Err(_) => error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation_failed",
            "Send a preset and data or a PDF with optional metadata. Choose a local printer or configure a default.",
        ),
    }
}

pub(super) async fn lookup(req: HttpRequest, state: State) -> HttpResponse {
    let app = match app_scope(&req, &state) {
        Ok(v) => v,
        Err(e) => return e,
    };
    let id = req.match_info().get("id").map(str::to_owned);
    let key = if id.is_none() {
        match key(&req) {
            Ok(v) => v,
            Err(e) => return e,
        }
    } else {
        String::new()
    };
    let result = web::block(move || {
        let query = id.as_deref().map(JobLookup::Id).unwrap_or(JobLookup::Key(&key));
        physical_jobs::lookup(&state, &app, query)
    })
    .await;
    respond(result.unwrap_or(Err(Error::Unavailable)), false)
}

pub(super) async fn submit(req: HttpRequest, state: State, payload: web::Payload) -> HttpResponse {
    let app = match app_scope(&req, &state) {
        Ok(v) => v,
        Err(e) => return e,
    };
    let key = match key(&req) {
        Ok(v) => v,
        Err(e) => return e,
    };
    let Some(upload_guard) = state.in_flight.acquire(&app) else {
        return respond(Err(Error::Busy), true);
    };
    let input = match req.content_type() {
        "application/json" => payload
            .to_bytes_limited(MAX_JSON_BYTES)
            .await
            .ok()
            .and_then(Result::ok)
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .map(Input::Label)
            .ok_or(Error::Invalid),
        "multipart/form-data" => multipart(Multipart::new(req.headers(), payload), &state).await,
        _ => {
            return error(
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "unsupported_media_type",
                "Use application/json or multipart/form-data.",
            )
        }
    };
    let input = match input {
        Ok(v) => v,
        Err(e) => return respond(Err(e), true),
    };
    drop(upload_guard);
    let result = web::block(move || physical_jobs::submit(&state, &app, &key, input)).await;
    respond(result.unwrap_or(Err(Error::Unavailable)), true)
}

async fn multipart(mut parts: Multipart, state: &State) -> Result<Input, Error> {
    let mut pdf = None;
    let mut metadata: Option<Value> = None;
    while let Some(part) = parts.next().await {
        let mut field = part.map_err(|_| Error::Invalid)?;
        match field.name() {
            Some("metadata") if metadata.is_none() => {
                let bytes = field
                    .bytes(MAX_JSON_BYTES)
                    .await
                    .map_err(|_| Error::Invalid)?
                    .map_err(|_| Error::Invalid)?;
                metadata = Some(serde_json::from_slice(&bytes).map_err(|_| Error::Invalid)?);
            }
            Some("file") if pdf.is_none() => {
                std::fs::create_dir_all(&state.jobs_dir).map_err(|_| Error::Unavailable)?;
                let path = state.jobs_dir.join(format!("{}.pdf", uuid::Uuid::new_v4()));
                let mut options = std::fs::OpenOptions::new();
                options.create_new(true).write(true);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt;
                    options.mode(0o600);
                }
                let mut file = options.open(&path).map_err(|_| Error::Unavailable)?;
                let upload = Upload(path);
                let mut size = 0;
                let mut hash = Sha256::new();
                let mut head = Vec::new();
                while let Some(chunk) = field.next().await {
                    let bytes = chunk.map_err(|_| Error::Invalid)?;
                    size += bytes.len();
                    if size > MAX_UPLOAD_BYTES {
                        return Err(Error::Invalid);
                    }
                    head.extend_from_slice(&bytes[..bytes.len().min(PDF_HEADER_WINDOW - head.len())]);
                    hash.update(&bytes);
                    file.write_all(&bytes).map_err(|_| Error::Unavailable)?;
                }
                if !head.windows(5).any(|w| w == b"%PDF-") {
                    return Err(Error::Invalid);
                }
                pdf = Some((upload, format!("{:x}", hash.finalize())));
            }
            _ => return Err(Error::Invalid),
        }
    }
    let (file, digest) = pdf.ok_or(Error::Invalid)?;
    Ok(Input::Pdf(file, digest, metadata.unwrap_or_else(|| json!({}))))
}
