use crate::identity::Identity;
use crate::settings::Settings;
use localsend::discovery::DiscoveryHandle;
use localsend::http::server::v2::PrepareUploadDecisionV2;
use localsend::http::server::ServerHandle;
use serde::Serialize;
use serde_json::json;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Instant;
use tokio::sync::{broadcast, oneshot};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Peer {
    pub fingerprint: String,
    pub alias: String,
    pub device_model: Option<String>,
    pub device_type: Option<String>,
    pub ip: String,
    pub port: u16,
    pub protocol: String,
    pub confirmed: bool,
    pub manual: bool,
    pub last_seen: u64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferFile {
    pub id: String,
    pub name: String,
    pub size: u64,
    pub received: u64,
    pub status: String,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Transfer {
    pub id: String,
    pub session_id: String,
    pub direction: String,
    pub peer_alias: String,
    pub peer_fingerprint: String,
    pub files: Vec<TransferFile>,
    pub total_bytes: u64,
    pub done_bytes: u64,
    pub status: String,
    pub error: Option<String>,
    pub started_at: u64,
    pub finished_at: Option<u64>,
}

pub struct Pending {
    pub id: String,
    pub alias: String,
    pub ip: String,
    pub fingerprint: String,
    pub files: Vec<TransferFile>,
    pub total_bytes: u64,
    pub created_at: u64,
    pub decision: Option<oneshot::Sender<PrepareUploadDecisionV2>>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Event {
    pub kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<serde_json::Value>,
}

pub struct AppState {
    pub identity: RwLock<Identity>,
    pub settings: RwLock<Settings>,
    pub peers: RwLock<HashMap<String, Peer>>,
    pub transfers: RwLock<HashMap<String, Transfer>>,
    /// session id -> transfer id (receive sessions)
    pub sessions: RwLock<HashMap<String, String>>,
    pub pending: RwLock<HashMap<String, Pending>>,
    pub sends: RwLock<HashMap<String, CancellationToken>>,
    pub events: broadcast::Sender<Event>,
    pub api_token: String,
    pub data_dir: PathBuf,
    pub static_dir: Option<PathBuf>,
    pub server: Mutex<Option<ServerHandle>>,
    pub discovery: tokio::sync::Mutex<Option<Arc<DiscoveryHandle>>>,
    pub started: Instant,
}

impl AppState {
    pub fn new(
        identity: Identity,
        settings: Settings,
        api_token: String,
        data_dir: PathBuf,
        static_dir: Option<PathBuf>,
    ) -> Arc<Self> {
        let (events, _) = broadcast::channel(256);
        Arc::new(Self {
            identity: RwLock::new(identity),
            settings: RwLock::new(settings),
            peers: RwLock::new(HashMap::new()),
            transfers: RwLock::new(HashMap::new()),
            sessions: RwLock::new(HashMap::new()),
            pending: RwLock::new(HashMap::new()),
            sends: RwLock::new(HashMap::new()),
            events,
            api_token,
            data_dir,
            static_dir,
            server: Mutex::new(None),
            discovery: tokio::sync::Mutex::new(None),
            started: Instant::now(),
        })
    }

    pub fn emit(&self, kind: &str, data: Option<serde_json::Value>) {
        let _ = self.events.send(Event {
            kind: kind.to_string(),
            data,
        });
    }

    pub fn refresh(&self) {
        self.emit("refresh", None);
    }

    pub fn snapshot(&self) -> serde_json::Value {
        let settings = self.settings.read().unwrap().clone();
        let identity = self.identity.read().unwrap().clone();
        let mut peers: Vec<Peer> = self.peers.read().unwrap().values().cloned().collect();
        peers.sort_by(|a, b| a.alias.to_lowercase().cmp(&b.alias.to_lowercase()));
        let mut transfers: Vec<Transfer> = self.transfers.read().unwrap().values().cloned().collect();
        transfers.sort_by(|a, b| b.started_at.cmp(&a.started_at));
        let pending: Vec<serde_json::Value> = self
            .pending
            .read()
            .unwrap()
            .values()
            .map(|p| {
                json!({
                    "id": p.id,
                    "alias": p.alias,
                    "ip": p.ip,
                    "fingerprint": p.fingerprint,
                    "files": p.files,
                    "totalBytes": p.total_bytes,
                    "createdAt": p.created_at,
                })
            })
            .collect();

        let server_guard = self.server.lock().unwrap();
        let listening = server_guard.is_some();
        let addresses: Vec<String> = server_guard
            .as_ref()
            .map(|server| {
                server
                    .local_addresses()
                    .into_iter()
                    .map(|addr| addr.to_string())
                    .collect()
            })
            .unwrap_or_default();
        drop(server_guard);

        json!({
            "serverListening": listening,
            "app": {
                "version": env!("CARGO_PKG_VERSION"),
                "uptime": self.started.elapsed().as_secs(),
                "apiPort": std::env::var("API_PORT").unwrap_or_else(|_| "2196".into()),
            },
            "identity": {
                "alias": identity.alias,
                "fingerprint": identity.fingerprint,
                "port": identity.port,
                "addresses": addresses,
            },
            "settings": {
                "alias": settings.alias,
                "pinSet": settings.pin_opt().is_some(),
                "pin": settings.pin_opt(),
                "sendPinSet": settings.send_pin_opt().is_some(),
                "sendPin": settings.send_pin_opt(),
                "quickSave": settings.quick_save,
                "destination": settings.destination,
                "port": settings.port,
            },
            "peers": peers,
            "transfers": transfers,
            "pending": pending,
        })
    }
}
