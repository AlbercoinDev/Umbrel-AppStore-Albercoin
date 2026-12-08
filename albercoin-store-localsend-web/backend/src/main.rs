mod api;
mod core;
mod files;
mod identity;
mod send;
mod settings;
mod state;
mod util;

use crate::identity::Identity;
use crate::settings::Settings;
use crate::state::AppState;
use anyhow::Context;
use std::path::PathBuf;
use uuid::Uuid;

fn env_path(name: &str, default: &str) -> PathBuf {
    PathBuf::from(std::env::var(name).unwrap_or_else(|_| default.to_string()))
}

fn load_api_token(data_dir: &std::path::Path) -> anyhow::Result<String> {
    if let Ok(value) = std::env::var("LOCALSEND_API_TOKEN") {
        return Ok(value);
    }
    let path = data_dir.join("api_token");
    if let Ok(text) = std::fs::read_to_string(&path) {
        let token = text.trim().to_string();
        if !token.is_empty() {
            return Ok(token);
        }
    }
    let token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&path)?;
        file.write_all(token.as_bytes())?;
    }
    #[cfg(not(unix))]
    std::fs::write(&path, &token)?;
    Ok(token)
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let data_dir = env_path("DATA_DIR", "/data");
    std::fs::create_dir_all(&data_dir)
        .with_context(|| format!("Could not create {}", data_dir.display()))?;

    let settings = Settings::load(&data_dir)?;

    let identity = Identity::load_or_generate(&data_dir, settings.alias.clone(), settings.port)?;
    let api_token = load_api_token(&data_dir)?;

    let static_dir = std::env::var("STATIC_DIR")
        .ok()
        .map(PathBuf::from)
        .or_else(|| {
            let local = PathBuf::from("frontend");
            local.is_dir().then_some(local)
        })
        .or_else(|| {
            let srv = PathBuf::from("/srv");
            srv.is_dir().then_some(srv)
        });

    let state = AppState::new(identity, settings, api_token, data_dir.clone(), static_dir);

    match core::start_core(state.clone()).await {
        Ok(()) => {}
        Err(error) => {
            tracing::error!("Could not start LocalSend receiver: {error:#}");
        }
    }
    core::start_discovery(state.clone()).await;

    state.purge_history();
    tokio::spawn({
        let state = state.clone();
        async move {
            let mut tick = tokio::time::interval(std::time::Duration::from_secs(3600));
            tick.tick().await;
            loop {
                tick.tick().await;
                state.purge_history();
            }
        }
    });

    let api_port: u16 = std::env::var("API_PORT")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(2196);
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", api_port))
        .await
        .with_context(|| format!("Could not bind API port {api_port}"))?;
    tracing::info!("LocalSend Web API listening on 0.0.0.0:{api_port}");

    let app = api::router(state);
    axum::serve(listener, app).await?;
    Ok(())
}
