use super::dto::State;
use super::pairing::{app_scope, error};
use crate::application::simulation::{Failure, Input, Simulation};
use actix_web::{http::StatusCode, web, HttpRequest, HttpResponse};
use serde_json::json;

type Body = Result<web::Json<Input>, actix_web::Error>;

pub(super) async fn preflight(req: HttpRequest, state: State, body: Body) -> HttpResponse {
    simulate(req, state, body, false).await
}

pub(super) async fn preview(req: HttpRequest, state: State, body: Body) -> HttpResponse {
    simulate(req, state, body, true).await
}

enum Output {
    Report(serde_json::Value),
    Pdf(Vec<u8>),
}

async fn simulate(req: HttpRequest, state: State, body: Body, render: bool) -> HttpResponse {
    let app = match app_scope(&req, &state) {
        Ok(scope) => scope,
        Err(response) => return response,
    };
    let Ok(body) = body else {
        return error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "validation_failed",
            "Send JSON with preset and data, up to 5 MiB.",
        );
    };
    let result = web::block(move || {
        let _guard = state.in_flight.acquire(&app)?;
        Some(
            Simulation::prepare(&state.revisions, &app, body.into_inner()).and_then(|sim| {
                if render {
                    sim.render(state.pdf_engine.as_ref()).map(Output::Pdf)
                } else {
                    Ok(Output::Report(json!({
                        "preset":sim.reference.preset, "revision":sim.reference.revision,
                        "records":sim.records(), "media":sim.media, "printer":sim.printer
                    })))
                }
            }),
        )
    })
    .await;
    let response = match result {
        Ok(Some(value)) => value,
        Ok(None) => {
            return error(
                StatusCode::TOO_MANY_REQUESTS,
                "rate_limited",
                "Wait for a previous preview to finish.",
            )
        }
        Err(_) => {
            return error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "simulation_failed",
                "Could not process the simulation.",
            )
        }
    };
    match response {
        Ok(Output::Report(report)) => HttpResponse::Ok().json(report),
        Ok(Output::Pdf(bytes)) => HttpResponse::Ok()
            .content_type("application/pdf")
            .insert_header(("Content-Disposition", "inline; filename=\"ixprint-preview.pdf\""))
            .body(bytes),
        Err(Failure::Preset(err)) => super::revisions::failure(err),
        Err(Failure::Invalid(fields)) => HttpResponse::UnprocessableEntity().json(json!({
            "code":"validation_failed", "message":"Correct the listed fields before previewing.", "fields":fields
        })),
        Err(Failure::Unavailable) => error(
            StatusCode::SERVICE_UNAVAILABLE,
            "simulation_unavailable",
            "PDF rendering is unavailable. Check the PDF engine in ix.print.",
        ),
        Err(Failure::Render) => error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "render_failed",
            "Check the design and supplied values. No job was submitted.",
        ),
    }
}
