//! Нагрузочный тест: 10+ пользователей (JWT + WebSocket + блокировки).
//!
//! Запуск (сервер должен быть запущен):
//! ```powershell
//! cargo run -p aicad-server --example load_test
//! ```
//!
//! Сценарий:
//! 1. 10 пользователей логинятся (JWT).
//! 2. 10 WebSocket-подключений к /ws/events.
//! 3. user1 создаёт документ и берёт блокировку документа.
//! 4. Остальные 9 пытаются взять блокировку → 409.
//! 5. user1 сохраняет изменённый документ → все 10 получают delta/saved.
//! 6. Снятие блокировки; 5 пользователей блокируют разные элементы (параллельно).
//! 7. Проверка: 409/201, WebSocket-события, финальная ревизия.

use futures_util::StreamExt;
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;

const API: &str = "http://127.0.0.1:8080";
const WS: &str = "ws://127.0.0.1:8080/ws/events";
const DOC_ID: &str = "load-test-doc";
const N_USERS: usize = 10;

#[derive(Clone)]
struct Client {
    user: String,
    token: String,
    http: reqwest::Client,
}

impl Client {
    async fn login(user: &str) -> Result<Self, String> {
        let http = reqwest::Client::new();
        let resp = http
            .post(format!("{API}/api/auth/login"))
            .json(&json!({ "user": user }))
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !resp.status().is_success() {
            return Err(format!("login {user}: {}", resp.status()));
        }
        let body: serde_json::Value = resp.json().await.map_err(|e| e.to_string())?;
        let token = body["token"].as_str().ok_or("no token")?.to_string();
        Ok(Self {
            user: user.to_string(),
            token,
            http,
        })
    }

    fn auth(&self) -> reqwest::header::HeaderMap {
        let mut h = reqwest::header::HeaderMap::new();
        h.insert(
            reqwest::header::AUTHORIZATION,
            format!("Bearer {}", self.token).parse().unwrap(),
        );
        h
    }

    async fn post_document(&self, doc: &serde_json::Value) -> u16 {
        self.http
            .post(format!("{API}/api/documents"))
            .headers(self.auth())
            .json(doc)
            .send()
            .await
            .map(|r| r.status().as_u16())
            .unwrap_or(0)
    }

    async fn lock_doc(&self) -> u16 {
        self.http
            .post(format!("{API}/api/documents/{DOC_ID}/lock"))
            .headers(self.auth())
            .send()
            .await
            .map(|r| r.status().as_u16())
            .unwrap_or(0)
    }

    async fn unlock_doc(&self) -> u16 {
        self.http
            .delete(format!("{API}/api/documents/{DOC_ID}/lock"))
            .headers(self.auth())
            .send()
            .await
            .map(|r| r.status().as_u16())
            .unwrap_or(0)
    }

    async fn lock_element(&self, element_id: &str) -> u16 {
        self.http
            .post(format!(
                "{API}/api/documents/{DOC_ID}/elements/{element_id}/lock"
            ))
            .headers(self.auth())
            .send()
            .await
            .map(|r| r.status().as_u16())
            .unwrap_or(0)
    }

    async fn get_document(&self) -> Option<serde_json::Value> {
        self.http
            .get(format!("{API}/api/documents/{DOC_ID}"))
            .headers(self.auth())
            .send()
            .await
            .ok()?
            .json()
            .await
            .ok()
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // 1. Логин 10 пользователей.
    let mut clients = Vec::with_capacity(N_USERS);
    for i in 1..=N_USERS {
        let user = format!("user{i}");
        let c = Client::login(&user).await?;
        clients.push(c);
    }
    println!("[+] Logged in {} users", clients.len());

    // 2. WebSocket-подключения (10 клиентов).
    let events = Arc::new(Mutex::new(Vec::<(String, serde_json::Value)>::new()));
    let stop = Arc::new(tokio::sync::Notify::new());
    let mut ws_tasks = Vec::new();
    for c in &clients {
        let user = c.user.clone();
        let events = Arc::clone(&events);
        let stop = Arc::clone(&stop);
        ws_tasks.push(tokio::spawn(async move {
            let (mut ws, _) = match connect_async(WS).await {
                Ok(ws) => ws,
                Err(e) => {
                    eprintln!("[{user}] WS connect error: {e}");
                    return;
                }
            };
            loop {
                tokio::select! {
                    _ = stop.notified() => break,
                    msg = ws.next() => {
                        match msg {
                            Some(Ok(Message::Text(t))) => {
                                if let Ok(v) = serde_json::from_str::<serde_json::Value>(&t) {
                                    events.lock().await.push((user.clone(), v));
                                }
                            }
                            Some(Ok(Message::Close(_))) | None => break,
                            _ => {}
                        }
                    }
                }
            }
        }));
    }
    tokio::time::sleep(Duration::from_millis(500)).await;

    // 3. user1 создаёт документ и берёт блокировку.
    let doc = json!({
        "format_version": 1,
        "document_id": DOC_ID,
        "title": "Load Test",
        "nodes": [
            {"id": "n1", "kind": "pump", "x": 0, "y": 0},
            {"id": "n2", "kind": "tank", "x": 100, "y": 0},
        ],
        "connections": [],
    });
    let status = clients[0].post_document(&doc).await;
    println!("[+] POST document (user1): {status}");
    let status = clients[0].lock_doc().await;
    println!("[+] Lock doc (user1): {status}");

    // 4. Остальные 9 пытаются взять блокировку → 409.
    let mut conflicts = 0;
    for c in &clients[1..] {
        if c.lock_doc().await == 409 {
            conflicts += 1;
        }
    }
    println!(
        "[+] Lock conflicts: {conflicts}/{} (expected all 409)",
        N_USERS - 1
    );

    // 5. user1 сохраняет изменённый документ → delta/saved всем.
    let mut doc2 = doc.clone();
    doc2["nodes"][0]["x"] = json!(50);
    let status = clients[0].post_document(&doc2).await;
    println!("[+] POST document (user1, modified): {status}");
    tokio::time::sleep(Duration::from_millis(800)).await;

    // 6. Снятие блокировки.
    let status = clients[0].unlock_doc().await;
    println!("[+] Unlock doc (user1): {status}");

    // 7. Параллельные блокировки элементов (5 пользователей — разные элементы).
    //    Сначала создаём 5 элементов (user2).
    let mut doc5 = doc.clone();
    doc5["nodes"] = (1..=5)
        .map(|i| json!({"id": format!("n{i}"), "kind": "pump", "x": i * 10, "y": 0}))
        .collect();
    let status = clients[1].post_document(&doc5).await;
    println!("[+] POST document (user2, 5 nodes): {status}");

    let mut lock_tasks = Vec::new();
    for (i, c) in clients.iter().skip(1).take(5).enumerate() {
        let c = c.clone();
        let element_id = format!("n{}", i + 1);
        lock_tasks.push(tokio::spawn(async move {
            (c.user.clone(), element_id.clone(), c.lock_element(&element_id).await)
        }));
    }
    let mut ok_locks = 0;
    for t in lock_tasks {
        let (user, el, code) = t.await?;
        println!("    {user} -> {el}: {code}");
        if code == 200 {
            ok_locks += 1;
        }
    }
    println!("[+] Parallel element locks ok: {ok_locks}/5");

    // 8. WebSocket-события.
    tokio::time::sleep(Duration::from_millis(500)).await;
    stop.notify_waiters();
    for t in ws_tasks {
        let _ = t.await;
    }
    let events = events.lock().await;
    println!("[+] WS events received: {}", events.len());
    let mut types = std::collections::HashMap::<String, usize>::new();
    for (_, ev) in events.iter() {
        let t = ev["type"].as_str().unwrap_or("?").to_string();
        *types.entry(t).or_default() += 1;
    }
    println!("[+] Event types: {types:?}");

    // 9. Финальная ревизия.
    if let Some(doc) = clients[0].get_document().await {
        println!(
            "[+] Final GET: revision={}, nodes={}",
            doc["revision"],
            doc["document"]["nodes"].as_array().map(|a| a.len()).unwrap_or(0)
        );
    }

    Ok(())
}
