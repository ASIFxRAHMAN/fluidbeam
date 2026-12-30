#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod db;

use db::{Db, DeviceRecord, MessageRecord};
use fluidbeam_core::{
    advertise, default_identity_path, discover, serve, Identity, DEFAULT_PORT, PROTOCOL_VERSION,
};
use serde::Serialize;
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tauri::State;

struct AppState {
    db: Arc<Db>,
    fingerprint: String,
    device_name: String,
    receive_dir: PathBuf,
    listening: bool,
    listener_error: Option<String>,
    // Kept alive so mDNS advertisement stays active for the lifetime of the app.
    _mdns_guard: MutexGuardPlaceholder,
}

type MutexGuardPlaceholder = std::sync::Mutex<Option<Box<dyn std::any::Any + Send>>>;

#[derive(Serialize)]
struct StatusInfo {
    protocol_version: u32,
    port: u16,
    device_name: String,
    fingerprint: String,
    receive_dir: String,
    listening: bool,
    listener_error: Option<String>,
    device_count: usize,
}

#[derive(Serialize)]
struct DiscoveredPeer {
    name: String,
    addr: String,
}

fn app_data_dir() -> PathBuf {
    if let Ok(appdata) = std::env::var("APPDATA") {
        PathBuf::from(appdata).join("FluidBeam")
    } else {
        default_identity_path()
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from(".fluidbeam"))
    }
}

fn default_receive_dir(data_dir: &PathBuf) -> PathBuf {
    if let Ok(profile) = std::env::var("USERPROFILE") {
        PathBuf::from(profile).join("Downloads").join("FluidBeam")
    } else {
        data_dir.join("received")
    }
}

#[tauri::command]
fn get_status(state: State<'_, AppState>) -> StatusInfo {
    let device_count = state.db.list_devices().map(|d| d.len()).unwrap_or(0);
    StatusInfo {
        protocol_version: PROTOCOL_VERSION,
        port: DEFAULT_PORT,
        device_name: state.device_name.clone(),
        fingerprint: state.fingerprint.clone(),
        receive_dir: state.receive_dir.display().to_string(),
        listening: state.listening,
        listener_error: state.listener_error.clone(),
        device_count,
    }
}

#[tauri::command]
fn list_devices(state: State<'_, AppState>) -> Result<Vec<DeviceRecord>, String> {
    state.db.list_devices().map_err(|e| e.to_string())
}

#[tauri::command]
fn upsert_device(
    state: State<'_, AppState>,
    name: String,
    addr: String,
    trust: Option<String>,
    fingerprint: Option<String>,
) -> Result<i64, String> {
    state
        .db
        .upsert_device(
            name.trim(),
            addr.trim(),
            trust.as_deref().unwrap_or("Owner"),
            fingerprint.as_deref().unwrap_or(""),
        )
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn list_messages(state: State<'_, AppState>, device_id: i64) -> Result<Vec<MessageRecord>, String> {
    state.db.list_messages(device_id).map_err(|e| e.to_string())
}

#[tauri::command]
fn add_message(
    state: State<'_, AppState>,
    device_id: i64,
    outgoing: bool,
    body: String,
    status: String,
) -> Result<MessageRecord, String> {
    state
        .db
        .add_message(device_id, outgoing, &body, &status)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn discover_peers() -> Result<Vec<DiscoveredPeer>, String> {
    let peers = discover(Duration::from_secs(3)).map_err(|e| e.to_string())?;
    Ok(peers
        .into_iter()
        .map(|p| DiscoveredPeer {
            name: p.name,
            addr: p.addr.to_string(),
        })
        .collect())
}

fn main() {
    let data_dir = app_data_dir();
    let _ = std::fs::create_dir_all(&data_dir);

    let db_path = data_dir.join("fluidbeam.db");
    let db = Arc::new(Db::open(&db_path).expect("failed to open FluidBeam SQLite database"));

    let receive_dir = default_receive_dir(&data_dir);
    let _ = std::fs::create_dir_all(&receive_dir);

    let identity = Identity::load_or_create(&default_identity_path())
        .expect("failed to load or create FluidBeam identity");
    let fingerprint = identity.fingerprint().to_string();

    let device_name = std::env::var("COMPUTERNAME")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "FluidBeam-PC".to_string());

    let mdns_daemon = advertise(&device_name, DEFAULT_PORT, &fingerprint)
        .ok()
        .map(|d| Box::new(d) as Box<dyn std::any::Any + Send>);

    let (listening, listener_error) = match TcpListener::bind(("0.0.0.0", DEFAULT_PORT)) {
        Ok(listener) => {
            let dir_clone = receive_dir.clone();
            let id_clone = identity.clone();
            std::thread::spawn(move || {
                let _ = serve(listener, dir_clone, id_clone, |_| {});
            });
            (true, None)
        }
        Err(e) => (false, Some(e.to_string())),
    };

    let state = AppState {
        db,
        fingerprint,
        device_name,
        receive_dir,
        listening,
        listener_error,
        _mdns_guard: std::sync::Mutex::new(mdns_daemon),
    };

    tauri::Builder::default()
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            get_status,
            list_devices,
            upsert_device,
            list_messages,
            add_message,
            discover_peers,
        ])
        .run(tauri::generate_context!())
        .expect("error while running FluidBeam Desktop");
}
