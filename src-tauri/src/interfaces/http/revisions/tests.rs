use crate::application::{pairing, state::test_support::state, token_service};
use crate::domain::preset::{Preset, PresetBundle};
use crate::domain::settings::PrintSettings;
use crate::interfaces::http::{cors, routes};
use actix_web::{http::Method, test, web, App};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::sync::Arc;

const BUNDLE: &str = include_str!("../../../../../examples/starter-label.json");
const NAME: &str = "starter-label";
const SITE: &str = "https://app.example";
const OTHER: &str = "https://other.example";
const FIRST: &str = "4ad7f9f135b070c0465e06761c1e015b6441586ae270bac2a67ab4f00ca89119";

fn digest(design: &Value) -> String {
    format!(
        "{:x}",
        Sha256::digest(serde_json_canonicalizer::to_vec(design).unwrap())
    )
}

fn path(hash: &str) -> String {
    format!("/v2/presets/{NAME}/revisions/{hash}")
}

fn browser(site: &str, secret: &str) -> test::TestRequest {
    test::TestRequest::default()
        .peer_addr("127.0.0.1:41999".parse().unwrap())
        .insert_header(("Origin", site.to_owned()))
        .insert_header(("Host", "127.0.0.1:18032"))
        .insert_header(("Authorization", format!("Bearer {secret}")))
}

#[actix_web::test]
async fn two_tabs_pin_distinct_labels_and_other_origin_cannot_read_them() {
    let state = state();
    let mut local = PresetBundle::parse(BUNDLE).unwrap().presets.remove(NAME).unwrap();
    local.settings.printer = Some("Office".into());
    local.settings.offset_x = Some(1.25);
    state
        .config
        .update(&mut |c| {
            c.bridge_enabled = true;
            c.presets.insert(NAME.into(), local.clone());
            Ok(())
        })
        .unwrap();
    let first = pairing::grant(&state, SITE).unwrap();
    let other = pairing::grant(&state, OTHER).unwrap();
    let app = test::init_service(
        App::new()
            .wrap(cors::cors(state.clone()))
            .app_data(web::Data::new(state.clone()))
            .configure(routes),
    )
    .await;
    let preflight = test::TestRequest::default()
        .method(Method::OPTIONS)
        .uri(&path(FIRST))
        .peer_addr("127.0.0.1:41999".parse().unwrap())
        .insert_header(("Origin", SITE))
        .insert_header(("Access-Control-Request-Method", "PUT"))
        .insert_header(("Access-Control-Request-Headers", "authorization,content-type"))
        .to_request();
    assert!(test::call_service(&app, preflight).await.status().is_success());
    let original = serde_json::from_str::<Value>(BUNDLE).unwrap()["presets"][NAME]["design"].clone();
    let mut changed = original.clone();
    changed["elements"][0]["text"] = json!("Product {{sku}}");
    let second = digest(&changed);
    let put = |site: &str, token: &str, hash: &str, design: &Value| {
        browser(site, token)
            .method(Method::PUT)
            .uri(&path(hash))
            .set_json(json!({"design":design}))
            .to_request()
    };
    assert_eq!(
        test::call_service(&app, put(SITE, &first, FIRST, &changed))
            .await
            .status(),
        422
    );
    for (hash, design) in [(FIRST, &original), (second.as_str(), &changed), (FIRST, &original)] {
        let response = test::call_service(&app, put(SITE, &first, hash, design)).await;
        assert_eq!(response.status(), 200);
        assert_eq!(
            test::read_body_json::<Value, _>(response).await,
            json!({"preset":NAME,"revision":hash})
        );
    }
    let list = |site: &str, token: &str| browser(site, token).uri("/v2/presets").to_request();
    let active: Value = test::call_and_read_body_json(&app, list(SITE, &first)).await;
    assert_eq!(active, json!([{"preset":NAME,"revision":second}]));
    let empty: Value = test::call_and_read_body_json(&app, list(OTHER, &other)).await;
    assert_eq!(empty, json!([]));
    assert_eq!(
        test::call_service(&app, put(OTHER, &first, FIRST, &original))
            .await
            .status(),
        401
    );
    assert_eq!(
        test::call_service(&app, put(OTHER, &other, FIRST, &original))
            .await
            .status(),
        200
    );
    assert!(state.revisions.resolve(OTHER, NAME, Some(&second), None).is_err());
    let resolve = |pin| state.revisions.resolve(SITE, NAME, pin, Some(&local)).unwrap();
    let (a, old) = resolve(Some(FIRST));
    let (b, new) = resolve(None);
    assert_eq!(a.revision, FIRST);
    assert_eq!(b.revision, second);
    assert_eq!(old.settings, local.settings);
    assert_eq!(new.settings, local.settings);
    assert_eq!(state.config.get().presets[NAME], local);
    crate::infrastructure::pdf::layout_engine::tests::init_for_tests();
    let preview = |preset: Preset| {
        let design = preset.design.unwrap();
        crate::infrastructure::pdf::template_render::preview_png(&design, &design.sample, 3.0).unwrap()
    };
    assert_ne!(preview(old), preview(new));
    assert_eq!(preview(resolve(Some(FIRST)).1), preview(local.clone()));
}

#[actix_web::test]
async fn changed_media_needs_operator_consent_and_does_not_reuse_calibration() {
    for allow in [false, true] {
        let mut state = Arc::try_unwrap(state()).ok().unwrap();
        state.pairing = pairing::Pairing::new(move |prompt, reply| {
            assert!(matches!(
                prompt,
                pairing::Consent::Media {
                    from: "60x40mm",
                    to: "80x40mm",
                    ..
                }
            ));
            reply(allow);
        });
        let state = Arc::new(state);
        let manual = token_service::create(&state, "Demo").unwrap();
        let app = test::init_service(App::new().app_data(web::Data::new(state.clone())).configure(routes)).await;
        let mut raw = serde_json::from_str::<Value>(BUNDLE).unwrap()["presets"][NAME]["design"].clone();
        let send = |raw: &Value| {
            test::TestRequest::put()
                .uri(&path(&digest(raw)))
                .insert_header(("Authorization", format!("Bearer {}", manual.token)))
                .set_json(json!({"design":raw}))
                .to_request()
        };
        assert_eq!(test::call_service(&app, send(&raw)).await.status(), 200);
        let local = Preset {
            settings: PrintSettings {
                offset_y: Some(2.0),
                ..Default::default()
            },
            design: Some(serde_json::from_value(raw.clone()).unwrap()),
        };
        raw["width_mm"] = json!(80);
        assert_eq!(
            test::call_service(&app, send(&raw)).await.status().as_u16(),
            if allow { 200 } else { 403 }
        );
        let scope = format!("token:{}", manual.config.tokens[0].id);
        let (_, current) = state.revisions.resolve(&scope, NAME, None, Some(&local)).unwrap();
        assert_eq!(current.settings.offset_y, if allow { None } else { Some(2.0) });
        assert_eq!(current.design.unwrap().width_mm, if allow { 80.0 } else { 60.0 });
        let (_, old) = state
            .revisions
            .resolve(&scope, NAME, Some(FIRST), Some(&local))
            .unwrap();
        assert_eq!(old.settings.offset_y, Some(2.0));
    }
}
