pub mod auth;

use actix_cors::Cors;
use actix_web::{App, HttpResponse, HttpServer, Responder, web};
use actix_ws::Message;
use actix_ws::handle;
use aicad_kernel::format::FormatRegistry;
use aicad_kernel::{DocumentStore, Kernel, KernelError};
use aicad_protocol::{
    Diagnostic, Document, DocumentEvent, LoadResponse, StoreResponse, ValidationErrorBody,
};
use futures_util::StreamExt;
use serde::Deserialize;
use std::sync::Arc;
use tokio::sync::broadcast;

#[derive(Debug, Deserialize)]
struct ExportQuery {
    format: Option<String>,
}

pub struct AppState {
    pub kernel: Kernel,
    pub events: broadcast::Sender<DocumentEvent>,
    pub formats: Arc<FormatRegistry>, // <-- добавить
}

pub fn configure(cfg: &mut web::ServiceConfig) {
    cfg.service(
        web::scope("/api")
            .route("/auth/login", web::post().to(auth::login))
            .route("/documents", web::post().to(post_document))
            .route("/documents/{id}", web::get().to(get_document))
            .route("/documents/{id}/export", web::get().to(export_document))
            .route("/documents/{id}/lock", web::post().to(acquire_lock))
            .route("/documents/{id}/lock", web::delete().to(release_lock))
            .route(
                "/documents/{id}/elements/{element_id}/lock",
                web::post().to(acquire_element_lock),
            )
            .route(
                "/documents/{id}/elements/{element_id}/lock",
                web::delete().to(release_element_lock),
            ),
    )
    .route("/ws/events", web::get().to(ws_events))
    .route("/health", web::get().to(health));
}

async fn post_document(
    state: web::Data<AppState>,
    body: web::Bytes,
    req: actix_web::HttpRequest,
) -> actix_web::Result<impl Responder> {
    let owner = auth::extract_owner(&req)
        .ok_or_else(|| actix_web::error::ErrorUnauthorized("missing or invalid token"))?;

    let content_type = req
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/octet-stream");

    // 1. Определяем формат и парсим в Document.
    let doc: Document = if content_type.starts_with("application/json") {
        serde_json::from_slice(&body)
            .map_err(|e| actix_web::error::ErrorBadRequest(format!("invalid JSON: {e}")))?
    } else {
        let (doc, format_id) = state
            .formats
            .detect_and_parse(&body)
            .map_err(|e| actix_web::error::ErrorBadRequest(format!("parse error: {e}")))?;
        eprintln!("[post_document] detected format: {format_id}");
        doc
    };

    // 2. Валидация, блокировки, сохранение — как раньше.
    match state.kernel.store_document(&doc, owner.clone()).await {
        Ok(result) => {
            let _ = state.events.send(DocumentEvent::Delta {
                document_id: doc.document_id.clone(),
                revision: result.revision,
                owner: owner.0.clone(),
                changed: result.changed.clone(),
                patch: result.patch.clone(),
            });
            Ok(HttpResponse::Created().json(StoreResponse {
                document_id: doc.document_id.clone(),
                revision: result.revision,
                status: "stored",
            }))
        }
        Err(KernelError::Validation(v)) => {
            let body = ValidationErrorBody {
                error: "document_validation_failed",
                diagnostics: v
                    .diagnostics
                    .missing_nodes
                    .into_iter()
                    .map(|m| Diagnostic {
                        kind: "missing_node",
                        connection_id: m.connection_id,
                        node_id: m.node_id,
                    })
                    .collect(),
            };
            Ok(HttpResponse::UnprocessableEntity().json(body))
        }
        Err(KernelError::Lock(e)) => Ok(HttpResponse::Conflict().json(serde_json::json!({
            "error": "lock_conflict",
            "detail": e.to_string(),
        }))),
        Err(KernelError::Storage(e)) => {
            Err(actix_web::error::ErrorInternalServerError(e.to_string()))
        }
    }
}

async fn get_document(
    state: web::Data<AppState>,
    path: web::Path<String>,
) -> actix_web::Result<impl Responder> {
    let id = path.into_inner();
    match state.kernel.load_document(&id).await {
        Ok(Some((rev, doc))) => Ok(HttpResponse::Ok()
            .content_type("application/json; charset=utf-8")
            .json(LoadResponse {
                revision: rev,
                document: doc,
            })),
        Ok(None) => Ok(HttpResponse::NotFound().finish()),
        Err(KernelError::Storage(e)) => {
            Err(actix_web::error::ErrorInternalServerError(e.to_string()))
        }
        Err(_) => Err(actix_web::error::ErrorInternalServerError(
            "unexpected error",
        )),
    }
}

async fn export_document(
    state: web::Data<AppState>,
    path: web::Path<String>,
    query: web::Query<ExportQuery>,
) -> actix_web::Result<impl Responder> {
    let id = path.into_inner();
    let format_id = query.format.as_deref().unwrap_or("aicad-json");

    match state.kernel.load_document(&id).await {
        Ok(Some((revision, doc))) => {
            let format = state.formats.by_id(format_id).ok_or_else(|| {
                actix_web::error::ErrorBadRequest(format!("unknown format: {format_id}"))
            })?;

            let bytes = format
                .serialize(&doc)
                .map_err(|e| actix_web::error::ErrorInternalServerError(e.to_string()))?;

            let (content_type, extension) = match format_id {
                "aicad-json" => ("application/json", "json"),
                "dxf" => ("application/dxf", "dxf"),
                "dwg" => ("application/acad", "dwg"),
                _ => ("application/octet-stream", "bin"),
            };

            Ok(HttpResponse::Ok()
                .content_type(content_type)
                .insert_header((
                    "Content-Disposition",
                    format!("attachment; filename=\"{id}.{extension}\""),
                ))
                .insert_header(("X-Revision", revision.to_string()))
                .body(bytes))
        }
        Ok(None) => Ok(HttpResponse::NotFound().finish()),
        Err(e) => Err(actix_web::error::ErrorInternalServerError(e.to_string())),
    }
}

async fn acquire_lock(
    state: web::Data<AppState>,
    path: web::Path<String>,
    req: actix_web::HttpRequest,
) -> actix_web::Result<impl Responder> {
    let id = path.into_inner();
    let owner = auth::extract_owner(&req)
        .ok_or_else(|| actix_web::error::ErrorUnauthorized("missing or invalid token"))?;
    match state.kernel.acquire_lock(&id, owner.clone()).await {
        Ok(()) => {
            let _ = state.events.send(DocumentEvent::Locked {
                document_id: id,
                owner: owner.0,
            });
            Ok(HttpResponse::Ok().finish())
        }
        Err(KernelError::Lock(e)) => Ok(HttpResponse::Conflict().json(serde_json::json!({
            "error": "lock_conflict",
            "detail": e.to_string(),
        }))),
        Err(e) => Err(actix_web::error::ErrorInternalServerError(e.to_string())),
    }
}

async fn acquire_element_lock(
    state: web::Data<AppState>,
    path: web::Path<(String, String)>,
    req: actix_web::HttpRequest,
) -> actix_web::Result<impl Responder> {
    let (doc_id, element_id) = path.into_inner();
    let owner = auth::extract_owner(&req)
        .ok_or_else(|| actix_web::error::ErrorUnauthorized("missing or invalid token"))?;
    match state
        .kernel
        .acquire_element_lock(&doc_id, &element_id, owner.clone())
        .await
    {
        Ok(()) => {
            let _ = state.events.send(DocumentEvent::ElementLocked {
                document_id: doc_id,
                element_id,
                owner: owner.0,
            });
            Ok(HttpResponse::Ok().finish())
        }
        Err(KernelError::Lock(e)) => Ok(HttpResponse::Conflict().json(serde_json::json!({
            "error": "lock_conflict",
            "detail": e.to_string(),
        }))),
        Err(e) => Err(actix_web::error::ErrorInternalServerError(e.to_string())),
    }
}

async fn release_element_lock(
    state: web::Data<AppState>,
    path: web::Path<(String, String)>,
    req: actix_web::HttpRequest,
) -> actix_web::Result<impl Responder> {
    let (doc_id, element_id) = path.into_inner();
    let owner = auth::extract_owner(&req)
        .ok_or_else(|| actix_web::error::ErrorUnauthorized("missing or invalid token"))?;
    match state
        .kernel
        .release_element_lock(&doc_id, &element_id, owner.clone())
        .await
    {
        Ok(()) => {
            let _ = state.events.send(DocumentEvent::ElementUnlocked {
                document_id: doc_id,
                element_id,
                owner: owner.0,
            });
            Ok(HttpResponse::Ok().finish())
        }
        Err(KernelError::Lock(e)) => Ok(HttpResponse::Conflict().json(serde_json::json!({
            "error": "lock_conflict",
            "detail": e.to_string(),
        }))),
        Err(e) => Err(actix_web::error::ErrorInternalServerError(e.to_string())),
    }
}

async fn release_lock(
    state: web::Data<AppState>,
    path: web::Path<String>,
    req: actix_web::HttpRequest,
) -> actix_web::Result<impl Responder> {
    let id = path.into_inner();
    let owner = auth::extract_owner(&req)
        .ok_or_else(|| actix_web::error::ErrorUnauthorized("missing or invalid token"))?;
    match state.kernel.release_lock(&id, owner.clone()).await {
        Ok(()) => {
            let _ = state.events.send(DocumentEvent::Unlocked {
                document_id: id,
                owner: owner.0,
            });
            Ok(HttpResponse::Ok().finish())
        }
        Err(KernelError::Lock(e)) => Ok(HttpResponse::Conflict().json(serde_json::json!({
            "error": "lock_conflict",
            "detail": e.to_string(),
        }))),
        Err(e) => Err(actix_web::error::ErrorInternalServerError(e.to_string())),
    }
}

/// WebSocket-канал событий: каждый клиент получает события из broadcast.
async fn ws_events(
    req: actix_web::HttpRequest,
    body: web::Payload,
    state: web::Data<AppState>,
) -> actix_web::Result<impl Responder> {
    let (res, mut session, mut stream) = handle(&req, body)?;
    let mut rx = state.events.subscribe();

    actix_web::rt::spawn(async move {
        loop {
            match rx.recv().await {
                Ok(event) => {
                    let Ok(json) = serde_json::to_string(&event) else {
                        continue;
                    };
                    if session.text(json).await.is_err() {
                        break;
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => break,
            }
        }
    });

    actix_web::rt::spawn(async move {
        while let Some(Ok(msg)) = stream.next().await {
            if matches!(msg, Message::Close(_)) {
                break;
            }
        }
    });

    Ok(res)
}

pub async fn run_server(
    store: Arc<dyn DocumentStore>,
    locks: Arc<dyn aicad_kernel::lock::LockManager>,
    formats: Arc<FormatRegistry>,
    bind: &str,
) -> std::io::Result<()> {
    let kernel = Kernel::new(store, locks, std::time::Duration::from_secs(300));
    let (events_tx, _) = broadcast::channel::<DocumentEvent>(64);
    let state = web::Data::new(AppState {
        kernel,
        events: events_tx,
        formats,
    });
    HttpServer::new(move || {
        App::new()
            .wrap(Cors::permissive())
            .app_data(state.clone())
            .configure(configure)
    })
    .bind(bind)?
    .run()
    .await
}

async fn health() -> impl Responder {
    HttpResponse::Ok().body("ok")
}
