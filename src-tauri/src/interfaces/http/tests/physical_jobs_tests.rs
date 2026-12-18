use super::*;
use crate::application::{pairing as grants, revisions::Revision};
use crate::infrastructure::persistence::idempotency_store::IdempotencyStore;
use actix_web::http::Method;
use serde_json::{json, Value};
use std::sync::atomic::AtomicBool;

const SITE: &str = "https://app.example";
const OTHER: &str = "https://other.example";
const HASH: &str = "4ad7f9f135b070c0465e06761c1e015b6441586ae270bac2a67ab4f00ca89119";

struct Gateway {
    calls: Arc<AtomicUsize>,
    paused: Arc<AtomicBool>,
    uncertain: bool,
}
impl PrinterGateway for Gateway {
    fn list_printers(&self) -> Vec<Printer> {
        CountingPrinter(self.calls.clone(), Some("Office")).list_printers()
    }
    fn os_default_printer(&self) -> Option<String> {
        None
    }
    fn capabilities(&self, _: &str) -> Result<Capabilities, String> {
        Ok(Capabilities::default())
    }
    fn default_paper_mm(&self, _: &str) -> (f32, f32) {
        (210., 297.)
    }
    fn print(&self, _: &str, _: &Path, _: &[Sheet], _: &DeviceOptions) -> Result<Option<String>, String> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        for _ in 0..500 {
            if !self.paused.load(Ordering::SeqCst) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        if self.uncertain {
            Err("connection lost after submission".into())
        } else {
            Ok(Some("queue-id".into()))
        }
    }
    fn queue(&self, _: &str) -> Result<PrinterQueue, String> {
        unreachable!()
    }
    fn job_status(&self, _: &str, _: &str) -> Result<JobStatus, String> {
        unreachable!()
    }
}

fn setup(uncertain: bool) -> (Arc<AppState>, Arc<AtomicUsize>, Arc<AtomicBool>, String) {
    let mut owned = Arc::try_unwrap(state()).ok().unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let paused = Arc::new(AtomicBool::new(false));
    owned.printer_gateway = Arc::new(Gateway {
        calls: calls.clone(),
        paused: paused.clone(),
        uncertain,
    });
    owned.pdf_engine = Arc::new(TestPdf);
    owned.idempotency = Arc::new(IdempotencyStore::new(owned.jobs_dir.join("keys")));
    owned
        .config
        .update(&mut |c| {
            c.bridge_enabled = true;
            c.require_token = true;
            c.default_printer = Some("Office".into());
            Ok(())
        })
        .unwrap();
    let bundle: Value = serde_json::from_str(include_str!("../../../../../examples/starter-label.json")).unwrap();
    let revision = Revision::verified("label", HASH, bundle["presets"]["starter-label"]["design"].clone()).unwrap();
    owned.revisions.register(SITE, "label", &revision, None).unwrap();
    let secret = grants::grant(&owned, SITE).unwrap();
    (Arc::new(owned), calls, paused, secret)
}

fn request(method: Method, path: &str, origin: &str, secret: &str) -> test::TestRequest {
    test::TestRequest::default()
        .method(method)
        .uri(path)
        .peer_addr("127.0.0.1:42000".parse().unwrap())
        .insert_header(("Host", "127.0.0.1:18032"))
        .insert_header(("Origin", origin))
        .insert_header(("Authorization", format!("Bearer {secret}")))
        .insert_header(("Idempotency-Key", "action-1"))
}

#[actix_web::test]
async fn physical_jobs_disconnect_and_duplicate_before_and_after_acceptance() {
    let (state, calls, paused, secret) = setup(false);
    let other = grants::grant(&state, OTHER).unwrap();
    let app = test::init_service(
        App::new()
            .wrap(cors::cors(state.clone()))
            .app_data(web::Data::new(state.clone()))
            .configure(routes),
    )
    .await;
    let post = |sku: &str| {
        request(Method::POST, "/v2/jobs", SITE, &secret)
            .set_json(json!({"preset":"label","data":{"sku":sku}}))
            .to_request()
    };
    let by_key = || request(Method::GET, "/v2/jobs/by-key", SITE, &secret).to_request();
    let incomplete = request(Method::POST, "/v2/jobs", SITE, &secret)
        .insert_header(("Content-Type", "application/json"))
        .set_payload("{")
        .to_request();
    assert_eq!(test::call_service(&app, incomplete).await.status(), 422);
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    paused.store(true, Ordering::SeqCst);
    {
        let mut first = Box::pin(test::call_service(&app, post("A")));
        for _ in 0..200 {
            assert!(futures::poll!(&mut first).is_pending());
            if calls.load(Ordering::SeqCst) == 1 {
                break;
            }
            actix_web::rt::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }
    let pending = test::call_service(&app, post("A")).await;
    assert_eq!(pending.status(), 202);
    let body: Value = test::read_body_json(pending).await;
    assert_eq!(body["status"], "processing");
    paused.store(false, Ordering::SeqCst);
    let path = format!("/v2/jobs/{}", body["job_id"].as_str().unwrap());
    let mut found = Value::Null;
    for _ in 0..200 {
        found = test::call_and_read_body_json(&app, by_key()).await;
        if found["status"] == "submitted" {
            break;
        }
        actix_web::rt::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    assert_eq!(found["status"], "submitted");
    assert_eq!(found["job_id"], body["job_id"]);
    state
        .config
        .update(&mut |c| {
            c.default_printer = None;
            Ok(())
        })
        .unwrap();
    let replay: Value = test::call_and_read_body_json(&app, post("A")).await;
    assert_eq!(replay, found);
    assert_eq!(replay["printer"], "Office");
    assert_eq!(replay["replayed"], true);
    assert_eq!(test::call_service(&app, post("B")).await.status(), 409);
    let by_id: Value =
        test::call_and_read_body_json(&app, request(Method::GET, &path, SITE, &secret).to_request()).await;
    assert_eq!(by_id, found);
    for url in [&path[..], "/v2/jobs/by-key"] {
        assert_eq!(
            test::call_service(&app, request(Method::GET, url, OTHER, &other).to_request())
                .await
                .status(),
            404
        );
    }
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    std::fs::remove_dir_all(&state.jobs_dir).unwrap();
}

#[actix_web::test]
async fn physical_jobs_pdf_uncertain_outcome_never_resubmits() {
    let (state, calls, _, secret) = setup(true);
    let app = test::init_service(App::new().app_data(web::Data::new(state.clone())).configure(routes)).await;
    let post = |content: &str, copies: u32| {
        request(Method::POST, "/v2/jobs", SITE, &secret)
            .insert_header(("Content-Type", "multipart/form-data; boundary=ix"))
            .set_payload(format!(
                "--ix\r\nContent-Disposition: form-data; name=\"file\"; filename=\"doc.pdf\"\r\n\
                 Content-Type: application/pdf\r\n\r\n{content}\r\n\
                 --ix\r\nContent-Disposition: form-data; name=\"metadata\"\r\n\
                 Content-Type: application/json\r\n\r\n{}\r\n--ix--\r\n",
                json!({"settings":{"copies":copies}})
            ))
            .to_request()
    };
    assert_eq!(test::call_service(&app, post("invalid", 1)).await.status(), 422);
    for (pdf, copies, code) in [
        ("%PDF-1.7", 1, "outcome_unknown"),
        ("%PDF-1.7", 1, "outcome_unknown"),
        ("%PDF-1.7", 2, "idempotency_conflict"),
        ("%PDF-1.4", 1, "idempotency_conflict"),
    ] {
        let result = test::call_service(&app, post(pdf, copies)).await;
        assert_eq!(result.status(), 409);
        let body: Value = test::read_body_json(result).await;
        assert_eq!(body["code"], code);
    }
    let lookup: Value = test::call_and_read_body_json(
        &app,
        request(Method::GET, "/v2/jobs/by-key", SITE, &secret).to_request(),
    )
    .await;
    assert_eq!(lookup["status"], "unknown");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(std::fs::read_dir(&state.jobs_dir).unwrap().count(), 1);
    std::fs::remove_dir_all(&state.jobs_dir).unwrap();
}

#[actix_web::test]
async fn physical_jobs_concurrent_first_requests_and_expired_key_after_restart() {
    use crate::application::physical_jobs::{submit, Error, Input};
    let (state, calls, _, _) = setup(false);
    let body = json!({"preset":"label","revision":HASH,"data":{"sku":"DEMO"}});
    let gate = std::sync::Barrier::new(6);
    let ids = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..6)
            .map(|_| {
                scope.spawn(|| {
                    gate.wait();
                    submit(&state, SITE, "one-action", Input::Label(body.clone()))
                        .ok()
                        .unwrap()
                        .id
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect::<Vec<_>>()
    });
    assert!(ids.iter().all(|id| id == &ids[0]));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    let mut owned = Arc::try_unwrap(state).ok().unwrap();
    let dir = owned.jobs_dir.join("keys");
    let path = std::fs::read_dir(&dir).unwrap().next().unwrap().unwrap().path();
    let mut saved: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(saved["binding"]["revision"], HASH);
    assert_eq!(saved["binding"]["settings_hash"].as_str().unwrap().len(), 64);
    assert!(!saved.to_string().contains("DEMO"));
    saved["binding"]["created"] = json!(1);
    std::fs::write(&path, saved.to_string()).unwrap();
    let store = IdempotencyStore::new(dir);
    store.prune();
    assert!(!path.exists());
    let marker = std::fs::read_dir(owned.jobs_dir.join("keys/expired"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap();
    assert_eq!(marker.metadata().unwrap().len(), 0);
    owned.idempotency = Arc::new(store);
    owned.idempotency.recover(owned.history.as_ref()).unwrap();
    assert!(matches!(
        submit(&owned, SITE, "one-action", Input::Label(body.clone())),
        Err(Error::Expired)
    ));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert!(submit(&owned, SITE, "new-action", Input::Label(body)).is_ok());
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    std::fs::remove_dir_all(&owned.jobs_dir).unwrap();
}

#[actix_web::test]
async fn physical_jobs_reject_simulation_missing_keys_and_wrong_scope() {
    let (state, calls, _, secret) = setup(false);
    let app = test::init_service(App::new().app_data(web::Data::new(state.clone())).configure(routes)).await;
    let label = json!({"preset":"label","data":{"sku":"A"}});
    let post = || request(Method::POST, "/v2/jobs", SITE, &secret);
    for req in [
        post().insert_header(("Idempotency-Key", "")).set_json(&label),
        post().append_header(("Idempotency-Key", "other")).set_json(&label),
        post().set_json(json!({"preset":"label","data":{"sku":"A"},"simulate":true})),
        post().set_json(json!({"preset":"label","data":{"sku":"A"},"settings":{"copies":0}})),
    ] {
        assert_eq!(test::call_service(&app, req.to_request()).await.status(), 422);
    }
    let other = request(Method::POST, "/v2/jobs", OTHER, &secret)
        .set_json(label)
        .to_request();
    assert!(test::call_service(&app, other).await.status().is_client_error());
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[actix_web::test]
async fn physical_jobs_manual_token_recovers_pdf_after_lost_response() {
    let (state, calls, _, _) = setup(false);
    let manual = crate::application::token_service::create(&state, "Server").unwrap();
    let app = test::init_service(App::new().app_data(web::Data::new(state.clone())).configure(routes)).await;
    let send = || {
        test::TestRequest::post()
            .uri("/v2/jobs")
            .peer_addr("127.0.0.1:8888".parse().unwrap())
            .insert_header(("Host", "localhost:18032"))
            .insert_header(("Authorization", format!("Bearer {}", manual.token)))
            .insert_header(("Idempotency-Key", "server-1"))
            .insert_header(("Content-Type", "multipart/form-data; boundary=ix"))
            .set_payload("--ix\r\nContent-Disposition: form-data; name=\"file\"; filename=\"x.pdf\"\r\n\r\n%PDF-1.7\r\n--ix--\r\n")
            .to_request()
    };
    let first = test::call_service(&app, send()).await;
    assert_eq!(first.status(), 200);
    drop(first);
    let replay: Value = test::call_and_read_body_json(&app, send()).await;
    assert_eq!(replay["replayed"], true);
    assert_eq!(replay["status"], "submitted");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    std::fs::remove_dir_all(&state.jobs_dir).unwrap();
}

#[actix_web::test]
async fn physical_jobs_check_fallback_pages_and_media_before_submission() {
    let (state, calls, _, secret) = setup(false);
    let app = test::init_service(App::new().app_data(web::Data::new(state.clone())).configure(routes)).await;
    for (pages, paper, printer, expected) in [
        (2, "A4", "Office", 422),
        (1, "60x40mm", "Office", 422),
        (1, "A4", "Offline", 422),
        (1, "A4", "Office", 200),
    ] {
        let metadata = json!({"expected_pages":pages,"settings":{"printer":printer,"paper":paper,"copies":2}});
        let req=request(Method::POST,"/v2/jobs",SITE,&secret)
            .insert_header(("Content-Type","multipart/form-data; boundary=ix"))
            .set_payload(format!(
                "--ix\r\nContent-Disposition: form-data; name=\"metadata\"\r\n\r\n{metadata}\r\n\
                 --ix\r\nContent-Disposition: form-data; name=\"file\"; filename=\"x.pdf\"\r\n\r\n%PDF-1.7\r\n--ix--\r\n"
            )).to_request();
        let response = test::call_service(&app, req).await;
        assert_eq!(response.status(), expected);
        assert_eq!(calls.load(Ordering::SeqCst), usize::from(expected == 200));
    }
    std::fs::remove_dir_all(&state.jobs_dir).unwrap();
}
