use super::*;

#[actix_web::test]
#[ignore = "requires a packed SDK, local Chromium, Playwright and exclusive loopback ports 18032 and 41739"]
async fn first_preview_from_quickstart() {
    use crate::application::pairing::{Consent, Pairing};
    use crate::infrastructure::pdf::{layout_engine, PdfEngineAdapter};
    use std::process::Command;

    const SITE: &str = "http://127.0.0.1:41739";
    layout_engine::tests::init_for_tests();
    for mode in ["npm", "Plain JavaScript"] {
        let mut owned = Arc::try_unwrap(state()).ok().unwrap();
        let prompts = Arc::new(AtomicUsize::new(0));
        let count = prompts.clone();
        owned.pairing = Pairing::new(move |prompt, reply| {
            count.fetch_add(1, Ordering::SeqCst);
            reply(matches!(prompt, Consent::Connect(SITE)));
        });
        let prints = Arc::new(AtomicUsize::new(0));
        owned.printer_gateway = Arc::new(CountingPrinter(prints.clone(), None));
        owned.pdf_engine = Arc::new(PdfEngineAdapter);
        owned
            .config
            .update(&mut |cfg| {
                cfg.require_token = true;
                cfg.bridge_enabled = true;
                Ok(())
            })
            .unwrap();
        let state = Arc::new(owned);
        let bridge = state.clone();
        let listener = std::net::TcpListener::bind("127.0.0.1:18032").expect("Close the desktop bridge before testing");
        let server = HttpServer::new(move || {
            App::new()
                .wrap(security::security_headers())
                .wrap(cors::cors(bridge.clone()))
                .app_data(web::Data::new(bridge.clone()))
                .service(
                    web::scope("")
                        .guard(actix_web::guard::fn_guard(|ctx| {
                            let path = ctx.head().uri.path();
                            matches!(
                                path,
                                "/v2/capabilities" | "/v2/pairings" | "/v2/preflight" | "/v2/preview"
                            ) || path.starts_with("/v2/presets/")
                        }))
                        .configure(routes),
                )
        })
        .workers(1)
        .listen(listener)
        .unwrap()
        .run();
        let handle = server.handle();
        let task = actix_web::rt::spawn(server);
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let dir = std::env::temp_dir().join(format!("ixprint-preview-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let work = dir.clone();
        let status = web::block(move || {
            Command::new("node")
                .current_dir(root)
                .args(["sdk/test/first-preview.mjs", mode])
                .arg(work)
                .status()
        })
        .await;
        handle.stop(false).await;
        task.await.unwrap().unwrap();
        let files = ["DEMO-001", "DEMO-002", "batch"].map(|sku| std::fs::read(dir.join(format!("{sku}.pdf"))));
        std::fs::remove_dir_all(dir).unwrap();
        assert!(status.unwrap().unwrap().success());
        assert_eq!(prompts.load(Ordering::SeqCst), 1);
        assert_eq!(prints.load(Ordering::SeqCst), 0);
        assert!(state.history.days().is_empty());
        assert_eq!(state.revisions.list(SITE).unwrap().len(), 1);
        let pages: [&[&str]; 3] = [&["DEMO-001"], &["DEMO-002"], &["BATCH-A", "BATCH-B"]];
        for (file, expected) in files.into_iter().zip(pages) {
            let bytes = file.unwrap();
            let pdfium = layout_engine::pdfium().unwrap();
            let doc = pdfium.load_pdf_from_byte_slice(&bytes, None).unwrap();
            assert_eq!(doc.pages().len() as usize, expected.len());
            for (index, sku) in expected.iter().enumerate() {
                let page = doc.pages().get(index as i32).unwrap();
                assert_eq!(page.text().unwrap().all().trim(), *sku);
                assert!((page.width().value * 25.4 / 72.0 - 60.0).abs() < 0.1);
                assert!((page.height().value * 25.4 / 72.0 - 40.0).abs() < 0.1);
            }
        }
    }
}
