#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod db;

use db::{Db, DeviceRecord, MessageRecord};
use fluidbeam_core::{
    advertise, default_identity_path, discover, send_files, send_text, serve, Connection,
    Identity, Progress, DEFAULT_PORT, PROTOCOL_VERSION,
};
use qrcode::{render::svg, QrCode};
use serde::Serialize;
use std::net::{SocketAddr, TcpListener, UdpSocket};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};

struct AppState {
    db: Arc<Db>,
    identity: Identity,
    fingerprint: String,
    device_name: String,
    receive_dir: PathBuf,
    listening: bool,
    listener_error: Option<String>,
    _mdns_guard: std::sync::Mutex<Option<Box<dyn std::any::Any + Send>>>,
}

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

#[derive(Serialize)]
struct PairingTicketInfo {
    device_name: String,
    host: String,
    port: u16,
    fingerprint: String,
    code: String,
    raw_json: String,
    qr_svg: String,
}

#[derive(Clone, Serialize)]
struct ProgressEvent {
    device_id: i64,
    msg_id: i64,
    file: String,
    done_bytes: u64,
    total_bytes: u64,
    speed_mbps: f64,
    eta_seconds: Option<u64>,
    active: bool,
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

fn parse_addr(s: &str) -> Result<SocketAddr, String> {
    let trimmed = s.trim();
    let candidate = if trimmed.contains(':') {
        trimmed.to_string()
    } else {
        format!("{trimmed}:{DEFAULT_PORT}")
    };
    candidate
        .parse::<SocketAddr>()
        .map_err(|_| format!("invalid address '{trimmed}' (expected host:port)"))
}

fn local_lan_ip() -> String {
    if let Ok(sock) = UdpSocket::bind("0.0.0.0:0") {
        if sock.connect("8.8.8.8:80").is_ok() {
            if let Ok(addr) = sock.local_addr() {
                let ip = addr.ip();
                if !ip.is_unspecified() && !ip.is_loopback() {
                    return ip.to_string();
                }
            }
        }
    }
    "127.0.0.1".to_string()
}

fn generate_pairing_code() -> String {
    const CHARS: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let mut seed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9e37_79b9_7f4a_7c15);
    let mut out = String::with_capacity(6);
    for _ in 0..6 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let idx = ((seed >> 32) as usize) % CHARS.len();
        out.push(CHARS[idx] as char);
    }
    out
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
fn get_pairing_ticket(state: State<'_, AppState>) -> Result<PairingTicketInfo, String> {
    let host = local_lan_ip();
    let code = generate_pairing_code();
    let payload = serde_json::json!({
        "device_name": state.device_name,
        "host": host,
        "port": DEFAULT_PORT,
        "fingerprint": state.fingerprint,
        "code": code,
    });
    let raw_json = payload.to_string();
    let qr = QrCode::new(raw_json.as_bytes()).map_err(|e| e.to_string())?;
    let qr_svg = qr
        .render::<svg::Color>()
        .min_dimensions(220, 220)
        .dark_color(svg::Color("#0f172a"))
        .light_color(svg::Color("#ffffff"))
        .build();

    Ok(PairingTicketInfo {
        device_name: state.device_name.clone(),
        host,
        port: DEFAULT_PORT,
        fingerprint: state.fingerprint.clone(),
        code,
        raw_json,
        qr_svg,
    })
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

#[tauri::command]
fn open_receive_dir(state: State<'_, AppState>) -> Result<(), String> {
    let _ = std::fs::create_dir_all(&state.receive_dir);
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("explorer")
            .arg(&state.receive_dir)
            .spawn()
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
fn send_text_message(
    app: AppHandle,
    state: State<'_, AppState>,
    device_id: i64,
    addr: String,
    text: String,
) -> Result<MessageRecord, String> {
    let clean = text.trim().to_string();
    if clean.is_empty() {
        return Err("message is empty".to_string());
    }
    let msg = state
        .db
        .add_message(device_id, true, &clean, "sending")
        .map_err(|e| e.to_string())?;

    let db = Arc::clone(&state.db);
    let identity = state.identity.clone();
    let msg_id = msg.id;

    std::thread::spawn(move || {
        let result = parse_addr(&addr).and_then(|sock| {
            let mut conn = Connection::connect(sock, &identity).map_err(|e| e.to_string())?;
            send_text(&mut conn, &clean, false).map_err(|e| e.to_string())
        });
        let status = match result {
            Ok(()) => "delivered".to_string(),
            Err(_) => "pending (offline)".to_string(),
        };
        let _ = db.update_message_status(msg_id, &status);
        let _ = app.emit("messages-updated", device_id);
    });

    Ok(msg)
}

fn spawn_path_send(
    app: AppHandle,
    db: Arc<Db>,
    identity: Identity,
    device_id: i64,
    addr: String,
    paths: Vec<PathBuf>,
    label: String,
) -> Result<MessageRecord, String> {
    let msg = db
        .add_message(device_id, true, &label, "sending")
        .map_err(|e| e.to_string())?;
    let msg_id = msg.id;

    std::thread::spawn(move || {
        let started = Instant::now();
        let mut last_emit = Instant::now() - Duration::from_millis(200);

        let result = parse_addr(&addr).and_then(|sock| {
            let mut conn = Connection::connect(sock, &identity).map_err(|e| e.to_string())?;
            let mut cb = |p: &Progress| {
                if last_emit.elapsed() < Duration::from_millis(120) && p.done_bytes < p.total_bytes {
                    return;
                }
                last_emit = Instant::now();
                let secs = started.elapsed().as_secs_f64().max(0.001);
                let speed_mbps = (p.done_bytes as f64 / 1_000_000.0) / secs;
                let eta_seconds = if p.total_bytes > p.done_bytes && speed_mbps > 0.01 {
                    Some(((p.total_bytes - p.done_bytes) as f64 / 1_000_000.0 / speed_mbps) as u64)
                } else {
                    None
                };
                let _ = app.emit(
                    "transfer-progress",
                    ProgressEvent {
                        device_id,
                        msg_id,
                        file: p.file.clone(),
                        done_bytes: p.done_bytes,
                        total_bytes: p.total_bytes,
                        speed_mbps,
                        eta_seconds,
                        active: true,
                    },
                );
            };
            send_files(&mut conn, &paths, &mut cb).map_err(|e| e.to_string())
        });

        let _ = app.emit(
            "transfer-progress",
            ProgressEvent {
                device_id,
                msg_id,
                file: String::new(),
                done_bytes: 0,
                total_bytes: 0,
                speed_mbps: 0.0,
                eta_seconds: None,
                active: false,
            },
        );

        match result {
            Ok(report) => {
                let _ = db.update_message_status(msg_id, "delivered");
                let summary = format!(
                    "Sent {} file(s) ({} skipped) · {:.1} MB/s",
                    report.files,
                    report.skipped,
                    report.mb_per_sec()
                );
                let _ = db.add_message(device_id, false, &summary, "info");
            }
            Err(e) => {
                let _ = db.update_message_status(msg_id, &format!("failed: {e}"));
            }
        }
        let _ = app.emit("messages-updated", device_id);
    });

    Ok(msg)
}

#[tauri::command]
fn pick_and_send_files(
    app: AppHandle,
    state: State<'_, AppState>,
    device_id: i64,
    addr: String,
) -> Result<Option<MessageRecord>, String> {
    let Some(paths) = rfd::FileDialog::new().pick_files() else {
        return Ok(None);
    };
    if paths.is_empty() {
        return Ok(None);
    }
    let label = format!("Sending {} file(s)…", paths.len());
    let msg = spawn_path_send(
        app,
        Arc::clone(&state.db),
        state.identity.clone(),
        device_id,
        addr,
        paths,
        label,
    )?;
    Ok(Some(msg))
}

#[tauri::command]
fn pick_and_send_folder(
    app: AppHandle,
    state: State<'_, AppState>,
    device_id: i64,
    addr: String,
) -> Result<Option<MessageRecord>, String> {
    let Some(folder) = rfd::FileDialog::new().pick_folder() else {
        return Ok(None);
    };
    let folder_name = folder
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("folder");
    let label = format!("Sending folder '{folder_name}'…");
    let msg = spawn_path_send(
        app,
        Arc::clone(&state.db),
        state.identity.clone(),
        device_id,
        addr,
        vec![folder],
        label,
    )?;
    Ok(Some(msg))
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
        identity,
        fingerprint,
        device_name,
        receive_dir,
        listening,
        listener_error,
        _mdns_guard: std::sync::Mutex::new(mdns_daemon),
    };

    tauri::Builder::default()
        .manage(state)
        .setup(|app| {
            let show_item = MenuItem::with_id(app, "show", "Show FluidBeam", true, None::<&str>)?;
            let quit_item = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&show_item, &quit_item])?;

            let mut tray = TrayIconBuilder::new()
                .menu(&menu)
                .tooltip("FluidBeam (listening)")
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "show" => {
                        if let Some(win) = app.get_webview_window("main") {
                            let _ = win.show();
                            let _ = win.set_focus();
                        }
                    }
                    "quit" => {
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        if let Some(win) = tray.app_handle().get_webview_window("main") {
                            let _ = win.show();
                            let _ = win.set_focus();
                        }
                    }
                });

            if let Some(icon) = app.default_window_icon() {
                tray = tray.icon(icon.clone());
            }
            tray.build(app)?;
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_status,
            get_pairing_ticket,
            list_devices,
            upsert_device,
            list_messages,
            add_message,
            discover_peers,
            open_receive_dir,
            send_text_message,
            pick_and_send_files,
            pick_and_send_folder,
        ])
        .run(tauri::generate_context!())
        .expect("error while running FluidBeam Desktop");
}
