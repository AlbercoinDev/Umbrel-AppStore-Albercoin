use crate::core::resolve_peer;
use crate::files::{list_files, resolve_file};
use crate::send::{spawn_send, SendFile};
use crate::settings::QuickSave;
use crate::state::{AppState, Transfer};
use crate::util::now_secs;
use axum::body::Body;
use axum::extract::{Multipart, Path as AxumPath, Query, Request, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::middleware::{self, Next};
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use futures_util::StreamExt;
use localsend::http::server::v2::PrepareUploadDecisionV2;
use localsend::model::transfer::FileDto;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio_stream::wrappers::BroadcastStream;
use tokio_util::io::ReaderStream;
use tower_http::services::fs::{ServeDir, ServeFile};
use uuid::Uuid;

type ApiResult = Result<Json<Value>, (StatusCode, Json<Value>)>;

fn error(status: StatusCode, message: impl Into<String>) -> (StatusCode, Json<Value>) {
    (status, Json(json!({ "error": message.into() })))
}

pub fn router(state: Arc<AppState>) -> Router {
    let public = Router::new().route("/api/health", get(health));

    let protected = Router::new()
        .route("/api/state", get(state_handler))
        .route("/api/settings", put(settings_handler))
        .route("/api/events", get(events))
        .route("/api/peers", post(peer_add))
        .route("/api/peers/{fingerprint}", delete(peer_remove))
        .route("/api/pending/{id}/accept", post(pending_accept))
        .route("/api/pending/{id}/decline", post(pending_decline))
        .route("/api/send", post(send_handler))
        .route("/api/transfers/{id}/cancel", post(cancel_handler))
        .route("/api/files", get(files_handler))
        .route("/api/files/download", get(download_handler))
        .layer(middleware::from_fn_with_state(state.clone(), auth));

    let mut app = Router::new().merge(public).merge(protected);

    if let Some(dir) = state.static_dir.clone() {
        if dir.is_dir() {
            let index = dir.join("index.html");
            app = app.fallback_service(ServeDir::new(dir).not_found_service(ServeFile::new(index)));
        }
    }

    app.with_state(state)
}

async fn auth(State(state): State<Arc<AppState>>, req: Request, next: Next) -> Response {
    if state.api_token.is_empty() || req.uri().path() == "/api/health" {
        return next.run(req).await;
    }
    let expected = format!("Bearer {}", state.api_token);
    let authorized = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .map(|value| value == expected)
        .unwrap_or(false);
    if authorized {
        next.run(req).await
    } else {
        error(StatusCode::UNAUTHORIZED, "unauthorized").into_response()
    }
}

async fn health(State(state): State<Arc<AppState>>) -> Json<Value> {
    let listening = state.server.lock().unwrap().is_some();
    Json(json!({
        "ok": listening,
        "version": env!("CARGO_PKG_VERSION"),
        "fingerprint": state.identity.read().unwrap().fingerprint,
        "listening": listening,
        "port": state.settings.read().unwrap().port,
    }))
}

async fn state_handler(State(state): State<Arc<AppState>>) -> Json<Value> {
    Json(state.snapshot())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SettingsUpdate {
    alias: Option<String>,
    pin: Option<String>,
    send_pin: Option<String>,
    quick_save: Option<QuickSave>,
}

async fn settings_handler(
    State(state): State<Arc<AppState>>,
    Json(update): Json<SettingsUpdate>,
) -> ApiResult {
    let mut settings = state.settings.read().unwrap().clone();
    let mut restart = false;

    if let Some(alias) = update.alias {
        let alias = alias.trim();
        if !alias.is_empty() && alias != settings.alias {
            settings.alias = alias.to_string();
            restart = true;
        }
    }
    if let Some(pin) = update.pin {
        let new_pin = if pin.trim().is_empty() {
            None
        } else {
            Some(pin.trim().to_string())
        };
        if new_pin != settings.pin {
            settings.pin = new_pin;
            restart = true;
        }
    }
    if let Some(pin) = update.send_pin {
        settings.send_pin = if pin.trim().is_empty() {
            None
        } else {
            Some(pin.trim().to_string())
        };
    }
    if let Some(quick_save) = update.quick_save {
        settings.quick_save = quick_save;
    }

    settings
        .save(&state.data_dir)
        .map_err(|err| error(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()))?;
    *state.settings.write().unwrap() = settings;
    state.refresh();

    if restart {
        if std::env::var("LOCALSEND_NO_RESTART").is_err() {
            tokio::spawn(async {
                tokio::time::sleep(Duration::from_millis(700)).await;
                std::process::exit(1);
            });
        }
        return Ok(Json(json!({ "ok": true, "restartRequired": true })));
    }

    Ok(Json(json!({ "ok": true, "restartRequired": false })))
}

async fn events(
    State(state): State<Arc<AppState>>,
) -> Sse<impl futures_util::Stream<Item = Result<SseEvent, Infallible>>> {
    let receiver = state.events.subscribe();
    let stream = BroadcastStream::new(receiver).filter_map(|item| async move {
        match item {
            Ok(event) => {
                let data = serde_json::to_string(&event).ok()?;
                Some(Ok(SseEvent::default().data(data)))
            }
            Err(_) => None,
        }
    });
    Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
}

#[derive(Deserialize)]
struct PeerAdd {
    ip: String,
    port: Option<u16>,
}

async fn peer_add(State(state): State<Arc<AppState>>, Json(body): Json<PeerAdd>) -> ApiResult {
    let reference = format!(
        "{}:{}",
        body.ip.trim(),
        body.port.unwrap_or(state.settings.read().unwrap().port)
    );
    let peer = resolve_peer(&state, &reference)
        .await
        .map_err(|err| error(StatusCode::BAD_GATEWAY, format!("No se pudo contactar: {err}")))?;
    Ok(Json(json!(peer)))
}

async fn peer_remove(
    State(state): State<Arc<AppState>>,
    AxumPath(fingerprint): AxumPath<String>,
) -> ApiResult {
    let removed = state
        .peers
        .write()
        .unwrap()
        .remove(&fingerprint)
        .is_some();
    state.refresh();
    Ok(Json(json!({ "removed": removed })))
}

async fn pending_accept(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult {
    let pending = state.pending.write().unwrap().remove(&id);
    let Some(mut pending) = pending else {
        return Err(error(StatusCode::NOT_FOUND, "pending request not found"));
    };
    let ids: HashSet<String> = pending.files.iter().map(|file| file.id.clone()).collect();
    let Some(decision) = pending.decision.take() else {
        return Err(error(StatusCode::CONFLICT, "request already answered"));
    };
    if decision
        .send(PrepareUploadDecisionV2::Accept(ids))
        .is_err()
    {
        state.refresh();
        return Err(error(StatusCode::GONE, "sender is no longer connected"));
    }
    let transfer = Transfer {
        id: pending.id.clone(),
        session_id: pending.id.clone(),
        direction: "receive".to_string(),
        peer_alias: pending.alias,
        peer_fingerprint: pending.fingerprint,
        files: pending.files,
        total_bytes: pending.total_bytes,
        done_bytes: 0,
        status: "receiving".to_string(),
        error: None,
        started_at: now_secs(),
        finished_at: None,
    };
    state
        .transfers
        .write()
        .unwrap()
        .insert(transfer.id.clone(), transfer);
    state
        .sessions
        .write()
        .unwrap()
        .insert(pending.id.clone(), pending.id.clone());
    state.refresh();
    Ok(Json(json!({ "ok": true })))
}

async fn pending_decline(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult {
    let pending = state.pending.write().unwrap().remove(&id);
    let Some(mut pending) = pending else {
        return Err(error(StatusCode::NOT_FOUND, "pending request not found"));
    };
    if let Some(decision) = pending.decision.take() {
        let _ = decision.send(PrepareUploadDecisionV2::Decline);
    }
    state.refresh();
    Ok(Json(json!({ "ok": true })))
}

async fn send_handler(
    State(state): State<Arc<AppState>>,
    mut multipart: Multipart,
) -> ApiResult {
    let outbox = state
        .data_dir
        .join("outbox")
        .join(Uuid::new_v4().to_string());
    tokio::fs::create_dir_all(&outbox)
        .await
        .map_err(|err| error(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()))?;

    let mut peer_reference: Option<String> = None;
    let mut pin: Option<String> = None;
    let mut files: Vec<SendFile> = Vec::new();

    let result: Result<(), (StatusCode, Json<Value>)> = async {
        while let Some(mut field) = multipart
            .next_field()
            .await
            .map_err(|err| error(StatusCode::BAD_REQUEST, err.to_string()))?
        {
            match field.name() {
                Some("peer") => {
                    peer_reference = Some(
                        field
                            .text()
                            .await
                            .map_err(|err| error(StatusCode::BAD_REQUEST, err.to_string()))?,
                    );
                }
                Some("pin") => {
                    let value = field
                        .text()
                        .await
                        .map_err(|err| error(StatusCode::BAD_REQUEST, err.to_string()))?;
                    pin = if value.trim().is_empty() {
                        None
                    } else {
                        Some(value.trim().to_string())
                    };
                }
                Some("files") => {
                    let original = field.file_name().unwrap_or("file").to_string();
                    let dto_name = original
                        .rsplit(['/', '\\'])
                        .next()
                        .unwrap_or("file")
                        .to_string();
                    let path = crate::util::unique_path(&outbox, &dto_name);
                    let mut file = tokio::fs::File::create(&path)
                        .await
                        .map_err(|err| error(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()))?;
                    while let Some(chunk) = field
                        .chunk()
                        .await
                        .map_err(|err| error(StatusCode::BAD_REQUEST, err.to_string()))?
                    {
                        file.write_all(&chunk)
                            .await
                            .map_err(|err| error(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()))?;
                    }
                    file.flush()
                        .await
                        .map_err(|err| error(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()))?;
                    let size = tokio::fs::metadata(&path)
                        .await
                        .map_err(|err| error(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()))?
                        .len();
                    let file_type = mime_guess::from_path(&dto_name)
                        .first_or_octet_stream()
                        .to_string();
                    files.push(SendFile {
                        dto: FileDto {
                            id: Uuid::new_v4().to_string(),
                            file_name: dto_name,
                            size,
                            file_type,
                            sha256: None,
                            preview: None,
                            metadata: None,
                        },
                        path,
                    });
                }
                _ => {}
            }
        }
        Ok(())
    }
    .await;

    if let Err(err) = result {
        let _ = tokio::fs::remove_dir_all(&outbox).await;
        return Err(err);
    }

    let Some(reference) = peer_reference else {
        let _ = tokio::fs::remove_dir_all(&outbox).await;
        return Err(error(StatusCode::BAD_REQUEST, "missing peer"));
    };
    if files.is_empty() {
        let _ = tokio::fs::remove_dir_all(&outbox).await;
        return Err(error(StatusCode::BAD_REQUEST, "no files"));
    }

    let peer = match resolve_peer(&state, &reference).await {
        Ok(peer) => peer,
        Err(err) => {
            let _ = tokio::fs::remove_dir_all(&outbox).await;
            return Err(error(
                StatusCode::BAD_GATEWAY,
                format!("No se pudo contactar con el dispositivo: {err}"),
            ));
        }
    };

    let pin = pin.or_else(|| state.settings.read().unwrap().send_pin_opt());
    let transfer_id = Uuid::new_v4().to_string();
    spawn_send(
        state.clone(),
        transfer_id.clone(),
        peer,
        files,
        pin,
        Some(outbox),
    );
    Ok(Json(json!({ "transferId": transfer_id })))
}

async fn cancel_handler(
    State(state): State<Arc<AppState>>,
    AxumPath(id): AxumPath<String>,
) -> ApiResult {
    let token = state.sends.read().unwrap().get(&id).cloned();
    let Some(token) = token else {
        return Err(error(StatusCode::NOT_FOUND, "transfer not found"));
    };
    token.cancel();
    Ok(Json(json!({ "ok": true })))
}

async fn files_handler(State(state): State<Arc<AppState>>) -> Json<Value> {
    let destination = state.settings.read().unwrap().destination_path();
    let _ = std::fs::create_dir_all(&destination);
    Json(json!({ "files": list_files(&destination) }))
}

#[derive(Deserialize)]
struct DownloadQuery {
    path: String,
}

async fn download_handler(
    State(state): State<Arc<AppState>>,
    Query(query): Query<DownloadQuery>,
    headers: HeaderMap,
) -> Response {
    let destination = state.settings.read().unwrap().destination_path();
    let Some(path) = resolve_file(&destination, &query.path) else {
        return error(StatusCode::NOT_FOUND, "file not found").into_response();
    };
    let mut file = match tokio::fs::File::open(&path).await {
        Ok(file) => file,
        Err(_) => return error(StatusCode::NOT_FOUND, "file not found").into_response(),
    };
    let metadata = match file.metadata().await {
        Ok(metadata) => metadata,
        Err(_) => return error(StatusCode::INTERNAL_SERVER_ERROR, "metadata").into_response(),
    };
    let size = metadata.len();
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().replace('"', ""))
        .unwrap_or_else(|| "file".to_string());
    let content_type = mime_guess::from_path(&path)
        .first_or_octet_stream()
        .to_string();

    let range = headers
        .get(header::RANGE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| parse_range(value, size));

    if let Some((start, end)) = range {
        if file.seek(std::io::SeekFrom::Start(start)).await.is_err() {
            return error(StatusCode::INTERNAL_SERVER_ERROR, "seek").into_response();
        }
        let length = end - start + 1;
        let stream = ReaderStream::new(file.take(length));
        Response::builder()
            .status(StatusCode::PARTIAL_CONTENT)
            .header(header::CONTENT_TYPE, content_type)
            .header(header::ACCEPT_RANGES, "bytes")
            .header(
                header::CONTENT_RANGE,
                format!("bytes {start}-{end}/{size}"),
            )
            .header(header::CONTENT_LENGTH, length.to_string())
            .header(
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{name}\""),
            )
            .body(Body::from_stream(stream))
            .unwrap()
    } else {
        Response::builder()
            .header(header::CONTENT_TYPE, content_type)
            .header(header::ACCEPT_RANGES, "bytes")
            .header(header::CONTENT_LENGTH, size.to_string())
            .header(
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{name}\""),
            )
            .body(Body::from_stream(ReaderStream::new(file)))
            .unwrap()
    }
}

fn parse_range(value: &str, size: u64) -> Option<(u64, u64)> {
    let value = value.strip_prefix("bytes=")?;
    let (start, end) = value.split_once('-')?;
    if start.is_empty() {
        let suffix: u64 = end.parse().ok()?;
        if suffix == 0 || size == 0 {
            return None;
        }
        let start = size.saturating_sub(suffix);
        return Some((start, size - 1));
    }
    let start: u64 = start.parse().ok()?;
    let end: u64 = if end.is_empty() {
        size.saturating_sub(1)
    } else {
        end.parse().ok()?
    };
    if start > end || start >= size {
        return None;
    }
    Some((start, end.min(size - 1)))
}
