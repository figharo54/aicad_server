# AICAD Server — серверное ядро для веб-САПР

Серверное ядро для совместной работы над инженерными схемами
(ЕСКД / ГОСТ Э3). Поддерживает загрузку JSON-схем, валидацию графа,
версионирование, блокировки документов с TTL и синхронизацию клиентов через
WebSocket.

## Архитектура

Cargo workspace из четырёх крейтов:

- **aicad-protocol** — модели данных (`Document`, `Node`, `Connection`, `DocumentEvent`).
- **aicad-graph** — структурная проверка графа (ссылки на существующие узлы).
- **aicad-kernel** — доменная логика: валидация, сохранение ревизий, блокировки.
- **aicad-server** — Actix Web: REST API, WebSocket, адаптеры (in-memory / PostgreSQL).

```text
Vue (Tauri или браузер) ──►WebSocket──HTTP──► Actix (aicad-server)
                                      │
                                      ▼
                           aicad-kernel (валидация + блокировки)
                                      │
                                      ▼
                           InMemoryStore / PgDocumentStore
 ```                     
```mermaid
graph TD
    UI["Vue / Tauri (браузер)"] -->|HTTP: REST API| SERVER["aicad-server (Actix Web)"]
    UI <-->|WebSocket: /ws/events| SERVER
    SERVER --> KERNEL["aicad-kernel (валидация, блокировки, ревизии)"]
    KERNEL --> GRAPH["aicad-graph (проверка графа)"]
    KERNEL --> PROTOCOL["aicad-protocol (модели: Document, Event)"]
    KERNEL --> STORE["InMemoryStore / PgDocumentStore"]
    KERNEL --> LOCKS["InMemoryLockManager / PgLockManager"]
    SERVER --> FORMAT["FormatRegistry (aicad-json, dxf, dwg)"]
    FORMAT --> ACADRUST["acadrust (DXF/DWG)"]
    STORE --> PG["PostgreSQL (jsonb, advisory lock)"]
    SERVER --> JWT["JWT auth (/api/auth/login)"]
```

Ключевые решения:

- **Kernel работает с `dyn DocumentStore` и `dyn LockManager`.** Валидация
  (`check_connections`), сохранение и блокировки — в одном месте. `server`
  не дублирует проверки: он только маршрутизирует запросы и формирует
  HTTP-ответ. Смена хранилища (in-memory ↔ PostgreSQL) не требует изменений
  в `Kernel` или `server` — достаточно подставить другой адаптер.
- **Два уровня блокировок с TTL.** `LockManager` поддерживает блокировку
  документа (`acquire`/`release`) и блокировку отдельного элемента
  (`acquire_element`/`release_element`). Документная блокировка эксклюзивна:
  пока она держится, никто другой не может сохранять изменения. Блокировки
  элементов позволяют двум пользователям параллельно редактировать разные
  узлы одной схемы. TTL защищает от «вечных» блокировок: если клиент закрыл
  вкладку или упала сеть, блокировка истекает автоматически.
- **WebSocket-события через `tokio::sync::broadcast`.** `Kernel` (или хендлеры
  `server`) отправляет `Locked`, `Unlocked`, `Saved`, `ElementLocked`,
  `ElementUnlocked` и `Delta` в канал; каждый WebSocket-клиент получает свою
  копию. Это multi-producer/multi-consumer, без ручного опроса и без привязки
  к акторной модели.
- **Экспорт канонического JSON.** `GET /api/documents/{id}/export` возвращает
  последнюю ревизию в исходном формате (без обёртки `revision`), чтобы файл
  можно было открыть в другой CAD-системе. Версия ревизии передаётся в
  заголовке `X-Revision`, не засоряя сам документ метаданными. 
- **`Document` как канонический IR (intermediate representation).** `Document` —
  это не только «родной» JSON для инженерных схем (ЕСКД / ГОСТ Э3), но и
  потенциальное промежуточное представление для CAD-примитивов. `CadFormat` —
  это порт, а `AicadJsonFormat`, `DxfFormat`, `DwgFormat` — адаптеры. Это
  позволяет работать с разными форматами через одну модель и один UI.
- **`DxfFormat` и `DwgFormat` реализованы** через `acadrust`. `parse` (DXF/DWG →
   `Document`) и `serialize` (`Document` → DXF/DWG). Маппинг: `Insert` → `Node`,
   `Line` → `Connection`. DWG/DXF — форматы импорта/экспорта; редактирование —
   только `Document` (JSON).
- **Масштабирование.** Блокировки изолируют редактирование (документ/элемент),
    ревизии версионируются, WebSocket через `broadcast` масштабируется линейно
    (один `Sender`, много `Receiver`). Для продакшена — PostgreSQL с
    `pg_advisory_xact_lock` и пулом соединений.
- **Дельта-синхронизация.** `Kernel::store_document` возвращает
  `StoreResult { revision, changed }` (`changed` — id изменённых элементов,
  сравнение с предыдущей ревизией). `post_document` отправляет
  `DocumentEvent::Delta` с `changed`. UI обрабатывает `delta` (обновляет
  `revision`, тост, подтягивает актуальную версию).
- **Визуализация графа в UI (SVG + pan/zoom/выделение).** UI (Vue) рисует схему
  в `<svg>`: узлы — прямоугольники с `id`/`kind`, соединения — линии
  `from` → `to`. Поддерживается: перетаскивание узлов (одиночное и групповое,
  `Ctrl+Click` — выделение), панорамирование (drag по пустому месту),
  масштабирование (колесо), «сбросить вид» (`fitView`). Редактирование — с
  учётом `canEditElement` (только владелец блокировки документа/элемента).
- **Нагрузочное тестирование.** Проверено на 10+ одновременных пользователях
  (JWT + WebSocket + блокировки) — инструмент `examples/load_test.rs` на Rust
  (`tokio` + `reqwest` + `tokio-tungstenite`), что соответствует стеку проекта.
  Блокировки изолируют редактирование, ревизии версионируются, WebSocket через
  `broadcast` масштабируется линейно.

## Быстрый старт (in-memory)

```markdown
```bash
cargo run -p aicad-server
# Сервер на http://127.0.0.1:8080
#   REST: http://127.0.0.1:8080/api/documents
#   WS:   ws://127.0.0.1:8080/ws/events

В этом режиме используется `InMemoryStore` и `InMemoryLockManager` —
ничего устанавливать не нужно.
```

## Демонстрация

### UI (Vue/Tauri + браузер)

![UI: SVG-схема, блокировки, WebSocket](docs/screenshots/ui.png)

- SVG-схема с узлами/соединениями, pan/zoom, drag-and-drop, multi-select (Ctrl+Click), групповой drag.
- Блокировки документа/элемента (кнопки «Заблокировать»/«Разблокировать»).
- WebSocket-тосты (`Locked`, `Saved`, `Delta`, `ElementLocked`).
- Экспорт JSON/DXF/DWG.

### Два клиента: Tauri + браузер

![Tauri + браузер: синхронизация](docs/screenshots/two-clients.png)

Алиса (Tauri) и Боб (браузер) работают с одним документом: блокировки, `delta`/`saved`, обновление координат.

### Нагрузочный тест (10 пользователей)

![load_test](docs/screenshots/load-test.png)

- 10 логинов (JWT), 9/9 конфликтов блокировки (409), 5/5 параллельных element-lock (200),
  100 WS-событий (`locked: 10`, `unlocked: 10`, `element_locked: 50`, `delta: 30`),
  финальная ревизия 3.

### Docker

![docker compose](docs/screenshots/docker.png)

`docker compose up --build` — PostgreSQL 16 + Actix Web (порт 8080), healthcheck `/health`.

## Запуск с PostgreSQL
1. Запустите PostgreSQL (например, через Docker):
```text
docker run -d --name aicad-pg -p 5432:5432 \
  -e POSTGRES_USER=aicad -e POSTGRES_PASSWORD=aicad \
  -e POSTGRES_DB=aicad postgres:16-alpine
```
2. Запустите сервер с feature `postgres`:
```text
DATABASE_URL=postgres://aicad:aicad@localhost:5432/aicad \
  cargo run -p aicad-server --features postgres
```
Реализация PostgreSQL (PgDocumentStore, PgLockManager) закрывает:

- транзакции при сохранении ревизий;
- защиту от гонки ревизий через pg_advisory_xact_lock;
- блокировки с TTL через колонки locked_by / lock_expires_at;
- индекс для быстрого чтения последней ревизии.

## Запуск через Docker

```bash
docker compose up --build
```
- postgres — PostgreSQL 16 (порт 5432).
- aicad-server — Actix Web (порт 8080), собран с --features postgres.
- Переменные окружения:
    - DATABASE_URL — postgres://aicad:aicad@postgres:5432/aicad.
    - JWT_SECRET — секрет для подписи JWT (по умолчанию dev-значение).
    - BIND — 0.0.0.0:8080.

Проверка:
```bash
curl -X POST http://localhost:8080/api/auth/login \
-H "content-type: application/json" \
-d '{"user":"alice"}'
```
## REST API

| Метод  | Путь                                           | Описание                                 |
|--------|------------------------------------------------|------------------------------------------|
| POST   | `/api/documents`                                 | Загрузить документ (JSON, DXF, DWG; формат определяется по `Content-Type` или сигнатуре)       |
| GET    | `/api/documents/{id}`                            | Получить последнюю ревизию               |
| GET    | `/api/documents/{id}/export?format=json\|dxf\|dwg` | Экспорт в выбранном формате (по умолчанию `aicad-json`) |
| POST   | `/api/documents/{id}/lock`                       | Взять блокировку (TTL)                   |
| DELETE | `/api/documents/{id}/lock`                       | Снять блокировку                         |
| GET    | `/ws/events`                                     | WebSocket-канал событий                  |
| POST   | `/api/documents/{id}/elements/{element_id}/lock` | Взять блокировку элемента                |
| DELETE | `/api/documents/{id}/elements/{element_id}/lock` | Снять блокировку элемента                |
| POST   | `/api/auth/login`               | Логин: `{ "user": "alice" }` → `{ "token": "...", "user": "alice" }` |

## Авторизация (JWT)

Все запросы к `/api/*` (кроме `POST /api/auth/login`) требуют заголовок
`Authorization: Bearer <token>`. Токен выдаёт `POST /api/auth/login`.

### Логин

```bash
curl -X POST http://127.0.0.1:8080/api/auth/login \
  -H "content-type: application/json" \
  -d '{"user":"alice"}'
```
  
Ответ:
```
{"token":"eyJ0eXAiOiJKV1Qi...","user":"alice"}
```
## Использование токена
```
TOKEN=$(curl -s -X POST http://127.0.0.1:8080/api/auth/login \
-H "content-type: application/json" \
-d '{"user":"alice"}' | jq -r .token)
```
```
curl -X POST http://127.0.0.1:8080/api/documents \
-H "content-type: application/json" \
-H "Authorization: Bearer $TOKEN" \
-d '{"format_version":1,"document_id":"pump-station-01","title":"Насосная станция","nodes":[],"connections":[]}'
```
## JWT_SECRET

Секрет для подписи токенов задаётся переменной окружения `JWT_SECRET`
(по умолчанию — `dev-secret-change-me` для локальной разработки):
```
JWT_SECRET=$(openssl rand -base64 32) cargo run -p aicad-server
```  
В продакшене обязательно задайте свой `JWT_SECRET` (не используйте
значение по умолчанию).

## Как это работает
- POST /api/auth/login — выдаёт JWT (sub = имя пользователя, exp = +1 час).
- extract_owner (в auth.rs) читает Authorization: Bearer <token>,
проверяет подпись и срок, возвращает LockOwner(sub).
- Без токена/с невалидным токеном — 401 Unauthorized.
- Владелец (LockOwner) используется для блокировок (acquire/release,
acquire_element/release_element) и проверки прав при сохранении.

## Блокировки: два уровня

AICAD поддерживает два уровня блокировок:

| Уровень | Метод | Эндпоинт | Семантика |
|---|---|---|---|
| Документ | `LockManager::acquire` | `POST /api/documents/{id}/lock` | Эксклюзивная: пока держится, другие не могут сохранять документ |
| Элемент | `LockManager::acquire_element` | `POST /api/documents/{id}/elements/{element_id}/lock` | Независимая: разные элементы можно редактировать параллельно |

Снятие — соответствующими `DELETE`-эндпоинтами.
```mermaid
graph TD
    REQ["POST /api/documents"] --> VAL["Валидация графа"]
    VAL --> DOCLOCK{"Документ заблокирован другим?"}
    DOCLOCK -->|да| E409["409 Conflict"]
    DOCLOCK -->|нет| DIFF["changed_elements (сравнение с prev)"]
    DIFF --> ELLOCK{"Изменённые элементы заблокированы другим?"}
    ELLOCK -->|да| E409
    ELLOCK -->|нет| SAVE["store (новая ревизия)"]
    SAVE --> EVENT["Event::Delta (changed)"]
```

## Форматы и IR (intermediate representation)

`Document` — каноническое представление схемы. Форматы — это **порты**
(`CadFormat`), а конкретные реализации (`AicadJsonFormat`, `DxfFormat`,
`DwgFormat`) — **адаптеры**.

### Контракт `CadFormat`

```rust
pub trait CadFormat: Send + Sync {
    fn format_id(&self) -> &'static str;
    fn format_name(&self) -> &'static str;
    fn can_parse(&self, data: &[u8]) -> bool;
    fn parse(&self, data: &[u8]) -> Result<Document, ParseError>;
    fn supports_write(&self) -> bool;
    fn serialize(&self, doc: &Document) -> Result<Vec<u8>, SerializeError>;
}
```
```mermaid
graph LR
    JSON["AICAD JSON (IR)"] <-->|AicadJsonFormat| DOC["Document"]
    DXF["DXF (AutoCAD)"] <-->|DxfFormat| DOC
    DWG["DWG (AutoCAD)"] <-->|DwgFormat| DOC
    DOC --> STORE["DocumentStore (ревизии)"]
```
## Реестр форматов
FormatRegistry (в aicad-kernel::format) хранит зарегистрированные форматы и
умеет определять формат по данным:
```
let registry = FormatRegistry::with_defaults(); // AicadJsonFormat + DxfFormat + DwgFormat)
let (doc, format_id) = registry.detect_and_parse(&bytes)?;
```
## Текущие и планируемые форматы

|  Формат                        | `format_id`       |Роль   | Статус                  |
| ------------------------------ | --------------- | --------- | -------------- |
| AICAD JSON (ЕСКД / ГОСТ Э3)    | `aicad-json`	  | Редактирование (IR) |Реализован               |
| DXF (AutoCAD)                  | `dxf`	         |Импорт/экспорт  |Реализован (через `acadrust`)|
| DWG (AutoCAD)                  | `dwg`            |Импорт/экспорт  |Реализован (через `acadrust`)|

### Роли форматов: импорт/экспорт vs редактирование

`Document` (JSON) — **канонический IR**, который **редактируется** в AICAD
(Vue + Tauri, синхронизация через WebSocket). DWG и DXF — это **форматы
импорта/экспорта**, а не редактирования:

- **Импорт**: пользователь загружает DXF/DWG → `FormatRegistry::detect_and_parse`
  → `DxfFormat::parse` / `DwgFormat::parse` → `Document` → сохраняется в
  `DocumentStore` (ревизия 1).
- **Редактирование**: только `Document` (JSON) — в UI (Vue/Tauri).
- **Экспорт**: `Document` → `DxfFormat::serialize` / `DwgFormat::serialize` →
  файл для CAD-системы.

**Почему так:** DWG — проприетарный формат (сложные чертежи могут быть
залицензированы). AICAD не пытается «редактировать DWG» — он **импортирует**
его в `Document` (IR), редактирует в AICAD, **экспортирует** обратно. Это
обхоит лицензионные ограничения: AICAD — не редактор DWG, а система
управления схемами с импортом/экспортом.

## Зачем IR
- **Совместимость: один Document для JSON, DXF, DWG — открыть DXF в AICAD,
отредактировать (в будущем), экспортировать обратно.
- **Расширяемость: новый формат — это новый адаптер CadFormat, без
изменения Kernel и server.
- **Редактирование: Document — то, что редактирует UI (Vue). В будущем —
редактирование JSON-схемы в браузере/Tauri с синхронизацией через WebSocket.
- **Маппинг CAD-сущностей (DXF → Document)

|acadrust               |Document   |Комментарий   |
|-----------------------|-----------|--------------|
|EntityType::Insert (блок)  |Node   |Блок = функциональный элемент   |
|EntityType::Line  |Connection   |Линия = связь между блоками   |
|EntityType::LwPolyline   |Connection (или несколько)   |Полилиния = шина/жгут   |
|EntityType::Text / MText   |метаданные Node   |Подписи   |
|EntityType::Circle, Arc   |Node (kind = "circle"/"arc")   |Если элемент схемы   |
		
Node.id / Connection.id — из handle сущности (стабильные).

### Как это работает в `Kernel::store_document`

1. **Валидация графа** (`check_connections`).
2. **Проверка блокировки документа.** Если документ явно заблокирован другим
   владельцем — `409 Conflict`. Если не заблокирован — идём дальше.
3. **Вычисление изменённых элементов** (`changed_elements`) — сравнение с
   предыдущей ревизией по `nodes` и `connections`.
4. **Проверка блокировок изменённых элементов.** Если изменённый элемент
   заблокирован другим владельцем — `409 Conflict`.
5. **Сохранение** новой ревизии.

Документ **не блокируется автоматически** при первом POST: блокировки только
явные (через `acquire` или `acquire_element`). Это позволяет двум
пользователям параллельно редактировать разные элементы.

### Сценарий использования

1. Алиса загружает документ (ревизия 1).
2. Алиса блокирует `pump-1`, Боб блокирует `tank-1` — оба успешно.
3. Боб пытается блокировать `pump-1` → `409`.
4. Алиса меняет `pump-1`, сохраняет → ревизия 2.
5. Боб меняет `tank-1`, сохраняет → ревизия 3.
6. Боб пытается изменить `pump-1` → `409` (элемент заблокирован Алисой).

### Задел на будущее

`LockManager` — трейт, поэтому расширение на другие уровни (например, группа
элементов или слой схемы) — это добавление методов в контракт, без изменения
`Kernel`.

## WebSocket-события
Формат: {"type": "\<kind>", ...}.

- `{"type": "locked", "document_id": "...", "owner": "alice"}`
- `{"type": "unlocked", "document_id": "...", "owner": "alice"}`
- `{"type": "saved", "document_id": "...", "revision": 2, "owner": "alice"}`
- `{"type": "element_locked", "document_id": "...", "element_id": "pump-1", "owner": "alice"}`
- `{"type": "element_unlocked", "document_id": "...", "element_id": "pump-1", "owner": "alice"}`
- `{"type": "delta", "document_id": "...", "revision": 2, "owner": "alice", "changed": ["pump-1"]}`

`delta` — минимальная дельта: `changed` содержит id изменённых узлов/соединений
(сравнение с предыдущей ревизией через `changed_elements`). Клиент может
обновить свою копию, не запрашивая весь документ (или, как в текущем UI,
подтянуть актуальную версию через `GET`).

## Тестирование

```text
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --check
```
Покрыто:

- валидация графа (отсутствующие узлы → 422 с диагностикой);
- сохранение и чтение ревизий;
- блокировки (захват, продление, снятие, TTL, конфликт → 409);
- экспорт JSON с X-Revision;
- сквозной E2E: POST → GET → lock → 409 для чужого → save → export → unlock;
- JWT (логин, 401) и element-lock (параллельное редактирование);
- delta (StoreResult.changed, DocumentEvent::Delta).

### Нагрузочные тесты

- **10+ пользователей** (`crates/aicad-server/examples/load_test.rs`,
  `tokio` + `reqwest` + `tokio-tungstenite`): 10 клиентов логинятся (JWT),
  подключаются к `/ws/events`, конкурируют за блокировки (документ/элемент),
  сохраняют ревизии, получают `delta`/`saved`.

  Результаты прогона:
    - 10 логинов (JWT) — ок;
    - блокировка документа: 1 владелец (200), остальные 9 → 409 (**9/9**);
    - сохранение владельцем → 201, `delta`/`saved` всем 10 (WebSocket);
    - параллельные блокировки элементов: 5 пользователей × 5 разных элементов
      → **5/5** по 200;
    - WebSocket-события: 100 (10 клиентов × ~10 событий): `locked: 10`,
      `unlocked: 10`, `element_locked: 50`, `delta: 30`;
    - финальная ревизия: 3 (без потерь).

- **Большая схема** (DXF / сгенерированный `Document` с N узлов/соединений):
  загрузка, валидация графа, сохранение, отображение SVG (pan/zoom/drag),
  `delta`/`changed_elements` на большом объёме.

## Вариант использования
1. Запустить сервер: cargo run -p aicad-server.
2. Запустить фронтенд:

- Вариант A (браузер): cd desktop/ui && python -m http.server 5173, открыть
http://localhost:5173 в двух окнах.
- Вариант B (Tauri): cd desktop && cargo tauri dev (второе окно — браузер).

3. Сценарий:
   1. Алиса: «Загрузить документ» → ревизия 1.
   2. Боб: «Загрузить документ» → ревизия 1.
   3. Алиса: «Взять блокировку» → Боб видит тост Locked: alice.
   4. Боб: попытка взять блокировку → 409.
   5. Алиса: перетащить насос на схеме (SVG) → координаты `x`/`y` обновляются →
         «Сохранить» → Боб видит `delta`/`saved` и обновлённые координаты.
   6. Алиса: «Экспорт JSON» → скачивается pump-station-01.json с X-Revision: 2.
   7. Алиса: «Снять блокировку» → Боб видит Unlocked.
   8. Боб: «Взять блокировку» → успешно.

4. Нагрузочный тест: `cargo run -p aicad-server --example load_test`
(сервер должен быть запущен).

## Структура репозитория
```text
.
├── Cargo.toml                  # workspace
├── Dockerfile                  # сборка через Docker
├── docker-compose.yml          # для сборки через Docker
├── .dockerignore               # для сборки через Docker
├── crates/
│   ├── aicad-protocol/         # модели данных
│   ├── aicad-graph/            # проверка графа
│   ├── aicad-kernel/           # валидация, ревизии, блокировки
│   └── aicad-server/           # Actix Web + WebSocket + Tauri
│       ├── examples 
│       │    ├─ large_schema.rs # нагрузочный тест на большой схеме
│       │    └─ load_test.rs    # нагрузочный тест (10+ пользователей)
│       ├── src/lib.rs          # configure, AppState, handlers
│       ├── src/auth.rs         # JWT: login, verify, extract_owner
│       ├── src/main.rs         # запуск (in-memory / PostgreSQL)
│       └── tests/e2e.rs        # сквозные тесты
├── desktop/
│   ├── ui/                     # Vue (index.html: таблица + SVG-схема, drag-and-drop)
│   └── src-tauri/              # Tauri 2 обёртка
└── docs/
    ├── screenshots/            # скриншоты UI, двух клиентов, load_test, Docker
    └── video/                  # демо-видео
```

## Ограничения

- Авторизация — JWT (`/api/auth/login`), секрет — `JWT_SECRET` (по умолчанию
  dev-значение). В продакшене — задать свой секрет.
- In-memory store теряет данные при перезапуске (для локальной разработки).
  Для продакшена — PostgreSQL (`--features postgres`).
- Блокировки на уровне документа и элемента (in-memory и PostgreSQL).
- DWG/DXF — импорт/экспорт (не редактирование); редактирование — только
  `Document` (JSON, IR).

## Направления развития

- **DWG/DXF: расширение маппинга.** Сейчас `Insert` → `Node`, `Line` →
  `Connection`; в планах — больше сущностей (`LwPolyline`, `Text`, `Circle`).

## Контекст и источники

Проект вырос из исследования архитектуры серверного ядра для веб-САПР,
которое я оформил в виде курса на Gurufy (совместно с AI):

- [Архитектура AICAD: проектирование CAD-сервера на Rust, Actix Web, Tauri и Vue](https://gurufy.ru/course/tq14qw-rust-server-umnyy-dobavim-dwg?article=1)

Курс содержит подробные главы по:
- проектированию четырёх крейтов (`protocol`, `graph`, `kernel`, `server`);
- работе с PostgreSQL (миграции, транзакции, `pg_advisory_xact_lock`);
- CI и архитектурным барьерам;
- E2E-тестированию.

В README описана **реализация**, которая соответствует этой архитектуре.