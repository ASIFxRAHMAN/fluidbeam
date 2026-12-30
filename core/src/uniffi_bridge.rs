use crate::{
    advertise, default_identity_path, discover, fingerprint_of, handle_connection_event,
    send_files_with_cancel, send_text as core_send_text, Connection, Identity, IncomingEvent,
    Progress, DEFAULT_PORT,
};
use base64::Engine;
use serde::{Deserialize, Serialize};
use std::net::{SocketAddr, TcpListener};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FbTrustLevel {
    Owner,
    Family,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FbPeer {
    pub name: String,
    pub addr: String,
    pub fingerprint: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FbPairingTicket {
    pub version: u8,
    pub device_name: String,
    pub public_key_b64: String,
    pub fingerprint: String,
    pub host: String,
    pub port: u16,
    pub code: String,
    pub raw_json: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FbTransferResult {
    pub files: u64,
    pub skipped: u64,
    pub bytes_moved: u64,
    pub mb_per_sec: f64,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FbIncomingEvent {
    /// "files" or "text"
    pub kind: String,
    pub files: u64,
    pub skipped: u64,
    pub bytes_moved: u64,
    pub mb_per_sec: f64,
    pub text: String,
    pub is_clipboard: bool,
}

#[uniffi::export(callback_interface)]
pub trait FbProgressListener: Send + Sync {
    fn on_progress(&self, file: String, done_bytes: u64, total_bytes: u64);
}

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum FbError {
    #[error("{detail}")]
    Message { detail: String },
}

impl From<crate::Error> for FbError {
    fn from(e: crate::Error) -> Self {
        FbError::Message {
            detail: e.to_string(),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct TicketWire {
    version: u8,
    device_name: String,
    public_key_b64: String,
    fingerprint: String,
    host: String,
    port: u16,
    code: String,
}

#[derive(uniffi::Object)]
pub struct FbEngine {
    identity: Identity,
    daemon: Mutex<Option<mdns_sd::ServiceDaemon>>,
    cancel_flag: AtomicBool,
}

fn throttled_progress<'a>(
    listener: &'a dyn FbProgressListener,
) -> impl FnMut(&Progress) + 'a {
    let mut last_emit = Instant::now() - Duration::from_millis(200);
    move |p: &Progress| {
        let now = Instant::now();
        let is_done = p.total_bytes > 0 && p.done_bytes >= p.total_bytes;
        if is_done || now.duration_since(last_emit) >= Duration::from_millis(100) {
            last_emit = now;
            listener.on_progress(p.file.clone(), p.done_bytes, p.total_bytes);
        }
    }
}

#[uniffi::export]
impl FbEngine {
    #[uniffi::constructor]
    pub fn new(identity_path: String, device_name: String, port: u16) -> Result<Arc<Self>, FbError> {
        let path = if identity_path.trim().is_empty() {
            default_identity_path()
        } else {
            PathBuf::from(identity_path)
        };
        let identity = Identity::load_or_create(&path)?;
        let actual_port = if port == 0 { DEFAULT_PORT } else { port };
        let daemon = advertise(&device_name, actual_port, &identity.fingerprint()).ok();

        Ok(Arc::new(Self {
            identity,
            daemon: Mutex::new(daemon),
            cancel_flag: AtomicBool::new(false),
        }))
    }

    pub fn fingerprint(&self) -> String {
        self.identity.fingerprint()
    }

    pub fn cancel_active(&self) {
        self.cancel_flag.store(true, Ordering::SeqCst);
    }

    pub fn make_pairing_ticket(
        &self,
        device_name: String,
        host: String,
        port: u16,
        code: String,
    ) -> Result<FbPairingTicket, FbError> {
        let wire = TicketWire {
            version: 1,
            device_name,
            public_key_b64: base64::engine::general_purpose::URL_SAFE_NO_PAD
                .encode(self.identity.public_key()),
            fingerprint: self.identity.fingerprint(),
            host,
            port: if port == 0 { DEFAULT_PORT } else { port },
            code: code.trim().to_uppercase(),
        };
        let raw_json = serde_json::to_string(&wire)
            .map_err(|e| FbError::Message { detail: e.to_string() })?;
        Ok(FbPairingTicket {
            version: wire.version,
            device_name: wire.device_name,
            public_key_b64: wire.public_key_b64,
            fingerprint: wire.fingerprint,
            host: wire.host,
            port: wire.port,
            code: wire.code,
            raw_json,
        })
    }

    pub fn discover_peers(&self, timeout_ms: u64) -> Result<Vec<FbPeer>, FbError> {
        let peers = discover(Duration::from_millis(timeout_ms.max(500)))?;
        Ok(peers
            .into_iter()
            .map(|p| FbPeer {
                name: p.name,
                addr: p.addr.to_string(),
                fingerprint: fingerprint_of(p.addr.to_string().as_bytes()),
            })
            .collect())
    }

    pub fn send_text(
        &self,
        addr: String,
        text: String,
        is_clipboard: bool,
    ) -> Result<(), FbError> {
        let sock: SocketAddr = addr.parse().map_err(|e| FbError::Message {
            detail: format!("invalid addr {addr}: {e}"),
        })?;
        let mut conn = Connection::connect(sock, &self.identity)?;
        core_send_text(&mut conn, &text, is_clipboard)?;
        Ok(())
    }

    pub fn send_paths(
        &self,
        addr: String,
        paths: Vec<String>,
    ) -> Result<FbTransferResult, FbError> {
        self.cancel_flag.store(false, Ordering::SeqCst);
        let sock: SocketAddr = addr.parse().map_err(|e| FbError::Message {
            detail: format!("invalid addr {addr}: {e}"),
        })?;
        let mut conn = Connection::connect(sock, &self.identity)?;
        let path_bufs: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
        let report = send_files_with_cancel(&mut conn, &path_bufs, &mut |_| {}, &self.cancel_flag)?;
        Ok(FbTransferResult {
            files: report.files as u64,
            skipped: report.skipped as u64,
            bytes_moved: report.bytes_moved,
            mb_per_sec: report.mb_per_sec(),
        })
    }

    pub fn send_paths_with_progress(
        &self,
        addr: String,
        paths: Vec<String>,
        listener: Box<dyn FbProgressListener>,
    ) -> Result<FbTransferResult, FbError> {
        self.cancel_flag.store(false, Ordering::SeqCst);
        let sock: SocketAddr = addr.parse().map_err(|e| FbError::Message {
            detail: format!("invalid addr {addr}: {e}"),
        })?;
        let mut conn = Connection::connect(sock, &self.identity)?;
        let path_bufs: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
        let mut cb = throttled_progress(listener.as_ref());
        let report = send_files_with_cancel(&mut conn, &path_bufs, &mut cb, &self.cancel_flag)?;
        Ok(FbTransferResult {
            files: report.files as u64,
            skipped: report.skipped as u64,
            bytes_moved: report.bytes_moved,
            mb_per_sec: report.mb_per_sec(),
        })
    }

    pub fn receive_once(
        &self,
        bind_addr: String,
        dest_dir: String,
    ) -> Result<FbTransferResult, FbError> {
        self.cancel_flag.store(false, Ordering::SeqCst);
        let listener = TcpListener::bind(&bind_addr).map_err(|e| FbError::Message {
            detail: format!("bind {bind_addr}: {e}"),
        })?;
        let (stream, _) = listener.accept().map_err(|e| FbError::Message {
            detail: format!("accept: {e}"),
        })?;
        let mut conn = Connection::accept(stream, &self.identity)?;
        let event = handle_connection_event(
            &mut conn,
            &PathBuf::from(dest_dir),
            &mut |_| {},
            &self.cancel_flag,
        )?;
        match event {
            IncomingEvent::Files(report) => Ok(FbTransferResult {
                files: report.files as u64,
                skipped: report.skipped as u64,
                bytes_moved: report.bytes_moved,
                mb_per_sec: report.mb_per_sec(),
            }),
            IncomingEvent::Text { text, .. } => Ok(FbTransferResult {
                files: 0,
                skipped: 0,
                bytes_moved: text.len() as u64,
                mb_per_sec: 0.0,
            }),
        }
    }

    pub fn receive_once_event(
        &self,
        bind_addr: String,
        dest_dir: String,
        progress: Box<dyn FbProgressListener>,
    ) -> Result<FbIncomingEvent, FbError> {
        self.cancel_flag.store(false, Ordering::SeqCst);
        let listener = TcpListener::bind(&bind_addr).map_err(|e| FbError::Message {
            detail: format!("bind {bind_addr}: {e}"),
        })?;
        let (stream, _) = listener.accept().map_err(|e| FbError::Message {
            detail: format!("accept: {e}"),
        })?;
        let mut conn = Connection::accept(stream, &self.identity)?;
        let mut cb = throttled_progress(progress.as_ref());
        let event = handle_connection_event(
            &mut conn,
            &PathBuf::from(dest_dir),
            &mut cb,
            &self.cancel_flag,
        )?;
        match event {
            IncomingEvent::Files(report) => Ok(FbIncomingEvent {
                kind: "files".to_string(),
                files: report.files as u64,
                skipped: report.skipped as u64,
                bytes_moved: report.bytes_moved,
                mb_per_sec: report.mb_per_sec(),
                text: String::new(),
                is_clipboard: false,
            }),
            IncomingEvent::Text { text, is_clipboard } => Ok(FbIncomingEvent {
                kind: "text".to_string(),
                files: 0,
                skipped: 0,
                bytes_moved: text.len() as u64,
                mb_per_sec: 0.0,
                text,
                is_clipboard,
            }),
        }
    }
}

#[uniffi::export]
pub fn parse_pairing_ticket(raw: String) -> Result<FbPairingTicket, FbError> {
    let wire: TicketWire = serde_json::from_str(raw.trim()).map_err(|e| FbError::Message {
        detail: format!("invalid ticket json: {e}"),
    })?;
    if wire.version != 1 {
        return Err(FbError::Message {
            detail: format!("unsupported ticket version {}", wire.version),
        });
    }
    Ok(FbPairingTicket {
        version: wire.version,
        device_name: wire.device_name,
        public_key_b64: wire.public_key_b64,
        fingerprint: wire.fingerprint,
        host: wire.host,
        port: wire.port,
        code: wire.code,
        raw_json: raw.trim().to_string(),
    })
}

impl Drop for FbEngine {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.daemon.lock() {
            if let Some(d) = guard.take() {
                let _ = d.shutdown();
            }
        }
    }
}
