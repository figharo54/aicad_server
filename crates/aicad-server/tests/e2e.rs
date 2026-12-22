use actix_web::{App, test, web};
use aicad_kernel::Kernel;
use aicad_kernel::in_memory::InMemoryStore;
use aicad_kernel::in_memory_lock::InMemoryLockManager;
use aicad_protocol::DocumentEvent;
use aicad_server::{AppState, configure};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::broadcast;

use aicad_kernel::format::FormatRegistry;

async fn build_app() -> impl actix_web::dev::Service<
    actix_http::Request,
    Response = actix_web::dev::ServiceResponse,
    Error = actix_web::Error,
> {
    let store = Arc::new(InMemoryStore::default());
    let locks = Arc::new(InMemoryLockManager::new());
    let kernel = Kernel::new(store, locks, Duration::from_secs(300));
    let (events_tx, _) = broadcast::channel(64);
    let formats = Arc::new(FormatRegistry::with_defaults()); // <-- добавить

    let state = web::Data::new(AppState {
        kernel,
        events: events_tx,
        formats, // <-- добавить
    });

    test::init_service(App::new().app_data(state).configure(configure)).await
}

/// Логин под указанным пользователем → JWT.
async fn login_token(
    app: &impl actix_web::dev::Service<
        actix_http::Request,
        Response = actix_web::dev::ServiceResponse,
        Error = actix_web::Error,
    >,
    user: &str,
) -> String {
    let req = test::TestRequest::post()
        .uri("/api/auth/login")
        .set_json(serde_json::json!({ "user": user }))
        .to_request();
    let resp = test::call_service(app, req).await;
    assert_eq!(resp.status(), 200, "login failed for {user}");
    let body: serde_json::Value = test::read_body_json(resp).await;
    body["token"].as_str().unwrap().to_string()
}

fn authed_post(uri: &str, token: &str, payload: &str) -> actix_http::Request {
    test::TestRequest::post()
        .uri(uri)
        .insert_header(("content-type", "application/json"))
        .insert_header(("authorization", format!("Bearer {token}")))
        .set_payload(payload.to_string())
        .to_request()
}

fn authed_get(uri: &str, token: &str) -> actix_http::Request {
    test::TestRequest::get()
        .uri(uri)
        .insert_header(("authorization", format!("Bearer {token}")))
        .to_request()
}

fn authed_delete(uri: &str, token: &str) -> actix_http::Request {
    test::TestRequest::delete()
        .uri(uri)
        .insert_header(("authorization", format!("Bearer {token}")))
        .to_request()
}

fn authed_post_empty(uri: &str, token: &str) -> actix_http::Request {
    test::TestRequest::post()
        .uri(uri)
        .insert_header(("authorization", format!("Bearer {token}")))
        .to_request()
}

fn authed_post_bytes(uri: &str, token: &str, bytes: Vec<u8>) -> actix_http::Request {
    test::TestRequest::post()
        .uri(uri)
        .insert_header(("content-type", "application/octet-stream"))
        .insert_header(("authorization", format!("Bearer {token}")))
        .set_payload(bytes)
        .to_request()
}
const DOC: &str = r#"{
    "format_version": 1,
    "document_id": "pump-station-01",
    "title": "Насосная станция",
    "nodes": [
        {"id": "pump-1", "kind": "pump", "x": 120, "y": 80},
        {"id": "tank-1", "kind": "tank", "x": 320, "y": 80}
    ],
    "connections": [
        {"id": "pipe-1", "from": "pump-1", "to": "tank-1"}
    ]
}"#;

#[actix_web::test]
async fn e2e_full_scenario() {
    let app = build_app().await;
    let alice = login_token(&app, "alice").await;
    let bob = login_token(&app, "bob").await;

    // 1. POST — загрузка документа (ревизия 1)
    let req = authed_post("/api/documents", &alice, DOC);
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), 201);
    let body: serde_json::Value = test::read_body_json(resp).await;
    assert_eq!(body["revision"], 1);

    // 2. GET — читаем документ (ревизия 1)
    let req = authed_get("/api/documents/pump-station-01", &alice);
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), 200);
    let body: serde_json::Value = test::read_body_json(resp).await;
    assert_eq!(body["revision"], 1);
    assert_eq!(body["document"]["title"], "Насосная станция");
    assert_eq!(body["document"]["nodes"].as_array().unwrap().len(), 2);

    // 3. lock — Алиса берёт блокировку
    let req = authed_post_empty("/api/documents/pump-station-01/lock", &alice);
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), 200);

    // 4. lock — Боб пытается взять блокировку → 409
    let req = authed_post_empty("/api/documents/pump-station-01/lock", &bob);
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), 409);

    // 5. POST — Боб пытается сохранить без блокировки → 201
    let req = authed_post("/api/documents", &bob, DOC);
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), 409);

    // 6. POST — Алиса сохраняет изменённый документ (ревизия 2)
    let modified = DOC.replace("\"x\": 120", "\"x\": 90");
    let req = authed_post("/api/documents", &alice, &modified);
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), 201);
    let body: serde_json::Value = test::read_body_json(resp).await;
    assert_eq!(body["revision"], 2);

    // 7. GET — проверяем, что координаты обновились
    let req = authed_get("/api/documents/pump-station-01", &alice);
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), 200);
    let body: serde_json::Value = test::read_body_json(resp).await;
    assert_eq!(body["revision"], 2);
    assert_eq!(body["document"]["nodes"][0]["x"], 90.0);

    // 8. export — проверяем экспорт с заголовком X-Revision
    let req = authed_get("/api/documents/pump-station-01/export", &alice);
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), 200);
    assert_eq!(resp.headers().get("x-revision").unwrap(), "2");
    let body: serde_json::Value = test::read_body_json(resp).await;
    assert_eq!(body["nodes"][0]["x"], 90.0);

    // 9. unlock — Алиса снимает блокировку
    let req = authed_delete("/api/documents/pump-station-01/lock", &alice);
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), 200);

    // 10. lock — Боб теперь может взять блокировку
    let req = authed_post_empty("/api/documents/pump-station-01/lock", &bob);
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), 200);
}

#[actix_web::test]
async fn e2e_invalid_document_returns_422() {
    let app = build_app().await;
    let alice = login_token(&app, "alice").await;

    // Документ с одним валидным узлом
    let bad_doc = r#"{
        "format_version": 1,
        "document_id": "broken",
        "title": "Broken",
        "nodes": [
            {"id": "a", "kind": "pump", "x": 0, "y": 0}
        ],
        "connections": [
            {"id": "c1", "from": "a", "to": "zzz"}
        ]
    }"#;

    let req = authed_post("/api/documents", &alice, bad_doc);
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), 422);
    let body: serde_json::Value = test::read_body_json(resp).await;
    assert_eq!(body["error"], "document_validation_failed");
    assert_eq!(body["diagnostics"][0]["kind"], "missing_node");
    assert_eq!(body["diagnostics"][0]["node_id"], "zzz");
}

#[actix_web::test]
async fn e2e_missing_document_returns_404() {
    let app = build_app().await;
    let alice = login_token(&app, "alice").await;

    let req = authed_get("/api/documents/nonexistent", &alice);
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), 404);
}

#[actix_web::test]
async fn e2e_element_locks_allow_parallel_edits() {
    let app = build_app().await;
    let alice = login_token(&app, "alice").await;
    let bob = login_token(&app, "bob").await;

    // 1. Алиса загружает документ (ревизия 1)
    let doc = r#"{
        "format_version": 1,
        "document_id": "parallel-doc",
        "title": "Parallel",
        "nodes": [
            {"id": "pump-1", "kind": "pump", "x": 0, "y": 0},
            {"id": "tank-1", "kind": "tank", "x": 100, "y": 0}
        ],
        "connections": [
            {"id": "pipe-1", "from": "pump-1", "to": "tank-1"}
        ]
    }"#;
    let req = authed_post("/api/documents", &alice, doc);
    assert_eq!(test::call_service(&app, req).await.status(), 201);

    // 2. Алиса блокирует pump-1
    let req = authed_post_empty("/api/documents/parallel-doc/elements/pump-1/lock", &alice);
    assert_eq!(test::call_service(&app, req).await.status(), 200);

    // 3. Боб блокирует tank-1 (другой элемент — должен успеть)
    let req = authed_post_empty("/api/documents/parallel-doc/elements/tank-1/lock", &bob);
    assert_eq!(test::call_service(&app, req).await.status(), 200);

    // 4. Боб пытается блокировать pump-1 (занят Алисой) → 409
    let req = authed_post_empty("/api/documents/parallel-doc/elements/pump-1/lock", &bob);
    assert_eq!(test::call_service(&app, req).await.status(), 409);

    // 5. Алиса меняет pump-1 (x: 0 → 10), сохраняет
    let doc_alice = doc.replace(
        r#"{"id": "pump-1", "kind": "pump", "x": 0, "y": 0}"#,
        r#"{"id": "pump-1", "kind": "pump", "x": 10, "y": 0}"#,
    );
    let req = authed_post("/api/documents", &alice, &doc_alice);
    assert_eq!(test::call_service(&app, req).await.status(), 201);

    // 6. Боб меняет tank-1 (x: 100 → 110), сохраняет
    let doc_bob = doc_alice.replace(
        r#"{"id": "tank-1", "kind": "tank", "x": 100, "y": 0}"#,
        r#"{"id": "tank-1", "kind": "tank", "x": 110, "y": 0}"#,
    );
    let req = authed_post("/api/documents", &bob, &doc_bob);
    assert_eq!(test::call_service(&app, req).await.status(), 201);

    // 7. Боб пытается изменить pump-1 (занят Алисой) → 409
    let doc_bob_bad = doc_bob.replace(
        r#"{"id": "pump-1", "kind": "pump", "x": 10, "y": 0}"#,
        r#"{"id": "pump-1", "kind": "pump", "x": 999, "y": 0}"#,
    );
    let req = authed_post("/api/documents", &bob, &doc_bob_bad);
    assert_eq!(test::call_service(&app, req).await.status(), 409);
}

/// Проверяет, что `POST /api/documents` с `Content-Type: application/octet-stream`
/// проходит через `FormatRegistry::detect_and_parse` и сохраняет документ.
#[actix_web::test]
async fn e2e_octet_stream_uses_format_registry() {
    let app = build_app().await;
    let alice = login_token(&app, "alice").await;

    // JSON-документ, отправленный как application/octet-stream.
    // FormatRegistry должен распознать его как `aicad-json`
    // (AicadJsonFormat::can_parse пробует serde_json::from_slice).
    let doc = r#"{
        "format_version": 1,
        "document_id": "octet-doc",
        "title": "Octet Stream",
        "nodes": [
            {"id": "n1", "kind": "pump", "x": 0, "y": 0}
        ],
        "connections": []
    }"#;

    let req = authed_post_bytes("/api/documents", &alice, doc.as_bytes().to_vec());
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), 201);

    let body: serde_json::Value = test::read_body_json(resp).await;
    assert_eq!(body["document_id"], "octet-doc");
    assert_eq!(body["revision"], 1);

    // Проверяем, что документ действительно сохранён (GET).
    let req = authed_get("/api/documents/octet-doc", &alice);
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), 200);
    let body: serde_json::Value = test::read_body_json(resp).await;
    assert_eq!(body["document"]["title"], "Octet Stream");
}

use acadrust::entities::Insert;
use acadrust::types::Vector3;
use acadrust::{CadDocument, DxfWriter, EntityType, Line};

fn minimal_dxf() -> Vec<u8> {
    let mut cad = CadDocument::new();
    let insert = Insert::new("pump", Vector3::new(0.0, 0.0, 0.0));
    cad.add_entity(EntityType::Insert(insert)).unwrap();
    let line = Line::from_coords(0.0, 0.0, 0.0, 100.0, 0.0, 0.0);
    cad.add_entity(EntityType::Line(line)).unwrap();
    DxfWriter::new(&cad).write_to_vec().unwrap()
}

#[actix_web::test]
async fn e2e_dxf_upload_via_format_registry() {
    let app = build_app().await;
    let alice = login_token(&app, "alice").await;

    let req = authed_post_bytes("/api/documents", &alice, minimal_dxf());
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), 201);

    let body: serde_json::Value = test::read_body_json(resp).await;
    assert_eq!(body["revision"], 1);

    // Проверяем, что документ сохранился (GET).
    let id = body["document_id"].as_str().unwrap();
    let req = authed_get(&format!("/api/documents/{id}"), &alice);
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), 200);
    let body: serde_json::Value = test::read_body_json(resp).await;
    assert!(!body["document"]["nodes"].as_array().unwrap().is_empty());
}

#[actix_web::test]
async fn e2e_dwg_upload_via_format_registry() {
    use acadrust::{CadDocument, DwgWriter, EntityType, Line};

    let app = build_app().await;
    let alice = login_token(&app, "alice").await;

    let mut cad = CadDocument::new();
    let line = Line::from_coords(0.0, 0.0, 0.0, 100.0, 0.0, 0.0);
    cad.add_entity(EntityType::Line(line)).unwrap();
    let dwg = DwgWriter::write_to_vec(&cad).unwrap();

    let req = authed_post_bytes("/api/documents", &alice, dwg);
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), 201);

    let body: serde_json::Value = test::read_body_json(resp).await;
    let id = body["document_id"].as_str().unwrap(); // <-- вот это

    let uri = format!("/api/documents/{id}");
    let req = authed_get(&uri, &alice);
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), 200);
}

#[actix_web::test]
async fn e2e_export_in_all_formats() {
    let app = build_app().await;
    let alice = login_token(&app, "alice").await;

    // Загружаем документ (JSON)
    let doc = r#"{
        "format_version": 1,
        "document_id": "export-test",
        "title": "Export",
        "nodes": [{"id": "n1", "kind": "pump", "x": 0, "y": 0}],
        "connections": []
    }"#;

    let req = authed_post("/api/documents", &alice, doc);
    assert_eq!(test::call_service(&app, req).await.status(), 201);

    // JSON
    let req = authed_get(
        "/api/documents/export-test/export?format=aicad-json",
        &alice,
    );
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), 200);
    assert_eq!(resp.headers().get("x-revision").unwrap(), "1");

    // DXF
    let req = authed_get("/api/documents/export-test/export?format=dxf", &alice);
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), 200);
    let body = test::read_body(resp).await;
    assert!(!body.is_empty());

    // DWG
    let req = authed_get("/api/documents/export-test/export?format=dwg", &alice);
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), 200);

    // Неизвестный формат → 400
    let req = authed_get("/api/documents/export-test/export?format=unknown", &alice);
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), 400);
}

#[actix_web::test]
async fn e2e_jwt_auth() {
    let app = build_app().await;

    // 1. Логин → токен (без Authorization)
    let req = test::TestRequest::post()
        .uri("/api/auth/login")
        .set_json(serde_json::json!({ "user": "alice" }))
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), 200);
    let body: serde_json::Value = test::read_body_json(resp).await;
    let token = body["token"].as_str().unwrap().to_string();

    // 2. POST без токена → 401
    let req = test::TestRequest::post()
        .uri("/api/documents")
        .insert_header(("content-type", "application/json"))
        .set_payload(DOC)
        .to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), 401);

    // 3. POST с токеном → 201
    let req = authed_post("/api/documents", &token, DOC);
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), 201);
}

#[actix_web::test]
async fn e2e_delta_event_sent_on_save() {
    let store = Arc::new(InMemoryStore::default());
    let locks = Arc::new(InMemoryLockManager::new());
    let kernel = Kernel::new(store, locks, Duration::from_secs(300));
    let (events_tx, mut events_rx) = broadcast::channel(64);
    let formats = Arc::new(FormatRegistry::with_defaults());

    let state = web::Data::new(AppState {
        kernel,
        events: events_tx,
        formats,
    });
    let app = test::init_service(App::new().app_data(state).configure(configure)).await;

    let alice = login_token(&app, "alice").await;

    // POST — сохраняем документ
    let req = authed_post("/api/documents", &alice, DOC);
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), 201);

    // Проверяем, что в broadcast пришёл Delta с changed
    let event = events_rx.recv().await.unwrap();
    match event {
        DocumentEvent::Delta {
            document_id,
            revision,
            changed,
            ..
        } => {
            assert_eq!(document_id, "pump-station-01");
            assert_eq!(revision, 1);
            assert!(changed.contains(&"pump-1".to_string()));
        }
        other => panic!("unexpected event: {other:?}"),
    }
}

#[actix_web::test]
async fn e2e_health_returns_ok() {
    let app = build_app().await;

    let req = test::TestRequest::get().uri("/health").to_request();
    let resp = test::call_service(&app, req).await;
    assert_eq!(resp.status(), 200);
    let body = test::read_body(resp).await;
    assert_eq!(body, "ok");
}
