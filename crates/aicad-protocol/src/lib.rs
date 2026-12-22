pub mod format;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Document {
    pub format_version: u32,
    pub document_id: String,
    pub title: String,
    pub nodes: Vec<Node>,
    pub connections: Vec<Connection>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Node {
    pub id: String,
    pub kind: String,
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Connection {
    pub id: String,
    pub from: String,
    pub to: String,
}

#[derive(Debug, Serialize)]
pub struct StoreResponse {
    pub document_id: String,
    pub revision: i64,
    pub status: &'static str,
}

#[derive(Debug, Serialize)]
pub struct LoadResponse {
    pub revision: i64,
    pub document: Document,
}

/// Тело ошибки для 422 (семантическая ошибка документа).
#[derive(Debug, Serialize)]
pub struct ValidationErrorBody {
    pub error: &'static str,
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Debug, Serialize)]
pub struct Diagnostic {
    pub kind: &'static str,
    pub connection_id: String,
    pub node_id: String,
}

#[derive(Debug, Clone, serde::Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DocumentEvent {
    Locked {
        document_id: String,
        owner: String,
    },
    Unlocked {
        document_id: String,
        owner: String,
    },
    Saved {
        document_id: String,
        revision: i64,
        owner: String,
    },
    ElementLocked {
        document_id: String,
        element_id: String,
        owner: String,
    },
    ElementUnlocked {
        document_id: String,
        element_id: String,
        owner: String,
    },
    Delta {
        document_id: String,
        revision: i64,
        owner: String,
        /// Изменённые элементы (id узлов/соединений) — минимальная дельта.
        changed: Vec<String>,
        /// JSON Patch (RFC 6902): операции для применения к клиентской копии.
        patch: serde_json::Value,
    },
}
