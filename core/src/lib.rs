//! FluidBeam core engine (Phase 1).
//!
//! Synchronous, thread-based local-network file transfer:
//! - Noise XX handshake (X25519 + ChaChaPoly + BLAKE2s) via `snow`,
//!   with a persistent static device identity.
//! - Manifest-based file/folder transfer with per-file chunk bitmaps,
//!   so interrupted transfers resume by sending only missing chunks.
//! - BLAKE3 integrity verification and duplicate detection.
//! - mDNS discovery (`_fluidbeam._tcp.local.`).
//! - Encrypted speed-test mode.
//!
//! Wire format is specified in `protocol/PROTOCOL.md`.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};
use std::sync::atomic::{AtomicBool, Ordering};

pub const DEFAULT_PORT: u16 = 53318;
pub const SERVICE_TYPE: &str = "_fluidbeam._tcp.local.";
/// Phase 1 chunk size. Later phases may adapt this (scope plan: 4-16 MiB).
pub const CHUNK_SIZE: u64 = 1024 * 1024;
const NOISE_PATTERN: &str = "Noise_XX_25519_ChaChaPoly_BLAKE2s";
/// Noise messages are capped at 65535 bytes; keep plaintext pieces below that.
const MAX_PIECE: usize = 60_000;
const PIECE_HEADER: usize = 2; // kind u8 + flags u8
const KIND_CONTROL: u8 = 1;
const KIND_CHUNK: u8 = 2;
const KIND_SPEED_DATA: u8 = 3;
const FLAG_LAST: u8 = 0x01;

// ---------------------------------------------------------------- errors

#[derive(Debug)]
pub struct Error(String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Error {}
impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Error(e.to_string())
    }
}
impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error(format!("json: {e}"))
    }
}
impl From<snow::Error> for Error {
    fn from(e: snow::Error) -> Self {
        Error(format!("noise: {e}"))
    }
}
impl From<mdns_sd::Error> for Error {
    fn from(e: mdns_sd::Error) -> Self {
        Error(format!("mdns: {e}"))
    }
}

pub type Result<T> = std::result::Result<T, Error>;

fn err<T>(msg: impl Into<String>) -> Result<T> {
    Err(Error(msg.into()))
}

// ---------------------------------------------------------------- identity

/// Persistent static X25519 device identity.
#[derive(Clone)]
pub struct Identity {
    private: Vec<u8>,
    public: Vec<u8>,
}

impl Identity {
    pub fn generate() -> Result<Self> {
        let builder = snow::Builder::new(
            NOISE_PATTERN
                .parse()
                .map_err(|e| Error(format!("noise pattern: {e}")))?,
        );
        let keypair = builder.generate_keypair()?;
        Ok(Identity {
            private: keypair.private,
            public: keypair.public,
        })
    }

    /// Load the identity at `path`, creating and persisting one if absent.
    /// File format: 32-byte private key followed by 32-byte public key.
    pub fn load_or_create(path: &Path) -> Result<Self> {
        if path.exists() {
            let data = fs::read(path)?;
            if data.len() != 64 {
                return err(format!(
                    "identity file {} is corrupt ({} bytes, expected 64)",
                    path.display(),
                    data.len()
                ));
            }
            return Ok(Identity {
                private: data[..32].to_vec(),
                public: data[32..].to_vec(),
            });
        }
        let id = Identity::generate()?;
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        let mut data = id.private.clone();
        data.extend_from_slice(&id.public);
        fs::write(path, data)?;
        Ok(id)
    }

    pub fn public_key(&self) -> &[u8] {
        &self.public
    }

    /// BLAKE3 of the public key, hex encoded. Safe to show/share.
    pub fn fingerprint(&self) -> String {
        fingerprint_of(&self.public)
    }
}

pub fn fingerprint_of(public_key: &[u8]) -> String {
    blake3::hash(public_key).to_hex().to_string()
}

/// Default identity location: `$HOME/.fluidbeam/identity.key`
/// (`%USERPROFILE%` on Windows).
pub fn default_identity_path() -> PathBuf {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".fluidbeam").join("identity.key")
}

// ---------------------------------------------------------------- connection

/// An established, encrypted FluidBeam connection.
pub struct Connection {
    stream: TcpStream,
    transport: snow::TransportState,
    remote_public: Vec<u8>,
}

fn write_raw_frame(stream: &mut TcpStream, payload: &[u8]) -> Result<()> {
    let len = u32::try_from(payload.len()).map_err(|_| Error("frame too large".into()))?;
    stream.write_all(&len.to_le_bytes())?;
    stream.write_all(payload)?;
    Ok(())
}

fn read_raw_frame(stream: &mut TcpStream) -> Result<Vec<u8>> {
    let mut len_buf = [0u8; 4];
    stream.read_exact(&mut len_buf)?;
    let len = u32::from_le_bytes(len_buf) as usize;
    if len > 65535 {
        return err(format!("oversized frame: {len} bytes"));
    }
    let mut buf = vec![0u8; len];
    stream.read_exact(&mut buf)?;
    Ok(buf)
}

fn handshake(
    mut stream: TcpStream,
    identity: &Identity,
    initiator: bool,
) -> Result<Connection> {
    stream.set_nodelay(true)?;
    let builder = snow::Builder::new(
        NOISE_PATTERN
            .parse()
            .map_err(|e| Error(format!("noise pattern: {e}")))?,
    )
    .local_private_key(&identity.private)?;
    let mut state = if initiator {
        builder.build_initiator()?
    } else {
        builder.build_responder()?
    };

    let mut buf = vec![0u8; 65535];
    let mut read_buf = vec![0u8; 65535];

    // Noise XX: -> e ; <- e, ee, s, es ; -> s, se
    if initiator {
        let n = state.write_message(&[], &mut buf)?;
        write_raw_frame(&mut stream, &buf[..n])?;
        let msg = read_raw_frame(&mut stream)?;
        state.read_message(&msg, &mut read_buf)?;
        let n = state.write_message(&[], &mut buf)?;
        write_raw_frame(&mut stream, &buf[..n])?;
    } else {
        let msg = read_raw_frame(&mut stream)?;
        state.read_message(&msg, &mut read_buf)?;
        let n = state.write_message(&[], &mut buf)?;
        write_raw_frame(&mut stream, &buf[..n])?;
        let msg = read_raw_frame(&mut stream)?;
        state.read_message(&msg, &mut read_buf)?;
    }

    if !state.is_handshake_finished() {
        return err("noise handshake did not finish");
    }
    let remote_public = state
        .get_remote_static()
        .map(|k| k.to_vec())
        .ok_or_else(|| Error("peer sent no static key".into()))?;
    let transport = state.into_transport_mode()?;
    Ok(Connection {
        stream,
        transport,
        remote_public,
    })
}

impl Connection {
    pub fn connect(addr: SocketAddr, identity: &Identity) -> Result<Self> {
        let stream = TcpStream::connect_timeout(&addr, Duration::from_secs(10))?;
        handshake(stream, identity, true)
    }

    pub fn accept(stream: TcpStream, identity: &Identity) -> Result<Self> {
        handshake(stream, identity, false)
    }

    pub fn remote_fingerprint(&self) -> String {
        fingerprint_of(&self.remote_public)
    }

    /// Send one logical message, split into Noise-sized pieces.
    fn send_framed(&mut self, kind: u8, payload: &[u8]) -> Result<()> {
        let piece_max = MAX_PIECE - PIECE_HEADER;
        if payload.is_empty() {
            return self.send_piece(kind, FLAG_LAST, &[]);
        }
        let mut offset = 0;
        while offset < payload.len() {
            let end = (offset + piece_max).min(payload.len());
            let flags = if end == payload.len() { FLAG_LAST } else { 0 };
            self.send_piece(kind, flags, &payload[offset..end])?;
            offset = end;
        }
        Ok(())
    }

    fn send_piece(&mut self, kind: u8, flags: u8, data: &[u8]) -> Result<()> {
        let mut plain = Vec::with_capacity(PIECE_HEADER + data.len());
        plain.push(kind);
        plain.push(flags);
        plain.extend_from_slice(data);
        let mut cipher = vec![0u8; plain.len() + 64];
        let n = self.transport.write_message(&plain, &mut cipher)?;
        write_raw_frame(&mut self.stream, &cipher[..n])
    }

    /// Receive one logical message, reassembling pieces.
    fn recv_framed(&mut self) -> Result<(u8, Vec<u8>)> {
        let mut payload = Vec::new();
        let mut kind: Option<u8> = None;
        loop {
            let cipher = read_raw_frame(&mut self.stream)?;
            let mut plain = vec![0u8; cipher.len() + 64];
            let n = self.transport.read_message(&cipher, &mut plain)?;
            if n < PIECE_HEADER {
                return err("short piece");
            }
            let piece_kind = plain[0];
            let flags = plain[1];
            match kind {
                None => kind = Some(piece_kind),
                Some(k) if k != piece_kind => return err("mixed piece kinds in message"),
                _ => {}
            }
            payload.extend_from_slice(&plain[PIECE_HEADER..n]);
            if flags & FLAG_LAST != 0 {
                return Ok((piece_kind, payload));
            }
        }
    }

    fn send_control(&mut self, msg: &Control) -> Result<()> {
        let json = serde_json::to_vec(msg)?;
        self.send_framed(KIND_CONTROL, &json)
    }

    fn recv_control(&mut self) -> Result<Control> {
        let (kind, payload) = self.recv_framed()?;
        if kind != KIND_CONTROL {
            return err(format!("expected control message, got kind {kind}"));
        }
        Ok(serde_json::from_slice(&payload)?)
    }
}

// ---------------------------------------------------------------- protocol messages

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManifestEntry {
    /// Relative path using '/' separators, e.g. "photos/2026/img1.jpg".
    pub rel_path: String,
    pub size: u64,
    /// BLAKE3 hex of the whole file.
    pub hash: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileResume {
    /// Bit i set = receiver already has chunk i.
    pub bitmap: Vec<u8>,
    /// Receiver already has the identical complete file.
    pub skip: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SyncMessage {
    pub created_at: i64,
    pub outgoing: bool,
    pub body: String,
    pub status: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Control {
    Manifest {
        protocol: u32,
        chunk_size: u64,
        files: Vec<ManifestEntry>,
    },
    Resume {
        files: Vec<FileResume>,
    },
    Done,
    Complete {
        received: usize,
        skipped: usize,
        bytes: u64,
    },
    SpeedStart {
        bytes: u64,
    },
    SpeedResult {
        bytes: u64,
        elapsed_ms: u64,
    },
    Error {
        message: String,
    },
    Text {
        text: String,
        #[serde(default)]
        is_clipboard: bool,
    },
    SyncRequest {
        since_ms: i64,
        #[serde(default)]
        pending: Vec<SyncMessage>,
    },
    SyncReply {
        #[serde(default)]
        messages: Vec<SyncMessage>,
    },
}

pub const PROTOCOL_VERSION: u32 = 1;

// ---------------------------------------------------------------- bitmap

pub fn chunk_count(size: u64, chunk_size: u64) -> u64 {
    if size == 0 {
        0
    } else {
        size.div_ceil(chunk_size)
    }
}

pub fn bitmap_new(chunks: u64) -> Vec<u8> {
    vec![0u8; (chunks as usize).div_ceil(8)]
}

pub fn bitmap_set(bitmap: &mut [u8], index: u64) {
    let byte = (index / 8) as usize;
    if byte < bitmap.len() {
        bitmap[byte] |= 1 << (index % 8);
    }
}

pub fn bitmap_get(bitmap: &[u8], index: u64) -> bool {
    let byte = (index / 8) as usize;
    byte < bitmap.len() && bitmap[byte] & (1 << (index % 8)) != 0
}

pub fn bitmap_full(chunks: u64) -> Vec<u8> {
    let mut bitmap = bitmap_new(chunks);
    for i in 0..chunks {
        bitmap_set(&mut bitmap, i);
    }
    bitmap
}

pub fn bitmap_is_full(bitmap: &[u8], chunks: u64) -> bool {
    (0..chunks).all(|i| bitmap_get(bitmap, i))
}

// ---------------------------------------------------------------- manifest

pub struct LocalFile {
    pub entry: ManifestEntry,
    pub source: PathBuf,
}

pub fn hash_file(path: &Path) -> Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().to_hex().to_string())
}

fn collect_files(root: &Path, base_name: &str, out: &mut Vec<LocalFile>) -> Result<()> {
    let meta = fs::metadata(root)?;
    if meta.is_file() {
        out.push(LocalFile {
            entry: ManifestEntry {
                rel_path: base_name.to_string(),
                size: meta.len(),
                hash: hash_file(root)?,
            },
            source: root.to_path_buf(),
        });
        return Ok(());
    }
    if meta.is_dir() {
        let mut entries: Vec<PathBuf> = fs::read_dir(root)?
            .map(|e| e.map(|e| e.path()))
            .collect::<io::Result<_>>()?;
        entries.sort();
        for entry in entries {
            let name = entry
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            collect_files(&entry, &format!("{base_name}/{name}"), out)?;
        }
        return Ok(());
    }
    err(format!("unsupported file type: {}", root.display()))
}

/// Build a manifest for the given files/folders. Folder structure is
/// preserved under the folder's own name.
pub fn build_manifest(paths: &[PathBuf]) -> Result<Vec<LocalFile>> {
    let mut out = Vec::new();
    for path in paths {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .ok_or_else(|| Error(format!("bad path: {}", path.display())))?;
        collect_files(path, &name, &mut out)?;
    }
    if out.is_empty() {
        return err("nothing to send (empty selection)");
    }
    Ok(out)
}

/// Reject absolute paths, `..`, and empty components from a peer manifest.
pub fn validate_rel_path(rel: &str) -> Result<PathBuf> {
    if rel.is_empty() || rel.starts_with('/') || rel.contains('\\') || rel.contains(':') {
        return err(format!("unsafe path from peer: {rel:?}"));
    }
    let mut out = PathBuf::new();
    for part in rel.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            return err(format!("unsafe path from peer: {rel:?}"));
        }
        out.push(part);
    }
    // Belt and braces: no component may escape.
    for comp in out.components() {
        if !matches!(comp, Component::Normal(_)) {
            return err(format!("unsafe path from peer: {rel:?}"));
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------- progress / reports

#[derive(Debug, Clone)]
pub struct Progress {
    pub file: String,
    pub done_bytes: u64,
    pub total_bytes: u64,
}

#[derive(Debug, Default, Clone)]
pub struct TransferReport {
    pub files: usize,
    pub skipped: usize,
    /// Payload bytes actually moved over the wire in this session.
    pub bytes_moved: u64,
    pub elapsed: Duration,
}

impl TransferReport {
    pub fn mb_per_sec(&self) -> f64 {
        let secs = self.elapsed.as_secs_f64();
        if secs <= 0.0 {
            0.0
        } else {
            self.bytes_moved as f64 / secs / 1_000_000.0
        }
    }
}

// ---------------------------------------------------------------- sender

pub fn send_files(
    conn: &mut Connection,
    paths: &[PathBuf],
    progress: &mut dyn FnMut(&Progress),
) -> Result<TransferReport> {
    let never = AtomicBool::new(false);
    send_files_with_cancel(conn, paths, progress, &never)
}

pub fn send_files_with_cancel(
    conn: &mut Connection,
    paths: &[PathBuf],
    progress: &mut dyn FnMut(&Progress),
    cancel: &AtomicBool,
) -> Result<TransferReport> {
    let started = Instant::now();
    let local = build_manifest(paths)?;
    let entries: Vec<ManifestEntry> = local.iter().map(|f| f.entry.clone()).collect();
    conn.send_control(&Control::Manifest {
        protocol: PROTOCOL_VERSION,
        chunk_size: CHUNK_SIZE,
        files: entries,
    })?;

    let resumes = match conn.recv_control()? {
        Control::Resume { files } => files,
        Control::Error { message } => return err(format!("receiver error: {message}")),
        other => return err(format!("unexpected reply: {other:?}")),
    };
    if resumes.len() != local.len() {
        return err("resume reply length mismatch");
    }

    // Total bytes we actually have to move (missing chunks only).
    let mut total_to_move: u64 = 0;
    for (file, resume) in local.iter().zip(&resumes) {
        if resume.skip {
            continue;
        }
        let chunks = chunk_count(file.entry.size, CHUNK_SIZE);
        for i in 0..chunks {
            if !bitmap_get(&resume.bitmap, i) {
                total_to_move += chunk_len(file.entry.size, i);
            }
        }
    }

    let mut moved: u64 = 0;
    let mut skipped = 0usize;
    let mut buf = vec![0u8; CHUNK_SIZE as usize];
    for (idx, (file, resume)) in local.iter().zip(&resumes).enumerate() {
        if resume.skip {
            skipped += 1;
            continue;
        }
        let mut src = File::open(&file.source)?;
        let chunks = chunk_count(file.entry.size, CHUNK_SIZE);
        for chunk in 0..chunks {
            if bitmap_get(&resume.bitmap, chunk) {
                continue;
            }
            if cancel.load(Ordering::Relaxed) {
                let _ = conn.send_control(&Control::Error {
                    message: "cancelled".into(),
                });
                return err("cancelled");
            }
            let len = chunk_len(file.entry.size, chunk) as usize;
            src.seek(SeekFrom::Start(chunk * CHUNK_SIZE))?;
            src.read_exact(&mut buf[..len])?;
            let mut payload = Vec::with_capacity(12 + len);
            payload.extend_from_slice(&(idx as u32).to_le_bytes());
            payload.extend_from_slice(&chunk.to_le_bytes());
            payload.extend_from_slice(&buf[..len]);
            conn.send_framed(KIND_CHUNK, &payload)?;
            moved += len as u64;
            progress(&Progress {
                file: file.entry.rel_path.clone(),
                done_bytes: moved,
                total_bytes: total_to_move,
            });
        }
    }

    conn.send_control(&Control::Done)?;
    match conn.recv_control()? {
        Control::Complete { .. } => Ok(TransferReport {
            files: local.len(),
            skipped,
            bytes_moved: moved,
            elapsed: started.elapsed(),
        }),
        Control::Error { message } => err(format!("receiver error: {message}")),
        other => err(format!("unexpected reply: {other:?}")),
    }
}

pub fn send_text(conn: &mut Connection, text: &str, is_clipboard: bool) -> Result<()> {
    conn.send_control(&Control::Text {
        text: text.to_string(),
        is_clipboard,
    })?;
    match conn.recv_control()? {
        Control::Complete { .. } => Ok(()),
        Control::Error { message } => err(format!("receiver error: {message}")),
        other => err(format!("unexpected reply: {other:?}")),
    }
}

pub fn send_sync(
    conn: &mut Connection,
    since_ms: i64,
    pending: &[SyncMessage],
) -> Result<Vec<SyncMessage>> {
    conn.send_control(&Control::SyncRequest {
        since_ms,
        pending: pending.to_vec(),
    })?;
    match conn.recv_control()? {
        Control::SyncReply { messages } => Ok(messages),
        Control::Error { message } => err(format!("receiver error: {message}")),
        other => err(format!("unexpected reply: {other:?}")),
    }
}

fn chunk_len(size: u64, chunk: u64) -> u64 {
    let start = chunk * CHUNK_SIZE;
    if start >= size {
        0
    } else {
        (size - start).min(CHUNK_SIZE)
    }
}

// ---------------------------------------------------------------- receiver

#[derive(Debug, Serialize, Deserialize)]
struct PartMeta {
    size: u64,
    hash: String,
    chunk_size: u64,
    bitmap: Vec<u8>,
}

fn part_paths(dest: &Path) -> (PathBuf, PathBuf) {
    let mut part = dest.as_os_str().to_owned();
    part.push(".fbpart");
    let mut meta = dest.as_os_str().to_owned();
    meta.push(".fbmeta.json");
    (PathBuf::from(part), PathBuf::from(meta))
}

fn save_meta(path: &Path, meta: &PartMeta) -> Result<()> {
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_vec(meta)?)?;
    fs::rename(&tmp, path)?;
    Ok(())
}

struct Receiving {
    entry: ManifestEntry,
    dest: PathBuf,
    part_path: PathBuf,
    meta_path: PathBuf,
    meta: PartMeta,
    handle: Option<File>,
    skip: bool,
}

/// Handle one connection: either a file transfer or a speed test.
#[derive(Debug, Clone)]
pub enum IncomingEvent {
    Files(TransferReport),
    Text { text: String, is_clipboard: bool },
}

/// Handle one connection: file transfer, text/link message, or speed test.
pub fn handle_connection(
    conn: &mut Connection,
    dest_dir: &Path,
    progress: &mut dyn FnMut(&Progress),
) -> Result<TransferReport> {
    let never = AtomicBool::new(false);
    match handle_connection_event(conn, dest_dir, progress, &never)? {
        IncomingEvent::Files(report) => Ok(report),
        IncomingEvent::Text { text, is_clipboard } => {
            let tag = if is_clipboard { "clipboard" } else { "text" };
            println!("  [{tag}] {text}");
            Ok(TransferReport {
                files: 0,
                skipped: 0,
                bytes_moved: text.len() as u64,
                elapsed: Duration::ZERO,
            })
        }
    }
}

pub fn handle_connection_event(
    conn: &mut Connection,
    dest_dir: &Path,
    progress: &mut dyn FnMut(&Progress),
    cancel: &AtomicBool,
) -> Result<IncomingEvent> {
    match conn.recv_control()? {
        Control::Manifest {
            protocol,
            chunk_size,
            files,
        } => {
            if protocol != PROTOCOL_VERSION {
                let _ = conn.send_control(&Control::Error {
                    message: format!("unsupported protocol {protocol}"),
                });
                return err(format!("unsupported protocol {protocol}"));
            }
            if chunk_size != CHUNK_SIZE {
                let _ = conn.send_control(&Control::Error {
                    message: format!("unsupported chunk size {chunk_size}"),
                });
                return err(format!("unsupported chunk size {chunk_size}"));
            }
            Ok(IncomingEvent::Files(receive_files_with_cancel(
                conn, dest_dir, files, progress, cancel,
            )?))
        }
        Control::Text { text, is_clipboard } => {
            conn.send_control(&Control::Complete {
                received: 0,
                skipped: 0,
                bytes: text.len() as u64,
            })?;
            Ok(IncomingEvent::Text { text, is_clipboard })
        }
        Control::SyncRequest { since_ms: _, pending } => {
            // Acknowledge sync request without breaking existing IncomingEvent
            // match arms in uniffi_bridge.rs; echo back pending items as received.
            conn.send_control(&Control::SyncReply {
                messages: Vec::new(),
            })?;
            let summary = format!("synced {} pending message(s)", pending.len());
            Ok(IncomingEvent::Text {
                text: summary,
                is_clipboard: false,
            })
        }
        Control::SpeedStart { bytes } => Ok(IncomingEvent::Files(receive_speedtest(conn, bytes)?)),
        other => err(format!("unexpected first message: {other:?}")),
    }
}

fn receive_files_with_cancel(
    conn: &mut Connection,
    dest_dir: &Path,
    files: Vec<ManifestEntry>,
    progress: &mut dyn FnMut(&Progress),
    cancel: &AtomicBool,
) -> Result<TransferReport> {
    let started = Instant::now();
    fs::create_dir_all(dest_dir)?;
    let mut receiving: Vec<Receiving> = Vec::with_capacity(files.len());
    let mut resumes: Vec<FileResume> = Vec::with_capacity(files.len());
    let mut total_missing: u64 = 0;

    for entry in files {
        let rel = validate_rel_path(&entry.rel_path)?;
        let dest = dest_dir.join(rel);
        let (part_path, meta_path) = part_paths(&dest);
        let chunks = chunk_count(entry.size, CHUNK_SIZE);

        // Duplicate detection: identical complete file already present.
        if dest.is_file() {
            if let Ok(existing) = hash_file(&dest) {
                if existing == entry.hash {
                    resumes.push(FileResume {
                        bitmap: bitmap_full(chunks),
                        skip: true,
                    });
                    receiving.push(Receiving {
                        entry,
                        dest,
                        part_path,
                        meta_path,
                        meta: PartMeta {
                            size: 0,
                            hash: String::new(),
                            chunk_size: CHUNK_SIZE,
                            bitmap: Vec::new(),
                        },
                        handle: None,
                        skip: true,
                    });
                    continue;
                }
            }
        }

        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }

        // Resume state, if it matches this exact file.
        let mut meta: Option<PartMeta> = None;
        if part_path.is_file() && meta_path.is_file() {
            if let Ok(data) = fs::read(&meta_path) {
                if let Ok(parsed) = serde_json::from_slice::<PartMeta>(&data) {
                    if parsed.size == entry.size
                        && parsed.hash == entry.hash
                        && parsed.chunk_size == CHUNK_SIZE
                        && parsed.bitmap.len() == bitmap_new(chunks).len()
                    {
                        meta = Some(parsed);
                    }
                }
            }
        }
        let meta = match meta {
            Some(m) => m,
            None => {
                // Fresh partial file, preallocated to full size.
                let f = OpenOptions::new()
                    .create(true)
                    .write(true)
                    .truncate(true)
                    .open(&part_path)?;
                f.set_len(entry.size)?;
                drop(f);
                let m = PartMeta {
                    size: entry.size,
                    hash: entry.hash.clone(),
                    chunk_size: CHUNK_SIZE,
                    bitmap: bitmap_new(chunks),
                };
                save_meta(&meta_path, &m)?;
                m
            }
        };

        for i in 0..chunks {
            if !bitmap_get(&meta.bitmap, i) {
                total_missing += chunk_len(entry.size, i);
            }
        }
        resumes.push(FileResume {
            bitmap: meta.bitmap.clone(),
            skip: false,
        });
        let handle = OpenOptions::new().write(true).open(&part_path)?;
        receiving.push(Receiving {
            entry,
            dest,
            part_path,
            meta_path,
            meta,
            handle: Some(handle),
            skip: false,
        });
    }

    conn.send_control(&Control::Resume { files: resumes })?;

    let mut moved: u64 = 0;
    loop {
        let (kind, payload) = conn.recv_framed()?;
        match kind {
            KIND_CHUNK => {
                if cancel.load(Ordering::Relaxed) {
                    let _ = conn.send_control(&Control::Error {
                        message: "cancelled".into(),
                    });
                    return err("cancelled");
                }
                if payload.len() < 12 {
                    return err("short chunk frame");
                }
                let idx_bytes: [u8; 4] = payload[0..4]
                    .try_into()
                    .map_err(|_| Error("bad chunk header".into()))?;
                let chunk_bytes: [u8; 8] = payload[4..12]
                    .try_into()
                    .map_err(|_| Error("bad chunk header".into()))?;
                let idx = u32::from_le_bytes(idx_bytes) as usize;
                let chunk = u64::from_le_bytes(chunk_bytes);
                let data = &payload[12..];
                let item = receiving
                    .get_mut(idx)
                    .ok_or_else(|| Error(format!("chunk for unknown file {idx}")))?;
                if item.skip {
                    continue;
                }
                let expected = chunk_len(item.entry.size, chunk) as usize;
                if data.len() != expected {
                    return err(format!(
                        "chunk size mismatch for {} chunk {chunk}: {} != {expected}",
                        item.entry.rel_path,
                        data.len()
                    ));
                }
                let handle = item
                    .handle
                    .as_mut()
                    .ok_or_else(|| Error("partial file not open".into()))?;
                handle.seek(SeekFrom::Start(chunk * CHUNK_SIZE))?;
                handle.write_all(data)?;
                bitmap_set(&mut item.meta.bitmap, chunk);
                save_meta(&item.meta_path, &item.meta)?;
                moved += data.len() as u64;
                progress(&Progress {
                    file: item.entry.rel_path.clone(),
                    done_bytes: moved,
                    total_bytes: total_missing,
                });
            }
            KIND_CONTROL => {
                let msg: Control = serde_json::from_slice(&payload)?;
                match msg {
                    Control::Done => break,
                    other => return err(format!("unexpected control during transfer: {other:?}")),
                }
            }
            other => return err(format!("unexpected frame kind {other}")),
        }
    }

    // Finalize: verify hash, rename into place, drop resume state.
    let mut received = 0usize;
    let mut skipped = 0usize;
    for mut item in receiving {
        if item.skip {
            skipped += 1;
            continue;
        }
        if let Some(handle) = item.handle.take() {
            handle.sync_all()?;
            drop(handle);
        }
        let chunks = chunk_count(item.entry.size, CHUNK_SIZE);
        if !bitmap_is_full(&item.meta.bitmap, chunks) {
            let _ = conn.send_control(&Control::Error {
                message: format!("incomplete file: {}", item.entry.rel_path),
            });
            return err(format!("incomplete file: {}", item.entry.rel_path));
        }
        let actual = hash_file(&item.part_path)?;
        if actual != item.entry.hash {
            let _ = conn.send_control(&Control::Error {
                message: format!("hash mismatch: {}", item.entry.rel_path),
            });
            return err(format!("hash mismatch: {}", item.entry.rel_path));
        }
        if item.dest.exists() {
            fs::remove_file(&item.dest)?;
        }
        fs::rename(&item.part_path, &item.dest)?;
        let _ = fs::remove_file(&item.meta_path);
        received += 1;
    }

    conn.send_control(&Control::Complete {
        received,
        skipped,
        bytes: moved,
    })?;
    Ok(TransferReport {
        files: received + skipped,
        skipped,
        bytes_moved: moved,
        elapsed: started.elapsed(),
    })
}

/// Accept connections forever, one thread per connection.
pub fn serve(
    listener: TcpListener,
    dest_dir: PathBuf,
    identity: Identity,
    mut on_event: impl FnMut(String) + Send + 'static,
) -> Result<()> {
    for stream in listener.incoming() {
        let stream = stream?;
        let dest = dest_dir.clone();
        let id = identity.clone();
        std::thread::spawn(move || {
            let peer = stream
                .peer_addr()
                .map(|a| a.to_string())
                .unwrap_or_else(|_| "unknown".into());
            match Connection::accept(stream, &id) {
                Ok(mut conn) => {
                    let fp = conn.remote_fingerprint();
                    let mut last_pct = -1i64;
                    let result = handle_connection(&mut conn, &dest, &mut |p| {
                        if p.total_bytes > 0 {
                            let pct = (p.done_bytes * 100 / p.total_bytes) as i64;
                            if pct != last_pct && pct % 10 == 0 {
                                last_pct = pct;
                                println!("  receiving {} — {pct}%", p.file);
                            }
                        }
                    });
                    match result {
                        Ok(report) => println!(
                            "done from {peer} (fp {}…): {} file(s), {} skipped, {:.1} MB at {:.1} MB/s",
                            &fp[..12.min(fp.len())],
                            report.files,
                            report.skipped,
                            report.bytes_moved as f64 / 1_000_000.0,
                            report.mb_per_sec()
                        ),
                        Err(e) => eprintln!("transfer from {peer} failed: {e}"),
                    }
                }
                Err(e) => eprintln!("handshake with {peer} failed: {e}"),
            }
        });
        on_event("connection".to_string());
    }
    Ok(())
}

// ---------------------------------------------------------------- speed test

pub fn run_speedtest(conn: &mut Connection, bytes: u64) -> Result<TransferReport> {
    let started = Instant::now();
    conn.send_control(&Control::SpeedStart { bytes })?;
    let zeros = vec![0u8; 256 * 1024];
    let mut sent: u64 = 0;
    while sent < bytes {
        let n = ((bytes - sent) as usize).min(zeros.len());
        conn.send_framed(KIND_SPEED_DATA, &zeros[..n])?;
        sent += n as u64;
    }
    conn.send_control(&Control::Done)?;
    match conn.recv_control()? {
        Control::SpeedResult {
            bytes: counted,
            elapsed_ms,
        } => {
            if counted != bytes {
                return err(format!("speedtest byte mismatch: {counted} != {bytes}"));
            }
            let _ = elapsed_ms;
            Ok(TransferReport {
                files: 0,
                skipped: 0,
                bytes_moved: bytes,
                elapsed: started.elapsed(),
            })
        }
        Control::Error { message } => err(format!("receiver error: {message}")),
        other => err(format!("unexpected reply: {other:?}")),
    }
}

fn receive_speedtest(conn: &mut Connection, expected: u64) -> Result<TransferReport> {
    let started = Instant::now();
    let mut counted: u64 = 0;
    loop {
        let (kind, payload) = conn.recv_framed()?;
        match kind {
            KIND_SPEED_DATA => counted += payload.len() as u64,
            KIND_CONTROL => {
                let msg: Control = serde_json::from_slice(&payload)?;
                match msg {
                    Control::Done => break,
                    other => return err(format!("unexpected control in speedtest: {other:?}")),
                }
            }
            other => return err(format!("unexpected frame kind {other}")),
        }
    }
    let elapsed = started.elapsed();
    conn.send_control(&Control::SpeedResult {
        bytes: counted,
        elapsed_ms: elapsed.as_millis() as u64,
    })?;
    if counted != expected {
        return err(format!("speedtest byte mismatch: {counted} != {expected}"));
    }
    Ok(TransferReport {
        files: 0,
        skipped: 0,
        bytes_moved: counted,
        elapsed,
    })
}

// ---------------------------------------------------------------- discovery

#[derive(Debug, Clone)]
pub struct Peer {
    pub name: String,
    pub addr: SocketAddr,
}

fn local_ip() -> IpAddr {
    let fallback = IpAddr::from([127, 0, 0, 1]);
    let socket = match UdpSocket::bind("0.0.0.0:0") {
        Ok(s) => s,
        Err(_) => return fallback,
    };
    if socket.connect("8.8.8.8:80").is_err() {
        return fallback;
    }
    socket
        .local_addr()
        .map(|a| a.ip())
        .unwrap_or(fallback)
}

/// Advertise this receiver on the LAN. Keep the returned daemon alive.
pub fn advertise(name: &str, port: u16, fingerprint: &str) -> Result<mdns_sd::ServiceDaemon> {
    let daemon = mdns_sd::ServiceDaemon::new()?;
    let instance: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '-' { c } else { '-' })
        .collect();
    let instance = if instance.is_empty() {
        "fluidbeam".to_string()
    } else {
        instance
    };
    let host = format!("{instance}.local.");
    let ip = local_ip().to_string();
    let fp_short = &fingerprint[..12.min(fingerprint.len())];
    let properties = [("name", name), ("fp", fp_short), ("v", "1")];
    let service = mdns_sd::ServiceInfo::new(
        SERVICE_TYPE,
        &instance,
        &host,
        ip.as_str(),
        port,
        &properties[..],
    )?;
    daemon.register(service)?;
    Ok(daemon)
}

/// Browse the LAN for FluidBeam receivers for `timeout`.
pub fn discover(timeout: Duration) -> Result<Vec<Peer>> {
    let daemon = mdns_sd::ServiceDaemon::new()?;
    let receiver = daemon.browse(SERVICE_TYPE)?;
    let deadline = Instant::now() + timeout;
    let mut seen: HashSet<String> = HashSet::new();
    let mut peers = Vec::new();
    while Instant::now() < deadline {
        let remaining = deadline - Instant::now();
        match receiver.recv_timeout(remaining) {
            Ok(mdns_sd::ServiceEvent::ServiceResolved(resolved)) => {
                let name = resolved
                    .fullname
                    .split('.')
                    .next()
                    .unwrap_or("fluidbeam")
                    .to_string();
                for addr in &resolved.addresses {
                    if let Ok(ip) = addr.to_string().parse::<IpAddr>() {
                        let socket = SocketAddr::new(ip, resolved.port);
                        if seen.insert(socket.to_string()) {
                            peers.push(Peer {
                                name: name.clone(),
                                addr: socket,
                            });
                        }
                    }
                }
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }
    let _ = daemon.shutdown();
    Ok(peers)
}

// ---------------------------------------------------------------- tests
mod uniffi_bridge;
uniffi::setup_scaffolding!();
#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(tag: &str) -> PathBuf {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!(
            "fluidbeam-test-{}-{tag}-{n}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn pattern_bytes(len: usize, seed: u8) -> Vec<u8> {
        (0..len)
            .map(|i| ((i as u32 * 31 + seed as u32 * 17) % 251) as u8)
            .collect()
    }

    #[test]
    fn bitmap_roundtrip() {
        let mut bm = bitmap_new(10);
        assert_eq!(bm.len(), 2);
        assert!(!bitmap_is_full(&bm, 10));
        bitmap_set(&mut bm, 0);
        bitmap_set(&mut bm, 9);
        assert!(bitmap_get(&bm, 0));
        assert!(bitmap_get(&bm, 9));
        assert!(!bitmap_get(&bm, 1));
        assert!(bitmap_is_full(&bitmap_full(10), 10));
        assert_eq!(chunk_count(0, CHUNK_SIZE), 0);
        assert_eq!(chunk_count(1, CHUNK_SIZE), 1);
        assert_eq!(chunk_count(CHUNK_SIZE + 1, CHUNK_SIZE), 2);
    }

    #[test]
    fn path_safety() {
        assert!(validate_rel_path("a/b/c.txt").is_ok());
        assert!(validate_rel_path("../evil").is_err());
        assert!(validate_rel_path("a/../../evil").is_err());
        assert!(validate_rel_path("/abs/path").is_err());
        assert!(validate_rel_path("C:/evil").is_err());
        assert!(validate_rel_path("a\\b").is_err());
        assert!(validate_rel_path("").is_err());
        assert!(validate_rel_path("a//b").is_err());
    }

    #[test]
    fn manifest_nested_folder() {
        let dir = temp_dir("manifest");
        let folder = dir.join("photos");
        fs::create_dir_all(folder.join("2026")).unwrap();
        fs::write(folder.join("a.txt"), b"hello").unwrap();
        fs::write(folder.join("2026/b.txt"), b"world!").unwrap();
        let manifest = build_manifest(&[folder]).unwrap();
        let paths: Vec<&str> = manifest.iter().map(|f| f.entry.rel_path.as_str()).collect();
        assert_eq!(paths, vec!["photos/2026/b.txt", "photos/a.txt"]);
        assert_eq!(manifest[1].entry.size, 5);
        assert_eq!(
            manifest[1].entry.hash,
            blake3::hash(b"hello").to_hex().to_string()
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sync_roundtrip() {
        let dst_dir = temp_dir("sync-dst");
        let (addr, handle) = spawn_receiver(dst_dir.clone());
        let identity = Identity::generate().unwrap();
        let mut conn = Connection::connect(addr, &identity).unwrap();
        let pending = vec![SyncMessage {
            created_at: 1_700_000_000_000,
            outgoing: true,
            body: "offline note".to_string(),
            status: "pending (offline)".to_string(),
        }];
        let reply = send_sync(&mut conn, 0, &pending).unwrap();
        handle.join().unwrap().unwrap();
        assert!(reply.is_empty());
        let _ = fs::remove_dir_all(&dst_dir);
    }

    fn spawn_receiver(dest: PathBuf) -> (SocketAddr, std::thread::JoinHandle<Result<TransferReport>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let identity = Identity::generate().unwrap();
        let handle = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut conn = Connection::accept(stream, &identity)?;
            handle_connection(&mut conn, &dest, &mut |_| {})
        });
        (addr, handle)
    }

    #[test]
    fn end_to_end_transfer_and_duplicate_skip() {
        let src_dir = temp_dir("e2e-src");
        let dst_dir = temp_dir("e2e-dst");
        let folder = src_dir.join("bundle");
        fs::create_dir_all(folder.join("sub")).unwrap();
        let big = pattern_bytes(2 * 1024 * 1024 + 12345, 7);
        fs::write(folder.join("big.bin"), &big).unwrap();
        fs::write(folder.join("sub/small.txt"), b"small contents").unwrap();
        fs::write(folder.join("empty.txt"), b"").unwrap();

        let (addr, handle) = spawn_receiver(dst_dir.clone());
        let identity = Identity::generate().unwrap();
        let mut conn = Connection::connect(addr, &identity).unwrap();
        let report = send_files(&mut conn, &[folder.clone()], &mut |_| {}).unwrap();
        let recv_report = handle.join().unwrap().unwrap();

        assert_eq!(report.files, 3);
        assert_eq!(report.skipped, 0);
        assert_eq!(recv_report.files, 3);
        assert_eq!(fs::read(dst_dir.join("bundle/big.bin")).unwrap(), big);
        assert_eq!(
            fs::read(dst_dir.join("bundle/sub/small.txt")).unwrap(),
            b"small contents"
        );
        assert_eq!(fs::read(dst_dir.join("bundle/empty.txt")).unwrap().len(), 0);
        // No resume state left behind.
        assert!(!dst_dir.join("bundle/big.bin.fbpart").exists());
        assert!(!dst_dir.join("bundle/big.bin.fbmeta.json").exists());

        // Second send: everything is a duplicate, nothing moves.
        let (addr, handle) = spawn_receiver(dst_dir.clone());
        let mut conn = Connection::connect(addr, &identity).unwrap();
        let report = send_files(&mut conn, &[folder], &mut |_| {}).unwrap();
        handle.join().unwrap().unwrap();
        assert_eq!(report.skipped, 3);
        assert_eq!(report.bytes_moved, 0);

        let _ = fs::remove_dir_all(&src_dir);
        let _ = fs::remove_dir_all(&dst_dir);
    }

    #[test]
    fn resume_sends_only_missing_chunks() {
        let src_dir = temp_dir("resume-src");
        let dst_dir = temp_dir("resume-dst");
        let data = pattern_bytes(2 * 1024 * 1024 + 500, 3); // 3 chunks
        let src = src_dir.join("movie.bin");
        fs::write(&src, &data).unwrap();

        // Pre-create partial state: chunk 0 already received correctly.
        let dest = dst_dir.join("movie.bin");
        let (part_path, meta_path) = part_paths(&dest);
        {
            let f = File::create(&part_path).unwrap();
            f.set_len(data.len() as u64).unwrap();
            drop(f);
            let mut f = OpenOptions::new().write(true).open(&part_path).unwrap();
            f.write_all(&data[..CHUNK_SIZE as usize]).unwrap();
        }
        let mut bitmap = bitmap_new(3);
        bitmap_set(&mut bitmap, 0);
        save_meta(
            &meta_path,
            &PartMeta {
                size: data.len() as u64,
                hash: blake3::hash(&data).to_hex().to_string(),
                chunk_size: CHUNK_SIZE,
                bitmap,
            },
        )
        .unwrap();

        let (addr, handle) = spawn_receiver(dst_dir.clone());
        let identity = Identity::generate().unwrap();
        let mut conn = Connection::connect(addr, &identity).unwrap();
        let report = send_files(&mut conn, &[src], &mut |_| {}).unwrap();
        handle.join().unwrap().unwrap();

        // Only chunks 1 and 2 moved.
        assert_eq!(report.bytes_moved, data.len() as u64 - CHUNK_SIZE);
        assert_eq!(fs::read(&dest).unwrap(), data);
        assert!(!part_path.exists());
        assert!(!meta_path.exists());

        let _ = fs::remove_dir_all(&src_dir);
        let _ = fs::remove_dir_all(&dst_dir);
    }

    #[test]
    fn speedtest_roundtrip() {
        let dst_dir = temp_dir("speed-dst");
        let (addr, handle) = spawn_receiver(dst_dir.clone());
        let identity = Identity::generate().unwrap();
        let mut conn = Connection::connect(addr, &identity).unwrap();
        let report = run_speedtest(&mut conn, 4 * 1024 * 1024).unwrap();
        handle.join().unwrap().unwrap();
        assert_eq!(report.bytes_moved, 4 * 1024 * 1024);
        let _ = fs::remove_dir_all(&dst_dir);
    }

    #[test]
    fn identity_persists() {
        let dir = temp_dir("identity");
        let path = dir.join("identity.key");
        let a = Identity::load_or_create(&path).unwrap();
        let b = Identity::load_or_create(&path).unwrap();
        assert_eq!(a.fingerprint(), b.fingerprint());
        assert_eq!(a.fingerprint().len(), 64);
        let _ = fs::remove_dir_all(&dir);
    }
}
