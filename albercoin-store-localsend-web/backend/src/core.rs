//! LocalSend core integration: protocol server, discovery and event handling.
//!
//! The serve/event logic is adapted from the LocalSend CLI and the
//! `serve` command submitted upstream (Apache-2.0, localsend/localsend).

use crate::settings::{QuickSave, MAX_MESSAGE_BYTES};
use crate::state::{AppState, Peer, Transfer, TransferFile};
use crate::util::{now_secs, unique_path};
use localsend::discovery::{DeviceIdentity, DiscoveredDevice, DiscoveryConfig, DiscoveryEvent};
use localsend::http::dto_v2::RegisterDtoV2;
use localsend::http::server::common::save::FileUploadTarget;
use localsend::http::server::v2::{PrepareUploadDecisionV2, ServerEventV2, SessionEndReasonV2};
use localsend::http::server::web::WebConfig;
use localsend::http::server::{start_with_port, ServerConfigV2};
use localsend::model::transfer::FileDto;
use localsend::multicast::{DEFAULT_MULTICAST_GROUP, DEFAULT_MULTICAST_GROUP_V6, DEFAULT_PORT};
use localsend::util::interface::InterfaceFilter;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, oneshot};
use tokio::time::interval;

fn device_type_string(
    device_type: Option<localsend::model::discovery::DeviceType>,
) -> Option<String> {
    device_type.map(|value| format!("{value:?}"))
}

fn upsert_peer_from_register(
    state: &Arc<AppState>,
    ip: &str,
    info: &RegisterDtoV2,
    confirmed: bool,
    manual: bool,
) {
    let peer = Peer {
        fingerprint: info.fingerprint.clone(),
        alias: info.alias.clone(),
        device_model: info.device_model.clone(),
        device_type: device_type_string(info.device_type.clone()),
        ip: ip.to_string(),
        port: info.port,
        protocol: info.protocol.as_str().to_string(),
        confirmed,
        manual,
        last_seen: now_secs(),
    };
    state
        .peers
        .write()
        .unwrap()
        .insert(peer.fingerprint.clone(), peer);
}

fn upsert_peer_from_discovery(state: &Arc<AppState>, device: &DiscoveredDevice, confirmed: bool) {
    let Some(channel) = device.channel.http() else {
        return;
    };
    let peer = Peer {
        fingerprint: device.fingerprint.clone(),
        alias: device.alias.clone(),
        device_model: device.device_model.clone(),
        device_type: device_type_string(device.device_type.clone()),
        ip: channel.host.clone(),
        port: channel.port,
        protocol: channel.protocol.as_str().to_string(),
        confirmed,
        manual: false,
        last_seen: now_secs(),
    };
    state
        .peers
        .write()
        .unwrap()
        .insert(peer.fingerprint.clone(), peer);
}

fn transfer_files(
    files: &HashMap<String, localsend::model::transfer::FileDto>,
) -> Vec<TransferFile> {
    let mut entries: Vec<TransferFile> = files
        .values()
        .map(|file| TransferFile {
            id: file.id.clone(),
            name: file.file_name.clone(),
            size: file.size,
            received: 0,
            status: "pending".to_string(),
            error: None,
        })
        .collect();
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    entries
}

/// LocalSend represents an inline text message as one text file with the
/// message embedded in `preview`. This mirrors the official app's detection.
fn message_preview(files: &HashMap<String, FileDto>) -> Option<String> {
    if files.len() != 1 {
        return None;
    }
    let file = files.values().next()?;
    let file_type = file.file_type.to_ascii_lowercase();
    if !(file_type == "text" || file_type.starts_with("text/")) {
        return None;
    }
    if file.size > MAX_MESSAGE_BYTES {
        return None;
    }
    let preview = file.preview.as_ref()?;
    if preview.len() as u64 > MAX_MESSAGE_BYTES {
        return None;
    }
    Some(preview.clone())
}

fn create_message_transfer(
    state: &Arc<AppState>,
    session_id: &str,
    alias: &str,
    fingerprint: &str,
    files: &HashMap<String, FileDto>,
    message: String,
) {
    let mut entries = transfer_files(files);
    for entry in entries.iter_mut() {
        entry.status = "done".to_string();
        entry.received = entry.size;
    }
    let total = entries.iter().map(|file| file.size).sum();
    let transfer = Transfer {
        id: session_id.to_string(),
        session_id: session_id.to_string(),
        direction: "receive".to_string(),
        peer_alias: alias.to_string(),
        peer_fingerprint: fingerprint.to_string(),
        files: entries,
        total_bytes: total,
        done_bytes: total,
        status: "done".to_string(),
        error: None,
        message: Some(message),
        started_at: now_secs(),
        finished_at: Some(now_secs()),
    };
    state
        .transfers
        .write()
        .unwrap()
        .insert(session_id.to_string(), transfer);
    state.refresh();
}

fn create_receive_transfer(
    state: &Arc<AppState>,
    session_id: &str,
    alias: &str,
    fingerprint: &str,
    files: &HashMap<String, localsend::model::transfer::FileDto>,
) -> String {
    let transfer_id = session_id.to_string();
    let files = transfer_files(files);
    let total = files.iter().map(|file| file.size).sum();
    let transfer = Transfer {
        id: transfer_id.clone(),
        session_id: session_id.to_string(),
        direction: "receive".to_string(),
        peer_alias: alias.to_string(),
        peer_fingerprint: fingerprint.to_string(),
        files,
        total_bytes: total,
        done_bytes: 0,
        status: "receiving".to_string(),
        error: None,
        message: None,
        started_at: now_secs(),
        finished_at: None,
    };
    state
        .transfers
        .write()
        .unwrap()
        .insert(transfer_id.clone(), transfer);
    state
        .sessions
        .write()
        .unwrap()
        .insert(session_id.to_string(), transfer_id.clone());
    state.refresh();
    transfer_id
}

pub async fn start_core(state: Arc<AppState>) -> anyhow::Result<()> {
    let settings = state.settings.read().unwrap().clone();
    let identity = state.identity.read().unwrap().clone();

    let (event_tx, event_rx) = mpsc::channel::<ServerEventV2>(64);
    let (stop_tx, stop_rx) = oneshot::channel::<()>();
    let server = start_with_port(
        settings.port,
        Some(identity.tls_config()),
        identity.client_info(),
        None,
        Some(ServerConfigV2 {
            pin: settings.pin_opt(),
            verify_checksums: true,
            event_tx,
        }),
        WebConfig::default(),
        stop_rx,
    )
    .await?;

    tracing::info!("LocalSend protocol listening on port {}", server.port());
    *state.server.lock().unwrap() = Some(server);
    // Keep the stop sender alive for the process lifetime.
    std::mem::forget(stop_tx);

    tokio::spawn(server_events(state.clone(), event_rx));
    Ok(())
}

async fn server_events(state: Arc<AppState>, mut rx: mpsc::Receiver<ServerEventV2>) {
    while let Some(event) = rx.recv().await {
        match event {
            ServerEventV2::Register { ip, info } => {
                upsert_peer_from_register(&state, &ip.to_string(), &info, true, false);
                state.refresh();
            }
            ServerEventV2::PrepareUpload {
                session_id,
                ip,
                info,
                sender_fingerprint,
                files,
                decision_tx,
            } => {
                let fingerprint = sender_fingerprint
                    .clone()
                    .unwrap_or_else(|| info.fingerprint.clone());
                let settings = state.settings.read().unwrap().clone();
                let known = state.peers.read().unwrap().contains_key(&fingerprint);
                upsert_peer_from_register(&state, &ip.to_string(), &info, true, false);
                let message = message_preview(&files);
                let accept = match settings.quick_save {
                    QuickSave::All => true,
                    QuickSave::Paired => known,
                    QuickSave::Off => false,
                };

                if accept {
                    if let Some(message) = message.clone() {
                        // The official app accepts no files for an inline message.
                        if decision_tx
                            .send(PrepareUploadDecisionV2::Accept(HashSet::new()))
                            .is_ok()
                        {
                            create_message_transfer(
                                &state,
                                &session_id,
                                &info.alias,
                                &fingerprint,
                                &files,
                                message,
                            );
                        }
                    } else {
                        let ids: HashSet<String> = files.keys().cloned().collect();
                        if decision_tx
                            .send(PrepareUploadDecisionV2::Accept(ids))
                            .is_ok()
                        {
                            create_receive_transfer(
                                &state,
                                &session_id,
                                &info.alias,
                                &fingerprint,
                                &files,
                            );
                        }
                    }
                } else {
                    let entries = transfer_files(&files);
                    let total = entries.iter().map(|file| file.size).sum();
                    let pending = crate::state::Pending {
                        id: session_id.clone(),
                        alias: info.alias.clone(),
                        ip: ip.to_string(),
                        fingerprint,
                        files: entries,
                        total_bytes: total,
                        created_at: now_secs(),
                        message,
                        decision: Some(decision_tx),
                    };
                    state
                        .pending
                        .write()
                        .unwrap()
                        .insert(session_id.clone(), pending);
                    state.refresh();
                }
            }
            ServerEventV2::FileUpload {
                session_id,
                file_id,
                file,
                target_tx,
            } => {
                handle_file_upload(&state, session_id, file_id, file, target_tx);
            }
            ServerEventV2::SessionEnd { session_id, reason } => {
                finish_receive(&state, &session_id, reason);
            }
            ServerEventV2::PrepareUploadAborted { session_id } => {
                if let Some(pending) = state.pending.write().unwrap().remove(&session_id) {
                    tracing::info!("{} aborted the request", pending.alias);
                }
                if let Some(transfer_id) = state.sessions.write().unwrap().remove(&session_id) {
                    if let Some(transfer) = state.transfers.write().unwrap().get_mut(&transfer_id) {
                        if transfer.status == "receiving" {
                            transfer.status = "cancelled".to_string();
                            transfer.finished_at = Some(now_secs());
                        }
                    }
                }
                state.refresh();
            }
            ServerEventV2::CancelReceived { .. } => {}
            ServerEventV2::ListenerFailed { error } => {
                tracing::error!("LocalSend listener failed: {error}");
                state.emit("error", Some(serde_json::json!({ "message": error })));
            }
        }
    }
}

fn handle_file_upload(
    state: &Arc<AppState>,
    session_id: String,
    file_id: String,
    file: localsend::model::transfer::FileDto,
    target_tx: oneshot::Sender<FileUploadTarget>,
) {
    let Some(transfer_id) = state.sessions.read().unwrap().get(&session_id).cloned() else {
        return;
    };
    let destination = state.settings.read().unwrap().destination_path();
    if let Err(error) = std::fs::create_dir_all(&destination) {
        tracing::error!("Could not create {}: {error}", destination.display());
        return;
    }
    let path = unique_path(&destination, &file.file_name);

    {
        let mut transfers = state.transfers.write().unwrap();
        if let Some(transfer) = transfers.get_mut(&transfer_id) {
            if let Some(entry) = transfer.files.iter_mut().find(|entry| entry.id == file_id) {
                entry.status = "receiving".to_string();
            }
        }
    }
    state.refresh();

    let (progress_tx, mut progress_rx) = mpsc::channel::<u64>(16);
    let (result_tx, result_rx) = oneshot::channel::<Result<(), String>>();

    // Progress updates, throttled.
    tokio::spawn({
        let state = state.clone();
        let transfer_id = transfer_id.clone();
        let file_id = file_id.clone();
        async move {
            let mut last = Instant::now();
            while let Some(written) = progress_rx.recv().await {
                {
                    let mut transfers = state.transfers.write().unwrap();
                    if let Some(transfer) = transfers.get_mut(&transfer_id) {
                        if let Some(entry) =
                            transfer.files.iter_mut().find(|entry| entry.id == file_id)
                        {
                            entry.received = written;
                        }
                        transfer.done_bytes = transfer.files.iter().map(|f| f.received).sum();
                    }
                }
                if last.elapsed() > Duration::from_millis(300) {
                    last = Instant::now();
                    state.refresh();
                }
            }
        }
    });

    // Result from the core after checksum verification.
    tokio::spawn({
        let state = state.clone();
        let transfer_id = transfer_id.clone();
        let file_id = file_id.clone();
        async move {
            let result = match result_rx.await {
                Ok(result) => result,
                Err(_) => Err("Upload aborted".to_string()),
            };
            {
                let mut transfers = state.transfers.write().unwrap();
                if let Some(transfer) = transfers.get_mut(&transfer_id) {
                    if let Some(entry) = transfer.files.iter_mut().find(|entry| entry.id == file_id)
                    {
                        match result {
                            Ok(()) => {
                                entry.status = "done".to_string();
                                entry.received = entry.size;
                            }
                            Err(error) => {
                                entry.status = "error".to_string();
                                entry.error = Some(error);
                            }
                        }
                    }
                    transfer.done_bytes = transfer.files.iter().map(|f| f.received).sum();
                }
            }
            state.refresh();
        }
    });

    let _ = target_tx.send(FileUploadTarget::Path {
        path,
        result_tx,
        progress_tx: Some(progress_tx),
    });
}

fn finish_receive(state: &Arc<AppState>, session_id: &str, reason: SessionEndReasonV2) {
    let transfer_id = state.sessions.write().unwrap().remove(session_id);
    let Some(transfer_id) = transfer_id else {
        return;
    };
    let mut transfers = state.transfers.write().unwrap();
    if let Some(transfer) = transfers.get_mut(&transfer_id) {
        let failed = transfer
            .files
            .iter()
            .any(|file| file.status == "error" || file.status == "pending");
        transfer.status = match (reason, failed) {
            (SessionEndReasonV2::Cancelled, _) => "cancelled",
            (SessionEndReasonV2::Finished, true) => "error",
            (SessionEndReasonV2::Finished, false) => "done",
        }
        .to_string();
        transfer.finished_at = Some(now_secs());
        transfer.done_bytes = transfer.files.iter().map(|file| file.received).sum();
    }
    drop(transfers);
    state.refresh();
}

pub async fn start_discovery(state: Arc<AppState>) {
    if std::env::var("LOCALSEND_DISCOVERY")
        .map(|value| value.eq_ignore_ascii_case("off"))
        .unwrap_or(false)
    {
        tracing::info!("Discovery disabled by LOCALSEND_DISCOVERY=off");
        return;
    }

    let identity = state.identity.read().unwrap().clone();
    let (event_tx, mut event_rx) = mpsc::channel::<DiscoveryEvent>(64);
    let (stop_tx, stop_rx) = oneshot::channel::<()>();
    let handle = localsend::discovery::start(
        DiscoveryConfig {
            group: DEFAULT_MULTICAST_GROUP,
            group_v6: Some(DEFAULT_MULTICAST_GROUP_V6),
            port: DEFAULT_PORT,
            interface_filter: InterfaceFilter::default(),
            device: identity.multicast_device(),
            identity: DeviceIdentity {
                cert_pem: identity.cert_pem.clone(),
                private_key_pem: identity.key_pem.clone(),
            },
            timeout: localsend::discovery::DEFAULT_DISCOVERY_TIMEOUT,
            event_tx: Some(event_tx),
        },
        stop_rx,
    )
    .await;

    if let Some(error) = handle.multicast_error() {
        tracing::warn!("Multicast unavailable: {error:#}");
    }
    *state.discovery.lock().await = Some(Arc::new(handle));
    std::mem::forget(stop_tx);

    tokio::spawn({
        let state = state.clone();
        async move {
            let Some(discovery) = state.discovery.lock().await.clone() else {
                return;
            };
            discovery.announce().await;
            let mut tick = interval(Duration::from_secs(30));
            loop {
                tokio::select! {
                    event = event_rx.recv() => {
                        match event {
                            Some(DiscoveryEvent::Discovered { device }) => {
                                upsert_peer_from_discovery(&state, &device, true);
                                state.refresh();
                            }
                            Some(DiscoveryEvent::Updated { device }) => {
                                upsert_peer_from_discovery(&state, &device, true);
                                state.refresh();
                            }
                            Some(DiscoveryEvent::Unreachable { device, error }) => {
                                tracing::debug!("Unreachable {}: {error}", device.alias);
                                upsert_peer_from_discovery(&state, &device, false);
                            }
                            Some(DiscoveryEvent::MulticastFailed) => {
                                tracing::warn!("Multicast failed");
                                state.emit("error", Some(serde_json::json!({
                                    "message": "Multicast no disponible: el descubrimiento automático puede no funcionar"
                                })));
                            }
                            None => break,
                        }
                    }
                    _ = tick.tick() => {
                        discovery.announce().await;
                    }
                }
            }
        }
    });
}

/// Resolve a peer from the current store or probe `ip:port` directly.
pub async fn resolve_peer(state: &Arc<AppState>, reference: &str) -> anyhow::Result<Peer> {
    if let Some(peer) = state.peers.read().unwrap().get(reference).cloned() {
        return Ok(peer);
    }

    // Accept "ip:port" (port optional, default 53317).
    let (ip, port) = match reference.rsplit_once(':') {
        Some((ip, port)) if port.parse::<u16>().is_ok() && !ip.contains(':') => {
            (ip.to_string(), port.parse::<u16>().unwrap())
        }
        Some(_) => (reference.to_string(), 53317),
        None => (reference.to_string(), 53317),
    };

    let identity = state.identity.read().unwrap().clone();
    let client = localsend::http::client::v2::LsHttpClientV2::try_new(
        &identity.key_pem,
        &identity.cert_pem,
        None,
        Some(Duration::from_secs(5)),
    )?;
    let result = client
        .register(
            localsend::model::discovery::ProtocolType::Https,
            &ip,
            port,
            identity.register_dto(),
        )
        .await?;
    let info = result.body;
    let fingerprint = if info.fingerprint.is_empty() {
        result
            .cert_fingerprint
            .clone()
            .unwrap_or_else(|| format!("{}:{}", ip, port))
    } else {
        info.fingerprint.clone()
    };
    let peer = Peer {
        fingerprint: fingerprint.clone(),
        alias: info.alias,
        device_model: info.device_model,
        device_type: device_type_string(info.device_type.clone()),
        ip,
        port,
        protocol: "https".to_string(),
        confirmed: true,
        manual: true,
        last_seen: now_secs(),
    };
    state
        .peers
        .write()
        .unwrap()
        .insert(fingerprint, peer.clone());
    state.refresh();
    Ok(peer)
}
