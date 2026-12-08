use anyhow::Context;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use uuid::Uuid;

pub const DEFAULT_HISTORY_RETENTION_DAYS: u64 = 7;
pub const MAX_HISTORY_PER_DIRECTION: usize = 100;
/// Inline text messages above this size are transferred as a regular .txt file.
pub const MAX_MESSAGE_BYTES: u64 = 16 * 1024;

fn env_u16(name: &str, default: u16) -> u16 {
    std::env::var(name)
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(default)
}

fn env_u64(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(default)
}

fn env_string(name: &str, default: &str) -> String {
    std::env::var(name)
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| default.to_string())
}

fn sanitize_hostname(value: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for ch in value.trim().to_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            last_dash = false;
        } else if !last_dash && !out.is_empty() {
            out.push('-');
            last_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.len() > 32 {
        out.truncate(32);
        while out.ends_with('-') {
            out.pop();
        }
    }
    out
}

pub fn hostname() -> String {
    for name in ["LOCALSEND_HOSTNAME", "HOSTNAME"] {
        if let Ok(value) = std::env::var(name) {
            let cleaned = sanitize_hostname(&value);
            if !cleaned.is_empty() {
                return cleaned;
            }
        }
    }
    "umbrel".to_string()
}

/// `umbrel-home-7k2f`: the machine name plus a short random suffix, generated
/// once and persisted so the device keeps the same name across restarts.
pub fn generate_alias() -> String {
    let uuid = Uuid::new_v4().simple().to_string();
    format!("{}-{}", hostname(), &uuid[..4])
}

fn is_generated_alias(alias: &str) -> bool {
    let prefix = format!("{}-", hostname());
    let Some(rest) = alias.strip_prefix(&prefix) else {
        return false;
    };
    rest.len() == 4
        && rest
            .chars()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit())
}

fn default_retention() -> u64 {
    DEFAULT_HISTORY_RETENTION_DAYS
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum QuickSave {
    /// Accept every incoming request.
    All,
    /// Accept only devices already seen/paired in this run.
    Paired,
    /// Ask in the web UI for every request.
    Off,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub alias: String,
    /// True once the user chose an alias manually; automatic aliases are
    /// regenerated when the machine name changes.
    #[serde(default)]
    pub alias_custom: bool,
    /// PIN our receiver requires (optional).
    #[serde(default)]
    pub pin: Option<String>,
    /// PIN we send when a remote receiver asks for one (optional).
    #[serde(default)]
    pub send_pin: Option<String>,
    pub quick_save: QuickSave,
    pub destination: String,
    pub port: u16,
    /// 0 means "keep history until the app restarts".
    #[serde(default = "default_retention")]
    pub history_retention_days: u64,
    #[serde(default)]
    pub storage_version: u32,
    /// Runtime-only diagnostic shown in the UI; never persisted.
    #[serde(skip)]
    pub storage_warning: Option<String>,
}

impl Settings {
    pub fn from_env() -> Self {
        let env_alias = std::env::var("LOCALSEND_ALIAS")
            .ok()
            .filter(|value| !value.trim().is_empty());
        let (alias, alias_custom) = match env_alias {
            Some(alias) => (alias, true),
            None => (generate_alias(), false),
        };
        let pin = std::env::var("LOCALSEND_PIN")
            .ok()
            .filter(|s| !s.is_empty());
        let send_pin = std::env::var("LOCALSEND_SEND_PIN")
            .ok()
            .filter(|s| !s.is_empty());
        let quick_save = match env_string("LOCALSEND_QUICK_SAVE", "all")
            .to_ascii_lowercase()
            .as_str()
        {
            "off" | "ask" | "manual" => QuickSave::Off,
            "paired" => QuickSave::Paired,
            _ => QuickSave::All,
        };
        Self {
            alias,
            alias_custom,
            pin,
            send_pin,
            quick_save,
            destination: env_string("LOCALSEND_DESTINATION", "/data/received"),
            port: env_u16("LOCALSEND_PORT", 53317),
            history_retention_days: env_u64(
                "LOCALSEND_HISTORY_RETENTION_DAYS",
                DEFAULT_HISTORY_RETENTION_DAYS,
            ),
            storage_version: 1,
            storage_warning: None,
        }
    }

    pub fn load(data_dir: &Path) -> anyhow::Result<Self> {
        let path = data_dir.join("settings.json");
        let mut settings = match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text)
                .with_context(|| format!("Invalid settings file {}", path.display()))?,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Self::from_env(),
            Err(err) => return Err(err).context(format!("Could not read {}", path.display())),
        };
        settings.normalize(data_dir);
        settings.save(data_dir)?;
        Ok(settings)
    }

    fn normalize(&mut self, data_dir: &Path) {
        if !self.alias_custom {
            let alias = self.alias.trim();
            let host = hostname();
            if alias.is_empty()
                || alias.eq_ignore_ascii_case("umbrel")
                || alias.eq_ignore_ascii_case(&host)
            {
                self.alias = generate_alias();
            } else if !is_generated_alias(alias) {
                // Preserve aliases chosen before aliasCustom was introduced.
                self.alias_custom = true;
            }
        }

        // 0.1.2 stored every received file in Downloads/LocalSend. 0.1.3 uses
        // the app data directory by default, but never moves existing files.
        if self.storage_version == 0 {
            if self.destination.trim().is_empty()
                || self.destination.trim() == "/downloads/LocalSend"
            {
                self.destination = "/data/received".to_string();
            }
            self.storage_version = 1;
        }

        match validate_destination(data_dir, &self.destination) {
            Ok(destination) => {
                self.destination = destination.to_string_lossy().to_string();
                self.storage_warning = None;
            }
            Err(error) => {
                let fallback = data_dir.join("received");
                let _ = std::fs::create_dir_all(&fallback);
                self.storage_warning = Some(format!(
                    "No se pudo usar «{}»: {error}. Se usará la carpeta interna {}.",
                    self.destination,
                    fallback.display()
                ));
                self.destination = fallback.to_string_lossy().to_string();
            }
        }

        if !matches!(self.history_retention_days, 0 | 1 | 7 | 30) {
            self.history_retention_days = DEFAULT_HISTORY_RETENTION_DAYS;
        }
    }

    pub fn save(&self, data_dir: &Path) -> anyhow::Result<()> {
        let path = data_dir.join("settings.json");
        let text = serde_json::to_string_pretty(self)?;
        std::fs::write(&path, text).with_context(|| format!("Could not write {}", path.display()))
    }

    pub fn destination_path(&self) -> PathBuf {
        PathBuf::from(&self.destination)
    }

    pub fn pin_opt(&self) -> Option<String> {
        self.pin.clone().filter(|pin| !pin.is_empty())
    }

    pub fn send_pin_opt(&self) -> Option<String> {
        self.send_pin.clone().filter(|pin| !pin.is_empty())
    }
}

/// A destination must be a subdirectory of the app data or the shared
/// Downloads folder. The bare roots are rejected: listing `/data` would expose
/// the API token and identity key, and listing `/downloads` would expose every
/// download on the server.
pub fn validate_destination(data_dir: &Path, value: &str) -> Result<PathBuf, String> {
    let value = value.trim();
    if value.is_empty() {
        return Err("La ruta no puede estar vacía".to_string());
    }
    let path = PathBuf::from(value);
    if !path.is_absolute() {
        return Err("Usa una ruta absoluta".to_string());
    }

    let data_root = Path::new("/data");
    let downloads_root = Path::new("/downloads");
    // Local development and tests may use any directory; the packaged app
    // always runs with DATA_DIR=/data and only exposes the two persistent roots.
    let allow_any = data_dir != data_root
        || std::env::var("LOCALSEND_ALLOW_ANY_DESTINATION")
            .map(|value| value == "1")
            .unwrap_or(false);
    let root = if path.starts_with(data_root) {
        Some(data_root)
    } else if path.starts_with(downloads_root) {
        Some(downloads_root)
    } else if allow_any {
        None
    } else {
        return Err(
            "La carpeta debe estar dentro de /data (datos de la app) o /downloads (Descargas de Umbrel)"
                .to_string(),
        );
    };
    if let Some(root) = root {
        if path == root {
            return Err("Elige una subcarpeta, no la raíz de /data ni de /downloads".to_string());
        }
    }

    std::fs::create_dir_all(&path)
        .map_err(|error| format!("No se pudo crear la carpeta: {error}"))?;
    let canonical = path
        .canonicalize()
        .map_err(|error| format!("No se pudo resolver la carpeta: {error}"))?;
    if let Some(root) = root {
        let canonical_root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
        if canonical == canonical_root || !canonical.starts_with(&canonical_root) {
            return Err("La carpeta debe quedar dentro de /data o /downloads".to_string());
        }
    }

    let probe = canonical.join(format!(".localsend-write-{}", Uuid::new_v4().simple()));
    std::fs::write(&probe, b"ok").map_err(|error| {
        format!(
            "La carpeta no es escribible por la app: {error}. \
             Para Descargas usa /downloads/LocalSend o crea la carpeta desde Umbrel Files."
        )
    })?;
    let _ = std::fs::remove_file(&probe);

    Ok(canonical)
}
