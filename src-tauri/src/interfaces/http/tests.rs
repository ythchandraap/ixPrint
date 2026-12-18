use super::*;
use crate::application::ports::{HistoryRepository, PdfEngine, PrinterGateway, RemoteGateway};
use crate::application::state::test_support::state;
use crate::domain::layout::{LayoutResult, Sheet};
use crate::domain::printer::{Capabilities, DeviceOptions, JobState, JobStatus, Printer, PrinterQueue};
use crate::domain::remote::{Remote, RemoteError, RemotePrintResult, SharedPresetListing};
use crate::domain::settings::{JobSettings, PrintSettings};
use crate::domain::template::{Record, Template};
use crate::infrastructure::persistence::history_store::History;
use actix_web::test;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

struct CountingPrinter(Arc<AtomicUsize>, Option<&'static str>);

impl PrinterGateway for CountingPrinter {
    fn list_printers(&self) -> Vec<Printer> {
        let Some(name) = self.1 else { return Vec::new() };
        vec![Printer {
            name: name.into(),
            status: "Ready".into(),
            message: None,
            shared: String::new(),
            os_default: false,
        }]
    }
    fn os_default_printer(&self) -> Option<String> {
        None
    }
    fn capabilities(&self, _: &str) -> Result<Capabilities, String> {
        Ok(Capabilities {
            papers: vec![crate::domain::printer::PaperInfo {
                name: "A4".into(),
                width_mm: 210.0,
                height_mm: 297.0,
            }],
            max_width_mm: Some(210.0),
            max_height_mm: Some(297.0),
            ..Default::default()
        })
    }
    fn default_paper_mm(&self, _: &str) -> (f32, f32) {
        (210.0, 297.0)
    }
    fn print(&self, _: &str, _: &Path, _: &[Sheet], _: &DeviceOptions) -> Result<Option<String>, String> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(Some("spooler-job-1".into()))
    }
    fn queue(&self, _: &str) -> Result<PrinterQueue, String> {
        unreachable!()
    }
    fn job_status(&self, _: &str, _: &str) -> Result<JobStatus, String> {
        Ok(JobStatus {
            state: JobState::Queued,
            position: Some(1),
            ahead: Some(0),
            message: None,
            printer_status: "Ready".into(),
            printer_message: None,
        })
    }
}

struct TestPdf;

impl PdfEngine for TestPdf {
    fn engine_status(&self) -> Result<(), String> {
        Ok(())
    }
    fn build_layout(&self, _: &Path, output: &Path, _: &JobSettings, _: (f32, f32)) -> Result<LayoutResult, String> {
        write_test_pdf(output)?;
        Ok(LayoutResult {
            sheets: vec![Sheet {
                width_pt: 72.0,
                height_pt: 72.0,
            }],
        })
    }
    fn render_template(&self, path: &Path, _: &Template, _: &[Record], _: &Record) -> Result<(), String> {
        write_test_pdf(path)
    }
    fn pages_png(
        &self,
        _: &Template,
        _: &[Record],
        _: &Record,
        _: usize,
        _: f32,
    ) -> Result<(Vec<Vec<u8>>, usize), String> {
        unreachable!()
    }
    fn preview_png(&self, _: &Template, _: &Record, _: f32) -> Result<Vec<u8>, String> {
        unreachable!()
    }
    fn render_page_png(&self, _: &Path, _: usize, _: f32) -> Result<Vec<u8>, String> {
        unreachable!()
    }
    fn page_sizes(&self, _: &Path) -> Result<Vec<crate::domain::incoming_job::PageMedia>, String> {
        Ok(vec![crate::domain::incoming_job::PageMedia {
            width_pt: 595.28,
            height_pt: 841.89,
        }])
    }
    fn page_count(&self, _: &Path) -> Result<usize, String> {
        Ok(1)
    }
    fn test_page(&self, path: &Path, _: f32, _: f32, _: &[String], _: u32) -> Result<(), String> {
        write_test_pdf(path)
    }
    fn remove_generated_file(&self, path: &Path) {
        let _ = std::fs::remove_file(path);
    }
}

fn write_test_pdf(path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    std::fs::write(path, b"%PDF-test-double").map_err(|error| error.to_string())
}

struct UnknownRemote(Arc<AtomicUsize>);

impl RemoteGateway for UnknownRemote {
    fn shared_presets(&self, _: &Remote) -> Result<SharedPresetListing, RemoteError> {
        unreachable!()
    }
    fn fetch_shared_preset(&self, _: &Remote, _: &str) -> Result<Vec<u8>, RemoteError> {
        unreachable!()
    }
    fn fetch_printers(&self, _: &Remote) -> Result<Vec<Printer>, RemoteError> {
        unreachable!()
    }
    fn capabilities(&self, _: &Remote, _: &str) -> Result<Capabilities, RemoteError> {
        unreachable!()
    }
    fn queue(&self, _: &Remote, _: &str) -> Result<PrinterQueue, RemoteError> {
        unreachable!()
    }
    fn job_status(&self, _: &Remote, _: &str) -> Result<serde_json::Value, RemoteError> {
        unreachable!()
    }
    fn print_pdf(
        &self,
        _: &Remote,
        _: &Path,
        _: &str,
        _: &PrintSettings,
        _: &str,
    ) -> Result<RemotePrintResult, RemoteError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Err(RemoteError::OutcomeUnknown("remote response was lost".into()))
    }
    fn test_page(&self, _: &Remote, _: u32, _: &PrintSettings, _: &str) -> Result<RemotePrintResult, RemoteError> {
        unreachable!()
    }
}

#[actix_web::test]
async fn contract_all_routes_registered() {
    let app = test::init_service(App::new().app_data(web::Data::new(state())).configure(routes)).await;

    let routes = [
        ("GET", "/"),
        ("GET", "/docs"),
        ("GET", "/list-printer"),
        ("GET", "/printer-capabilities"),
        ("GET", "/queue"),
        ("GET", "/job-status"),
        ("GET", "/presets"),
        ("GET", "/presets/export"),
        ("GET", "/presets/shared"),
        ("GET", "/presets/shared/export?name=test"),
        ("POST", "/print"),
        ("POST", "/preflight"),
        ("POST", "/test-page"),
        ("GET", "/templates"),
        ("POST", "/print-template"),
    ];

    for (method, path) in routes {
        let request = match method {
            "GET" => test::TestRequest::get().uri(path).to_request(),
            "POST" => test::TestRequest::post().uri(path).to_request(),
            _ => unreachable!(),
        };
        let response = test::call_service(&app, request).await;
        assert_ne!(
            response.status(),
            actix_web::http::StatusCode::NOT_FOUND,
            "{method} {path}"
        );
    }
}

#[actix_web::test]
async fn shared_preset_listing_requires_bearer_and_only_returns_shared_metadata() {
    let state = state();
    let (token, stored) = crate::domain::auth::generate("test receiver").unwrap();
    let token_id = stored.id.clone();
    state
        .config
        .update(&mut |config| {
            config.require_token = false;
            config.tokens.push(stored.clone());
            config.presets.insert("Struk".into(), Default::default());
            config.presets.insert("Label".into(), Default::default());
            config.preset_drafts.insert("Draft".into(), Default::default());
            config.shared_presets.extend(["Struk".into(), "Label".into()]);
            Ok(())
        })
        .unwrap();
    let app = test::init_service(App::new().app_data(web::Data::new(state.clone())).configure(routes)).await;
    let unauthenticated = test::call_service(&app, test::TestRequest::get().uri("/presets/shared").to_request()).await;
    assert_eq!(unauthenticated.status().as_u16(), 401);
    let query_token = test::call_service(
        &app,
        test::TestRequest::get()
            .uri(&format!("/presets/shared?token={}", token))
            .to_request(),
    )
    .await;
    assert_eq!(query_token.status().as_u16(), 401);
    let alternate_header = test::call_service(
        &app,
        test::TestRequest::get()
            .uri("/presets/shared")
            .insert_header(("X-Api-Token", token.as_str()))
            .to_request(),
    )
    .await;
    assert_eq!(alternate_header.status().as_u16(), 401);
    let bearer = format!("Bearer {}", token);
    let disabled = test::call_service(
        &app,
        test::TestRequest::get()
            .uri("/presets/shared")
            .insert_header(("Authorization", bearer.as_str()))
            .to_request(),
    )
    .await;
    assert_eq!(disabled.status().as_u16(), 403);
    let body: serde_json::Value = test::read_body_json(disabled).await;
    assert_eq!(body["message"], "Shared preset listing is disabled");

    state
        .config
        .update(&mut |config| {
            config.preset_list_endpoint_enabled = true;
            Ok(())
        })
        .unwrap();
    let response = test::call_service(
        &app,
        test::TestRequest::get()
            .uri("/presets/shared")
            .insert_header(("Authorization", bearer.as_str()))
            .to_request(),
    )
    .await;
    assert_eq!(response.status().as_u16(), 200);
    let body: serde_json::Value = test::read_body_json(response).await;
    assert_eq!(
        body,
        serde_json::json!({
            "presets": [
                {"name": "Label", "has_design": false},
                {"name": "Struk", "has_design": false}
            ]
        })
    );
    assert!(state.token_usage.snapshot().contains_key(&token_id));
}

#[actix_web::test]
async fn shared_preset_export_is_one_published_shared_preset_without_defaults() {
    let state = state();
    let (token, stored) = crate::domain::auth::generate("test receiver").unwrap();
    state
        .config
        .update(&mut |config| {
            config.require_token = false;
            config.tokens.push(stored.clone());
            config.default_printer = Some("Local printer".into());
            config.presets.insert("Shared".into(), Default::default());
            config.presets.insert("Private".into(), Default::default());
            config.default_preset = Some("Private".into());
            config.preset_drafts.insert("Shared".into(), Default::default());
            config.preset_previous.insert("Shared".into(), Default::default());
            config.shared_presets.insert("Shared".into());
            Ok(())
        })
        .unwrap();
    let app = test::init_service(App::new().app_data(web::Data::new(state.clone())).configure(routes)).await;
    let bearer = format!("Bearer {}", token);
    for uri in [
        "/presets/shared/export?name=missing",
        "/presets/shared/export?name=Private",
    ] {
        let response = test::call_service(
            &app,
            test::TestRequest::get()
                .uri(uri)
                .insert_header(("Authorization", bearer.as_str()))
                .to_request(),
        )
        .await;
        assert_eq!(response.status().as_u16(), 404);
        let body: serde_json::Value = test::read_body_json(response).await;
        assert_eq!(body["message"], "Preset is not available");
    }
    let invalid = test::call_service(
        &app,
        test::TestRequest::get()
            .uri("/presets/shared/export?name=%20")
            .insert_header(("Authorization", bearer.as_str()))
            .to_request(),
    )
    .await;
    assert_eq!(invalid.status().as_u16(), 400);
    let no_token = test::call_service(
        &app,
        test::TestRequest::get()
            .uri("/presets/shared/export?name=Shared")
            .to_request(),
    )
    .await;
    assert_eq!(no_token.status().as_u16(), 401);

    let response = test::call_service(
        &app,
        test::TestRequest::get()
            .uri("/presets/shared/export?name=Shared")
            .insert_header(("Authorization", bearer.as_str()))
            .to_request(),
    )
    .await;
    assert_eq!(response.status().as_u16(), 200);
    let body_bytes = test::read_body(response).await;
    let repeated = test::call_service(
        &app,
        test::TestRequest::get()
            .uri("/presets/shared/export?name=Shared")
            .insert_header(("Authorization", bearer.as_str()))
            .to_request(),
    )
    .await;
    assert_eq!(repeated.status().as_u16(), 200);
    assert_eq!(body_bytes, test::read_body(repeated).await);
    let body: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(body["format"], "ixprint-presets");
    assert_eq!(body["exported_at"], "");
    assert_eq!(body["presets"].as_object().unwrap().len(), 1);
    assert!(body["presets"].get("Shared").is_some());
    assert!(body["default_printer"].is_null());
    assert!(body["default_preset"].is_null());
    assert!(body["presets"].get("Private").is_none());
    assert!(body["presets"].get("Draft").is_none());
}

#[actix_web::test]
async fn preflight_validates_required_data_without_sending_a_job() {
    let state = state();
    let design: crate::domain::template::Template = serde_json::from_value(serde_json::json!({
        "width_mm": 50, "height_mm": 30,
        "required_fields": ["sku"],
        "elements": [{"type":"text", "x":1, "y":1, "w":40, "h":8, "text":"{{sku}}"}]
    }))
    .unwrap();
    state
        .config
        .update(&mut |config| {
            config.presets.insert(
                "label".into(),
                crate::domain::preset::Preset {
                    settings: Default::default(),
                    design: Some(design.clone()),
                },
            );
            Ok(())
        })
        .unwrap();
    let app = test::init_service(App::new().app_data(web::Data::new(state.clone())).configure(routes)).await;
    let request = test::TestRequest::post()
        .uri("/preflight")
        .insert_header(("Content-Type", "application/json"))
        .set_payload(r#"{"preset":"label","data":[{}]}"#)
        .to_request();
    let response = test::call_service(&app, request).await;
    assert_eq!(response.status().as_u16(), 200);
    let report: serde_json::Value = test::read_body_json(response).await;
    assert_eq!(report["valid"], false);
    assert_eq!(report["records"], 1);
    assert_eq!(report["required_fields"][0], "sku");
    let request = test::TestRequest::post()
        .uri("/preflight")
        .set_json(serde_json::json!({"preset":"label","data":{"sku":"A"},"settings":{"printer":"Missing"}}))
        .to_request();
    let report: serde_json::Value = test::call_and_read_body_json(&app, request).await;
    assert_eq!(report["valid"], false);
    assert!(report["errors"][0].as_str().unwrap().contains("Missing"));
    assert!(state.history.days().is_empty());
}

#[actix_web::test]
async fn idempotency_key_replays_failure_and_rejects_changed_content() {
    let state = state();
    let app = test::init_service(App::new().app_data(web::Data::new(state.clone())).configure(routes)).await;
    let peer: std::net::SocketAddr = "127.0.0.1:4000".parse().unwrap();
    let send = |body: &'static str| {
        test::TestRequest::post()
            .uri("/print")
            .peer_addr(peer)
            .insert_header(("Content-Type", "application/json"))
            .insert_header(("Idempotency-Key", "order-123"))
            .set_payload(body)
            .to_request()
    };
    let first = test::call_service(&app, send(r#"{"preset":"missing","data":{"sku":"A"}}"#)).await;
    assert_eq!(first.status().as_u16(), 400);
    let second = test::call_service(&app, send(r#"{"preset":"missing","data":{"sku":"A"}}"#)).await;
    assert_eq!(second.status().as_u16(), 400);
    let repeated: serde_json::Value = test::read_body_json(second).await;
    assert!(repeated["message"]
        .as_str()
        .unwrap()
        .contains("Original request failed"));
    let changed = test::call_service(&app, send(r#"{"preset":"missing","data":{"sku":"B"}}"#)).await;
    assert_eq!(changed.status().as_u16(), 409);
    let changed_settings = test::call_service(
        &app,
        send(r#"{"preset":"missing","data":{"sku":"A"},"settings":{"copies":2}}"#),
    )
    .await;
    assert_eq!(changed_settings.status().as_u16(), 409);
    assert_eq!(state.history.days()[0].total, 1);
}

#[actix_web::test]
async fn idempotent_success_replays_without_a_second_printer_submission() {
    let state = state();
    let printer_calls = Arc::new(AtomicUsize::new(0));
    let mut owned_state = Arc::try_unwrap(state).ok().unwrap();
    owned_state.printer_gateway = Arc::new(CountingPrinter(printer_calls.clone(), Some("Office")));
    owned_state.pdf_engine = Arc::new(TestPdf);
    let state = Arc::new(owned_state);
    let design: Template = serde_json::from_value(serde_json::json!({
        "width_mm": 60,
        "height_mm": 40,
        "sample": {"sku": "sample"},
        "required_fields": ["sku"],
        "elements": [{"type":"text", "x":1, "y":1, "w":40, "h":8, "text":"{{sku}}"}]
    }))
    .unwrap();
    state
        .config
        .update(&mut |config| {
            config.presets.insert(
                "label".into(),
                crate::domain::preset::Preset {
                    settings: PrintSettings::default(),
                    design: Some(design.clone()),
                },
            );
            Ok(())
        })
        .unwrap();
    let app = test::init_service(App::new().app_data(web::Data::new(state.clone())).configure(routes)).await;
    let fixtures: serde_json::Value =
        serde_json::from_str(include_str!("../../../../docs/integrations/http-fixtures.json")).unwrap();
    let unsupported = test::TestRequest::post()
        .uri("/print")
        .set_json(&fixtures["v2"]["request"])
        .to_request();
    let rejected = test::call_service(&app, unsupported).await;
    assert_eq!(rejected.status().as_u16(), 400);
    assert_eq!(printer_calls.load(Ordering::SeqCst), 0);

    let legacy = &fixtures["legacy"];
    let send = || {
        test::TestRequest::post()
            .uri("/print")
            .insert_header(("Content-Type", "application/json"))
            .insert_header(("Idempotency-Key", "logical-label-123"))
            .set_json(&legacy["request"])
            .to_request()
    };
    let check = test::TestRequest::post()
        .uri("/preflight")
        .set_json(&legacy["request"])
        .to_request();
    let report: serde_json::Value = test::call_and_read_body_json(&app, check).await;
    assert_eq!(report, legacy["preflight"]);
    assert_eq!(printer_calls.load(Ordering::SeqCst), 0);
    let first = test::call_service(&app, send()).await;
    assert_eq!(first.status().as_u16(), 200);
    let first: serde_json::Value = test::read_body_json(first).await;
    assert_eq!(first["replayed"], false);
    for key in legacy["submissionKeys"].as_array().unwrap() {
        assert!(first.get(key.as_str().unwrap()).is_some(), "Missing {key}");
    }

    let replay = test::call_service(&app, send()).await;
    assert_eq!(replay.status().as_u16(), 200);
    let replay: serde_json::Value = test::read_body_json(replay).await;
    assert_eq!(replay["job_id"], first["job_id"]);
    assert_eq!(replay["replayed"], true);
    assert_eq!(printer_calls.load(Ordering::SeqCst), 1);
    assert_eq!(state.history.days()[0].total, 1);
}

#[actix_web::test]
async fn ambiguous_remote_submission_returns_recoverable_409_and_never_resubmits() {
    let state = state();
    let remote_calls = Arc::new(AtomicUsize::new(0));
    let mut owned_state = Arc::try_unwrap(state).ok().unwrap();
    owned_state.remote_gateway = Arc::new(UnknownRemote(remote_calls.clone()));
    owned_state.pdf_engine = Arc::new(TestPdf);
    let state = Arc::new(owned_state);
    let design: Template = serde_json::from_value(serde_json::json!({
        "width_mm": 60,
        "height_mm": 40,
        "sample": {"sku": "sample"},
        "elements": []
    }))
    .unwrap();
    state
        .config
        .update(&mut |config| {
            config.presets.insert(
                "label".into(),
                crate::domain::preset::Preset {
                    settings: PrintSettings::default(),
                    design: Some(design.clone()),
                },
            );
            Ok(())
        })
        .unwrap();
    state
        .remotes
        .update(&mut |remotes| {
            remotes.push(Remote {
                id: "remote-id".into(),
                name: "Office".into(),
                url: "http://office.local:18032".into(),
                token: "fxp_remote-test-token".into(),
                preset: None,
                created_at: String::new(),
            });
            Ok(())
        })
        .unwrap();

    let app = test::init_service(App::new().app_data(web::Data::new(state.clone())).configure(routes)).await;
    let peer: std::net::SocketAddr = "127.0.0.1:4000".parse().unwrap();
    let send = || {
        test::TestRequest::post()
            .uri("/print")
            .peer_addr(peer)
            .insert_header(("Content-Type", "application/json"))
            .insert_header(("Idempotency-Key", "remote-label-logical-job"))
            .set_payload(r#"{"preset":"label","data":{"sku":"A"},"settings":{"printer":"Office / Label"}}"#)
            .to_request()
    };
    let first = test::call_service(&app, send()).await;
    assert_eq!(first.status().as_u16(), 409);
    let first: serde_json::Value = test::read_body_json(first).await;
    assert_eq!(first["code"], "outcome_unknown");
    assert!(first["message"].as_str().unwrap().contains("Check History"));
    let job_id = first["job_id"].as_str().unwrap();
    let entry = state.history.find(job_id).unwrap();
    assert_eq!(entry.error_code.as_deref(), Some("outcome_unknown"));

    let retry = test::call_service(&app, send()).await;
    assert_eq!(retry.status().as_u16(), 409);
    let retry: serde_json::Value = test::read_body_json(retry).await;
    assert_eq!(retry["code"], "outcome_unknown");
    assert_eq!(retry["job_id"], job_id);
    assert_eq!(remote_calls.load(Ordering::SeqCst), 1);
}

#[actix_web::test]
async fn in_flight_limit_returns_retry_after() {
    let state = state();
    let _guards: Vec<_> = (0..crate::application::security::MAX_IN_FLIGHT_PER_CLIENT)
        .map(|_| state.in_flight.acquire("ip:127.0.0.1").unwrap())
        .collect();
    let app = test::init_service(App::new().app_data(web::Data::new(state.clone())).configure(routes)).await;
    let peer: std::net::SocketAddr = "127.0.0.1:4000".parse().unwrap();
    for uri in ["/preflight", "/print", "/print-template"] {
        let request = test::TestRequest::post().uri(uri).peer_addr(peer).to_request();
        let response = test::call_service(&app, request).await;
        assert_eq!(response.status().as_u16(), 429, "{uri}");
        assert_eq!(response.headers().get("Retry-After").unwrap(), "2");
    }
    let request = test::TestRequest::post().uri("/test-page").peer_addr(peer).to_request();
    let response = test::call_service(&app, request).await;

    assert_eq!(response.status().as_u16(), 429);
    assert_eq!(response.headers().get("Retry-After").unwrap(), "2");
    let body: serde_json::Value = test::read_body_json(response).await;
    assert_eq!(
        body["message"],
        "Too many print requests in progress for this client; retry shortly"
    );
}

#[actix_web::test]
async fn json_print_validation() {
    let state = state();
    let app = test::init_service(App::new().app_data(web::Data::new(state.clone())).configure(routes)).await;
    let call = |uri: &'static str, body: &'static str| {
        let app = &app;
        async move {
            let req = test::TestRequest::post()
                .uri(uri)
                .insert_header(("Content-Type", "application/json"))
                .set_payload(body.to_string())
                .to_request();
            let resp = test::call_service(app, req).await;
            let code = resp.status().as_u16();
            let json: serde_json::Value = test::read_body_json(resp).await;
            (code, json["message"].as_str().unwrap_or_default().to_string())
        }
    };

    // A preset with a design, and one without.
    let design: crate::domain::template::Template = serde_json::from_value(serde_json::json!({
        "width_mm": 60, "height_mm": 40,
        "elements": [{ "type": "text", "x": 1, "y": 1, "w": 50, "h": 8, "text": "{{nama}} {{rm}}" }]
    }))
    .unwrap();
    state
        .config
        .update(&mut |c| {
            c.presets.insert(
                "label".into(),
                crate::domain::preset::Preset {
                    settings: Default::default(),
                    design: Some(design.clone()),
                },
            );
            c.presets.insert("a4".into(), Default::default());
            Ok(())
        })
        .unwrap();

    for (uri, body, expect) in [
        ("/print", "{not json", "JSON"),
        (
            "/print",
            r#"{"preset":"label","data":{},"nama":"extra"}"#,
            "unknown field",
        ),
        ("/print", r#"{"preset":"label","data":{"a":[1]}}"#, "data"),
        ("/print", r#"{"preset":"missing","data":{"name":"A"}}"#, "was not found"),
        ("/print", r#"{"preset":"a4","data":{"name":"A"}}"#, "No printer"),
        ("/print", r#"{"data":{"name":"A"}}"#, "No printer"),
        (
            "/print",
            r#"{"preset":"label","data":{"nama":"A"},"callback_url":"https://a.id/cb"}"#,
            "token",
        ),
        (
            "/print-template",
            r#"{"template":"missing","data":{"name":"A"}}"#,
            "was not found",
        ),
        (
            "/print-template",
            r#"{"template":"label","preset":"a4","data":{}}"#,
            "preset",
        ),
    ] {
        let (code, msg) = call(uri, body).await;
        assert_eq!(code, 400, "{} {} → {}", uri, body, msg);
        // This validation can reach preset/design checks first when the
        // test host has an OS default printer, which varies by machine.
        let expected = expect == "No printer" && msg.contains("design") || msg.contains(expect);
        assert!(expected, "{} {} → {}", uri, body, msg);
    }

    // A PDF upload without a file is still rejected as before.
    let resp = test::call_service(&app, test::TestRequest::post().uri("/print").to_request()).await;
    assert_eq!(resp.status().as_u16(), 400);

    // An upload that is not a PDF never reaches PDFium.
    let body =
        "--XX\r\nContent-Disposition: form-data; name=\"file\"; filename=\"x.pdf\"\r\n\r\nMZ not a pdf\r\n--XX--\r\n";
    let req = test::TestRequest::post()
        .uri("/print")
        .insert_header(("Content-Type", "multipart/form-data; boundary=XX"))
        .set_payload(body)
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status().as_u16(), 400);
    let json: serde_json::Value = test::read_body_json(resp).await;
    assert_eq!(json["message"], "File is not a PDF");
    assert_eq!(std::fs::read_dir(&state.jobs_dir).map(|d| d.count()).unwrap_or(0), 0);

    // Unknown printers are refused before any spooler tool runs.
    let resp = test::call_service(&app, test::TestRequest::get().uri("/queue?printer=-h").to_request()).await;
    assert_eq!(resp.status().as_u16(), 404);

    // GET /templates lists presets with a design and their fields.
    let resp = test::call_service(&app, test::TestRequest::get().uri("/templates").to_request()).await;
    let list: serde_json::Value = test::read_body_json(resp).await;
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(list[0]["name"], "label");
    assert_eq!(list[0]["fields"], serde_json::json!(["nama", "rm"]));
}

#[actix_web::test]
async fn test_page_rejects_oversized_custom_paper() {
    let state = state();
    let app = test::init_service(App::new().app_data(web::Data::new(state)).configure(routes)).await;
    let req = test::TestRequest::post()
        .uri("/test-page?paper=50000x50000mm")
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status().as_u16(), 400);
    let json: serde_json::Value = test::read_body_json(resp).await;
    assert!(json["message"].as_str().unwrap_or_default().contains("must be between"));
}

#[actix_web::test]
async fn desktop_key_only_authorizes_loopback_requests() {
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};

    let state = state();
    state
        .config
        .update(&mut |c| {
            c.require_token = true;
            Ok(())
        })
        .unwrap();
    let app = test::init_service(App::new().app_data(web::Data::new(state.clone())).configure(routes)).await;

    let local = test::TestRequest::post()
        .uri("/print")
        .peer_addr(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 4000))
        .insert_header(("X-IxPrint-Desktop", state.desktop_key.as_str()))
        .to_request();
    let local_response = test::call_service(&app, local).await;
    assert_eq!(local_response.status().as_u16(), 400); // Authorized; empty upload is rejected by /print.

    let remote = test::TestRequest::post()
        .uri("/print")
        .peer_addr(SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1)), 4000))
        .insert_header(("X-IxPrint-Desktop", state.desktop_key.as_str()))
        .to_request();
    let remote_response = test::call_service(&app, remote).await;
    assert_eq!(remote_response.status().as_u16(), 401);
}

#[actix_web::test]
async fn json_print_reports_unknown_printer_before_spooling() {
    let root = std::env::temp_dir().join(format!("ixprint-http-history-content-{}", uuid::Uuid::new_v4()));
    let mut app_state = Arc::try_unwrap(state()).ok().unwrap();
    let history = Arc::new(History::with_content_dir(
        root.join("history"),
        root.join("history-content"),
    ));
    app_state.history = history.clone();
    let state = Arc::new(app_state);
    let design: crate::domain::template::Template = serde_json::from_value(serde_json::json!({
        "width_mm": 60,
        "height_mm": 40,
        "elements": [{ "type": "text", "x": 1, "y": 1, "w": 50, "h": 8, "text": "{{name}}" }]
    }))
    .unwrap();
    state
        .config
        .update(&mut |c| {
            c.presets.insert(
                "label".into(),
                crate::domain::preset::Preset {
                    settings: Default::default(),
                    design: Some(design.clone()),
                },
            );
            Ok(())
        })
        .unwrap();
    let app = test::init_service(App::new().app_data(web::Data::new(state)).configure(routes)).await;
    let missing_printer = format!("__ixprint_missing_{}__", uuid::Uuid::new_v4());
    let payload = serde_json::json!({
        "preset": "label",
        "data": { "name": "SECRET_INPUT_VALUE" },
        "header": { "batch": "B-7" },
        "settings": { "printer": missing_printer, "copies": 1 }
    });
    let response = test::call_service(
        &app,
        test::TestRequest::post()
            .uri("/print")
            .insert_header(("Content-Type", "application/json"))
            .set_payload(payload.to_string())
            .to_request(),
    )
    .await;
    assert_eq!(response.status().as_u16(), 400);
    let body: serde_json::Value = test::read_body_json(response).await;
    assert!(body["message"].as_str().unwrap().contains("was not found"));

    let day = chrono::Local::now().format("%Y-%m-%d").to_string();
    let entry = history.read_page(&day, 1, 20, false).unwrap().entries.remove(0);
    assert_eq!(
        entry.content.as_ref().unwrap().input_kind,
        Some(crate::domain::history::HistoryInputKind::Json)
    );
    assert_eq!(history.read_input_json(&entry).unwrap(), Some(payload));
    let jsonl = std::fs::read_to_string(root.join("history").join(format!("{day}.jsonl"))).unwrap();
    assert!(!jsonl.contains("SECRET_INPUT_VALUE"));
    let _ = std::fs::remove_dir_all(root);
}

#[actix_web::test]
async fn browser_origins() {
    let state = state();
    let app = test::init_service(
        App::new()
            .wrap(crate::interfaces::http::cors::cors(state.clone()))
            .app_data(web::Data::new(state.clone()))
            .configure(routes),
    )
    .await;
    let status = |origin: &'static str| {
        let app = &app;
        async move {
            let req = test::TestRequest::get()
                .uri("/presets")
                .insert_header(("Host", "192.168.1.6:18032"))
                .insert_header(("Origin", origin))
                .to_request();
            test::call_service(app, req).await.status().as_u16()
        }
    };

    // New installs: no website allowed, except pages served here (/docs).
    assert_ne!(status("https://evil.example").await, 200);
    assert_eq!(status("http://192.168.1.6:18032").await, 200);
    // Requests without Origin (servers, curl) are not a CORS matter.
    assert_eq!(
        test::call_service(&app, test::TestRequest::get().uri("/presets").to_request())
            .await
            .status()
            .as_u16(),
        200
    );

    state
        .config
        .update(&mut |c| {
            c.allowed_origins = vec!["https://simrs.example".into()];
            Ok(())
        })
        .unwrap();
    assert_eq!(status("https://simrs.example").await, 200);
    assert_eq!(status("https://SIMRS.example").await, 200);
    assert_ne!(status("https://simrs.example.evil.test").await, 200);
    assert_ne!(status("null").await, 200);

    state
        .config
        .update(&mut |c| {
            c.allowed_origins = vec!["*".into()];
            Ok(())
        })
        .unwrap();
    assert_eq!(status("https://anything.example").await, 200);
}

#[actix_web::test]
async fn token_protection() {
    let state = state();
    let app = test::init_service(App::new().app_data(web::Data::new(state.clone())).configure(routes)).await;
    let status = |req: test::TestRequest| {
        let app = &app;
        async move { test::call_service(app, req.to_request()).await.status().as_u16() }
    };

    // Tokens optional: open, but a wrong token is still rejected.
    assert_eq!(status(test::TestRequest::get().uri("/presets")).await, 200);
    assert_eq!(
        status(
            test::TestRequest::get()
                .uri("/presets")
                .insert_header(("Authorization", "Bearer fxp_nope"))
        )
        .await,
        401
    );

    // Required with no token yet: everything is refused, with a hint to create one.
    state
        .config
        .update(&mut |c| {
            c.require_token = true;
            Ok(())
        })
        .unwrap();
    assert_eq!(status(test::TestRequest::get().uri("/presets")).await, 401);
    let (token, stored) = crate::domain::auth::generate("SIMRS").unwrap();
    let id = stored.id.clone();
    state
        .config
        .update(&mut |c| {
            c.tokens.push(stored.clone());
            c.require_token = true;
            Ok(())
        })
        .unwrap();

    // Required: every API endpoint needs it, in any of the three places.
    for uri in [
        "/presets",
        "/presets/export",
        "/list-printer",
        "/queue?printer=x",
        "/job-status?job_id=x",
    ] {
        assert_eq!(status(test::TestRequest::get().uri(uri)).await, 401, "{}", uri);
    }
    assert_eq!(status(test::TestRequest::post().uri("/print")).await, 401);
    assert_eq!(status(test::TestRequest::post().uri("/test-page")).await, 401);
    assert_eq!(status(test::TestRequest::get().uri("/templates")).await, 401);
    assert_eq!(status(test::TestRequest::post().uri("/print-template")).await, 401);
    let bearer = format!("Bearer {}", token);
    assert_eq!(
        status(
            test::TestRequest::get()
                .uri("/presets")
                .insert_header(("Authorization", bearer.as_str()))
        )
        .await,
        200
    );
    assert_eq!(
        status(
            test::TestRequest::get()
                .uri("/presets")
                .insert_header(("X-Api-Token", token.as_str()))
        )
        .await,
        200
    );
    assert_eq!(
        status(test::TestRequest::get().uri(&format!("/presets?token={}", token))).await,
        200
    );
    assert!(state.token_usage.snapshot().contains_key(&id));

    // Health check and docs stay public.
    assert_eq!(status(test::TestRequest::get().uri("/")).await, 200);
    assert_eq!(status(test::TestRequest::get().uri("/docs")).await, 200);

    // Repeated wrong tokens lock the client out, even with a valid token afterwards.
    let attacker: std::net::SocketAddr = "10.0.0.66:5000".parse().unwrap();
    for _ in 0..10 {
        let req = test::TestRequest::get()
            .uri("/presets")
            .peer_addr(attacker)
            .insert_header(("X-Api-Token", "fxp_guess"));
        assert_eq!(status(req).await, 401);
    }
    let req = test::TestRequest::get()
        .uri("/presets")
        .peer_addr(attacker)
        .insert_header(("Authorization", bearer.as_str()));
    assert_eq!(status(req).await, 429);
    let other: std::net::SocketAddr = "10.0.0.67:5000".parse().unwrap();
    let req = test::TestRequest::get()
        .uri("/presets")
        .peer_addr(other)
        .insert_header(("Authorization", bearer.as_str()));
    assert_eq!(status(req).await, 200);

    // Revoked token stops working.
    state
        .config
        .update(&mut |c| {
            c.tokens.clear();
            Ok(())
        })
        .unwrap();
    assert_eq!(
        status(
            test::TestRequest::get()
                .uri("/presets")
                .insert_header(("Authorization", bearer.as_str()))
        )
        .await,
        401
    );
}

#[actix_web::test]
async fn ambiguous_keys_are_rejected_before_submitting() {
    let state = state();
    let app = test::init_service(App::new().app_data(web::Data::new(state.clone())).configure(routes)).await;
    for uri in ["/print", "/preflight", "/test-page"] {
        let request = test::TestRequest::post()
            .uri(uri)
            .append_header(("Idempotency-Key", "first"))
            .append_header(("Idempotency-Key", "second"))
            .to_request();
        let response = test::call_service(&app, request).await;
        assert_eq!(response.status().as_u16(), 400);
        let body: serde_json::Value = test::read_body_json(response).await;
        assert_eq!(body["message"], "Send only one Idempotency-Key");
    }
    assert!(state.history.days().is_empty());
}

#[actix_web::test]
async fn forwarded_retries_match_pdf_and_copies_before_replaying() {
    use crate::application::document_service::{receive_ready_pdf, ReadyError};
    use crate::domain::incoming_job::IncomingSource;
    use crate::infrastructure::persistence::incoming_store::IncomingStore;
    let mut state = Arc::try_unwrap(state()).ok().unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    state.printer_gateway = Arc::new(CountingPrinter(calls.clone(), Some("Office")));
    state.pdf_engine = Arc::new(TestPdf);
    let root = state.jobs_dir.join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir_all(&root).unwrap();
    state.incoming_documents = Arc::new(IncomingStore::new(root.join("incoming")));
    let path = root.join("forwarded.pdf");
    write_test_pdf(&path).unwrap();
    let id = uuid::Uuid::new_v4().to_string();
    let send = |copies| {
        receive_ready_pdf(
            &state,
            &path,
            "invoice.pdf",
            IncomingSource::SystemPrint,
            &id,
            copies,
            "Office",
        )
    };
    let first = send(1).unwrap();
    assert_eq!(send(1).unwrap().job_id, first.job_id);
    assert!(matches!(send(2), Err(ReadyError::Conflict)));
    std::fs::write(&path, b"%PDF-1.4 changed").unwrap();
    assert!(matches!(send(1), Err(ReadyError::Conflict)));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    std::fs::remove_dir_all(root).unwrap();
}

#[actix_web::test]
async fn simulation_never_submits_even_to_a_printer_named_ix_print_test() {
    use crate::application::{pairing, revisions::Revision};
    use crate::infrastructure::pdf::{layout_engine, PdfEngineAdapter};
    use serde_json::{json, Value};

    const ORIGIN: &str = "http://localhost:5173";
    const HASH: &str = "4ad7f9f135b070c0465e06761c1e015b6441586ae270bac2a67ab4f00ca89119";
    let bundle: Value = serde_json::from_str(include_str!("../../../../examples/starter-label.json")).unwrap();
    let design = bundle["presets"]["starter-label"]["design"].clone();
    for (available, printer) in [
        (true, None),
        (true, Some("ix.print Test")),
        (false, Some("ix.print Test")),
    ] {
        let calls = Arc::new(AtomicUsize::new(0));
        let mut owned = Arc::try_unwrap(state()).ok().unwrap();
        owned.printer_gateway = Arc::new(CountingPrinter(calls.clone(), printer));
        if available {
            layout_engine::tests::init_for_tests();
            owned.pdf_engine = Arc::new(PdfEngineAdapter);
        }
        let state = Arc::new(owned);
        state
            .config
            .update(&mut |c| {
                c.bridge_enabled = true;
                c.require_token = true;
                Ok(())
            })
            .unwrap();
        let secret = pairing::grant(&state, ORIGIN).unwrap();
        let revision = Revision::verified("label", HASH, design.clone()).unwrap();
        state.revisions.register(ORIGIN, "label", &revision, None).unwrap();
        let app = test::init_service(
            App::new()
                .wrap(cors::cors(state.clone()))
                .wrap(security::security_headers())
                .app_data(web::Data::new(state.clone()))
                .configure(routes),
        )
        .await;
        let post = |path: &str, data: Value| {
            test::TestRequest::post()
                .uri(path)
                .peer_addr("127.0.0.1:42000".parse().unwrap())
                .insert_header(("Host", "127.0.0.1:18032"))
                .insert_header(("Origin", ORIGIN))
                .insert_header(("Authorization", format!("Bearer {secret}")))
                .set_json(data)
                .to_request()
        };
        let unauthorized = test::TestRequest::post()
            .uri("/v2/preview")
            .set_json(json!({"preset":"label","data":{"sku":"hidden"}}))
            .to_request();
        assert_eq!(test::call_service(&app, unauthorized).await.status(), 401);
        for (body, expected) in [
            (json!({"preset":"label","data":[]}), 422),
            (json!({"preset":"label","data":{"sku":"A"},"simulate":false}), 422),
            (
                json!({"preset":"label","data":{"sku":"A"},"revision":"0".repeat(64)}),
                404,
            ),
            (
                json!({"preset":"label","data":{"sku":"A"},"callback_url":"https://example.com"}),
                422,
            ),
        ] {
            assert_eq!(
                test::call_service(&app, post("/v2/preview", body))
                    .await
                    .status()
                    .as_u16(),
                expected
            );
        }
        let mut input = json!({"preset":"label", "data":[{"sku":"TEST-A"},{"sku":"TEST-B"}],"simulate":true});
        let report: Value = test::call_and_read_body_json(&app, post("/v2/preflight", input.clone())).await;
        assert_eq!(
            report,
            json!({"preset":"label","revision":HASH,"records":2,"printer":null,"media":"60x40mm"})
        );
        input["revision"] = report["revision"].clone();
        if let Some(name) = printer {
            input["settings"] = json!({"printer":name});
        }
        for path in ["/v2/preflight", "/v2/preview"] {
            let invalid = json!({"preset":"label","data":[{"sku":"A"},{"sku":" "},{}]});
            let response = test::call_service(&app, post(path, invalid)).await;
            assert_eq!(response.status(), 422);
            let failure: Value = test::read_body_json(response).await;
            assert_eq!(
                failure["fields"],
                json!({"data[1].sku":"Required","data[2].sku":"Required"})
            );
        }
        let response = test::call_service(&app, post("/v2/preview", input)).await;
        if available {
            assert_eq!(response.status(), 200);
            assert_eq!(response.headers().get("content-type").unwrap(), "application/pdf");
            assert_eq!(response.headers().get("cache-control").unwrap(), "no-store");
            let bytes = test::read_body(response).await;
            let pdfium = layout_engine::pdfium().unwrap();
            let doc = pdfium.load_pdf_from_byte_slice(&bytes, None).unwrap();
            assert_eq!(doc.pages().len(), 2);
            for (index, expected) in ["TEST-A", "TEST-B"].iter().enumerate() {
                let page = doc.pages().get(index as i32).unwrap();
                assert!(page.text().unwrap().all().contains(expected));
            }
        } else {
            assert_eq!(response.status(), 503);
            let failure: Value = test::read_body_json(response).await;
            assert_eq!(failure["code"], "simulation_unavailable");
        }
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert!(state.history.days().is_empty());
        assert!(!state.jobs_dir.exists());
    }
}

mod physical_jobs_tests;
mod first_preview;
