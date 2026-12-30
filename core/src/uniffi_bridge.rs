use crate::{
    advertise, default_identity_path, discover, fingerprint_of, handle_connection, send_files,
    Connection, Identity, DEFAULT_PORT,
};
use base64::Engine;
use serde::{Deserialize, Serialize};
use std::net::{SocketAddr, TcpListener};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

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

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum FbError {
    #[error("{message}")]
    Message { message: String },
}

impl From<crate::Error> for FbError {
    fn from(e: crate::Error) -> Self {
        FbError::Message {
            message: e.to_string(),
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
        }))
    }

    pub fn fingerprint(&self) -> String {
        self.identity.fingerprint()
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
            .map_err(|e| FbError::Message { message: e.to_string() })?;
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

    pub fn send_paths(
        &self,
        addr: String,
        paths: Vec<String>,
    ) -> Result<FbTransferResult, FbError> {
        let sock: SocketAddr = addr.parse().map_err(|e| FbError::Message {
            message: format!("invalid addr {addr}: {e}"),
        })?;
        let mut conn = Connection::connect(sock, &self.identity)?;
        let path_bufs: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
        let report = send_files(&mut conn, &path_bufs, &mut |_| {})?;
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
        let listener = TcpListener::bind(&bind_addr).map_err(|e| FbError::Message {
            message: format!("bind {bind_addr}: {e}"),
        })?;
        let (stream, _) = listener.accept().map_err(|e| FbError::Message {
            message: format!("accept: {e}"),
        })?;
        let mut conn = Connection::accept(stream, &self.identity)?;
        let report = handle_connection(&mut conn, &PathBuf::from(dest_dir), &mut |_| {})?;
        Ok(FbTransferResult {
            files: report.files as u64,
            skipped: report.skipped as u64,
            bytes_moved: report.bytes_moved,
            mb_per_sec: report.mb_per_sec(),
        })
    }
}

#[uniffi::export]
pub fn parse_pairing_ticket(raw: String) -> Result<FbPairingTicket, FbError> {
    let wire: TicketWire = serde_json::from_str(raw.trim()).map_err(|e| FbError::Message {
        message: format!("invalid ticket json: {e}"),
    })?;
    if wire.version != 1 {
        return Err(FbError::Message {
            message: format!("unsupported ticket version {}", wire.version),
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
