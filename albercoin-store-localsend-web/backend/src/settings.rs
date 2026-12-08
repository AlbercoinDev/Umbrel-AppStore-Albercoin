use anyhow::Context;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

fn env_u16(name: &str, default: u16) -> u16 {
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
    /// PIN our receiver requires (optional).
    #[serde(default)]
    pub pin: Option<String>,
    /// PIN we send when a remote receiver asks for one (optional).
    #[serde(default)]
    pub send_pin: Option<String>,
    pub quick_save: QuickSave,
    pub destination: String,
    pub port: u16,
}

impl Settings {
    pub fn from_env() -> Self {
        let alias = env_string("LOCALSEND_ALIAS", "Umbrel");
        let pin = std::env::var("LOCALSEND_PIN").ok().filter(|s| !s.is_empty());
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
            pin,
            send_pin,
            quick_save,
            destination: env_string("LOCALSEND_DESTINATION", "/downloads/LocalSend"),
            port: env_u16("LOCALSEND_PORT", 53317),
        }
    }

    pub fn load(data_dir: &Path) -> anyhow::Result<Self> {
        let path = data_dir.join("settings.json");
        match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text)
                .with_context(|| format!("Invalid settings file {}", path.display())),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                let settings = Self::from_env();
                settings.save(data_dir)?;
                Ok(settings)
            }
            Err(err) => Err(err).context(format!("Could not read {}", path.display())),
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
