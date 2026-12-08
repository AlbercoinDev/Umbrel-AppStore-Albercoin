//! Sending files with the LocalSend core client.
//!
//! Adapted from the LocalSend CLI `send_task.rs` (Apache-2.0).

use crate::state::{AppState, Peer, Transfer, TransferFile};
use crate::util::now_secs;
use bytes::Bytes;
use futures_util::StreamExt;
use localsend::http::client::v2::LsHttpClientV2;
use localsend::http::client::ClientError;
use localsend::http::dto_v2::PrepareUploadRequestDtoV2;
use localsend::model::discovery::ProtocolType;
use localsend::model::transfer::{FileContent, FileDto};
use localsend::reqwest;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

pub struct SendFile {
    pub dto: FileDto,
    pub path: PathBuf,
}

fn upload_body(content: FileContent, progress: impl Fn(u64) + Send + 'static) -> reqwest::Body {
    let mut sent = 0u64;
    let stream = content.into_stream().map(move |chunk| {
        let chunk = chunk?;
        sent += chunk.len() as u64;
        progress(sent);
        Ok::<Bytes, anyhow::Error>(chunk)
    });
    reqwest::Body::wrap_stream(stream)
}

fn update_file(
    state: &Arc<AppState>,
    transfer_id: &str,
    file_id: &str,
    status: &str,
    received: Option<u64>,
    error: Option<String>,
) {
    let mut transfers = state.transfers.write().unwrap();
    if let Some(transfer) = transfers.get_mut(transfer_id) {
        if let Some(file) = transfer.files.iter_mut().find(|file| file.id == file_id) {
            file.status = status.to_string();
            if let Some(received) = received {
                file.received = received;
            }
            if error.is_some() {
                file.error = error;
            }
        }
        transfer.done_bytes = transfer.files.iter().map(|file| file.received).sum();
    }
}

fn set_status(state: &Arc<AppState>, transfer_id: &str, status: &str, error: Option<String>) {
    let mut transfers = state.transfers.write().unwrap();
    if let Some(transfer) = transfers.get_mut(transfer_id) {
        transfer.status = status.to_string();
        if error.is_some() {
            transfer.error = error;
        }
        if status == "done" || status == "error" || status == "cancelled" || status == "declined" {
            transfer.finished_at = Some(now_secs());
            transfer.done_bytes = transfer.files.iter().map(|file| file.received).sum();
        }
    }
    drop(transfers);
    state.refresh();
}

pub fn spawn_send(
    state: Arc<AppState>,
    transfer_id: String,
    peer: Peer,
    files: Vec<SendFile>,
    pin: Option<String>,
    cleanup: Option<PathBuf>,
) {
    let total: u64 = files.iter().map(|file| file.dto.size).sum();
    let message = if files.len() == 1 {
        files[0].dto.preview.clone()
    } else {
        None
    };
    let entries: Vec<TransferFile> = files
        .iter()
        .map(|file| TransferFile {
            id: file.dto.id.clone(),
            name: file.dto.file_name.clone(),
            size: file.dto.size,
            received: 0,
            status: "pending".to_string(),
            error: None,
        })
        .collect();
    state.transfers.write().unwrap().insert(
        transfer_id.clone(),
        Transfer {
            id: transfer_id.clone(),
            session_id: String::new(),
            direction: "send".to_string(),
            peer_alias: peer.alias.clone(),
            peer_fingerprint: peer.fingerprint.clone(),
            files: entries,
            total_bytes: total,
            done_bytes: 0,
            status: "preparing".to_string(),
            error: None,
            message,
            started_at: now_secs(),
            finished_at: None,
        },
    );
    let cancel = CancellationToken::new();
    state
        .sends
        .write()
        .unwrap()
        .insert(transfer_id.clone(), cancel.clone());
    state.refresh();

    tokio::spawn(async move {
        let result = run_send(
            &state,
            &transfer_id,
            &peer,
            files,
            pin.as_deref(),
            cancel.clone(),
        )
        .await;
        state.sends.write().unwrap().remove(&transfer_id);
        if let Some(dir) = cleanup {
            let _ = std::fs::remove_dir_all(dir);
        }
        match result {
            Ok(()) => {}
            Err(SendError::Cancelled) => set_status(&state, &transfer_id, "cancelled", None),
            Err(SendError::PinRequired) => set_status(
                &state,
                &transfer_id,
                "pin_required",
                Some("El receptor requiere un PIN. Configúralo en Ajustes (PIN de envío) y vuelve a intentarlo.".to_string()),
            ),
            Err(SendError::Declined) => set_status(&state, &transfer_id, "declined", Some("El receptor rechazó la transferencia".to_string())),
            Err(SendError::Message(message)) => set_status(&state, &transfer_id, "error", Some(message)),
        }
    });
}

enum SendError {
    Cancelled,
    PinRequired,
    Declined,
    Message(String),
}

impl From<ClientError> for SendError {
    fn from(error: ClientError) -> Self {
        match error {
            ClientError::Cancelled => SendError::Cancelled,
            ClientError::StatusCode(err) => match err.status {
                401 => SendError::PinRequired,
                403 => SendError::Declined,
                409 => SendError::Message(
                    "El receptor está ocupado con otra transferencia".to_string(),
                ),
                429 => SendError::Message("Demasiados intentos de PIN".to_string()),
                status => SendError::Message(format!("El receptor respondió con estado {status}")),
            },
            other => SendError::Message(other.to_string()),
        }
    }
}

async fn run_send(
    state: &Arc<AppState>,
    transfer_id: &str,
    peer: &Peer,
    files: Vec<SendFile>,
    pin: Option<&str>,
    cancel: CancellationToken,
) -> Result<(), SendError> {
    let identity = state.identity.read().unwrap().clone();
    let protocol = if peer.protocol == "http" {
        ProtocolType::Http
    } else {
        ProtocolType::Https
    };
    let expected = if protocol == ProtocolType::Https {
        Some(peer.fingerprint.clone())
    } else {
        None
    };
    let client = LsHttpClientV2::try_new(&identity.key_pem, &identity.cert_pem, expected, None)
        .map_err(|error| SendError::Message(error.to_string()))?;

    let mut file_map: HashMap<String, FileDto> = HashMap::new();
    let mut sources: HashMap<String, PathBuf> = HashMap::new();
    for file in files {
        sources.insert(file.dto.id.clone(), file.path);
        file_map.insert(file.dto.id.clone(), file.dto);
    }

    set_status(state, transfer_id, "sending", None);
    let payload = PrepareUploadRequestDtoV2 {
        info: identity.register_dto(),
        files: file_map.clone(),
    };
    let prepared = client
        .prepare_upload(
            protocol,
            &peer.ip,
            peer.port,
            None,
            payload,
            pin,
            cancel.clone(),
        )
        .await
        .map_err(SendError::from)?;

    let Some(response) = prepared.response else {
        // The receiver accepted the request without uploading files. This is
        // how LocalSend acknowledges an inline text message.
        for file in file_map.values() {
            update_file(state, transfer_id, &file.id, "done", Some(file.size), None);
        }
        set_status(state, transfer_id, "done", None);
        return Ok(());
    };
    if prepared.status_code != 200 || response.files.is_empty() {
        return Err(SendError::Message(
            "Respuesta de preparación de subida no válida".to_string(),
        ));
    }

    for file in file_map.values() {
        if !response.files.contains_key(&file.id) {
            update_file(state, transfer_id, &file.id, "declined", None, None);
        }
    }

    let mut file_ids: Vec<String> = response.files.keys().cloned().collect();
    file_ids.sort_by_key(|id| {
        file_map
            .get(id)
            .map(|f| f.file_name.clone())
            .unwrap_or_default()
    });

    let mut sent_bytes = 0u64;
    for file_id in file_ids {
        let token = response.files[&file_id].clone();
        let file = match file_map.get(&file_id) {
            Some(file) => file.clone(),
            None => continue,
        };
        let path = match sources.remove(&file_id) {
            Some(path) => path,
            None => continue,
        };

        let base = sent_bytes;
        let last = Arc::new(Mutex::new(Instant::now()));
        let body = {
            let state = state.clone();
            let transfer_id = transfer_id.to_string();
            let file_id = file_id.clone();
            upload_body(FileContent::Path(path), move |bytes_of_file| {
                let written = base + bytes_of_file;
                {
                    let mut transfers = state.transfers.write().unwrap();
                    if let Some(transfer) = transfers.get_mut(&transfer_id) {
                        if let Some(entry) =
                            transfer.files.iter_mut().find(|entry| entry.id == file_id)
                        {
                            entry.received = written;
                            entry.status = "sending".to_string();
                        }
                        transfer.done_bytes = transfer.files.iter().map(|f| f.received).sum();
                    }
                }
                let mut last = last.lock().unwrap();
                if last.elapsed() > Duration::from_millis(300) {
                    *last = Instant::now();
                    drop(last);
                    state.refresh();
                }
            })
        };

        match client
            .upload(
                protocol,
                &peer.ip,
                peer.port,
                None,
                &response.session_id,
                &file_id,
                &token,
                body,
                cancel.clone(),
            )
            .await
        {
            Ok(()) => {
                sent_bytes += file.size;
                update_file(state, transfer_id, &file_id, "done", Some(file.size), None);
                state.refresh();
            }
            Err(ClientError::Cancelled) => return Err(SendError::Cancelled),
            Err(error) => {
                update_file(
                    state,
                    transfer_id,
                    &file_id,
                    "error",
                    None,
                    Some(error.to_string()),
                );
                let _ = client
                    .cancel(protocol, &peer.ip, peer.port, &response.session_id)
                    .await;
                return Err(SendError::from(error));
            }
        }
    }

    set_status(state, transfer_id, "done", None);
    Ok(())
}
