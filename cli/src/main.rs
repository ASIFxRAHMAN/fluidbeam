//! FluidBeam CLI harness (Phase 1): receive / send / speedtest / discover / identity.

use fluidbeam_core::{
    advertise, default_identity_path, discover, run_speedtest, send_files, serve, Connection,
    Identity, Progress, DEFAULT_PORT,
};
use std::net::{SocketAddr, TcpListener};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant};

fn usage() -> &'static str {
    "FluidBeam — chat with your own devices (Phase 1 core harness)

USAGE:
  fluidbeam receive --dir <path> [--port 53318] [--name <device>]
  fluidbeam send <host:port> <path...>
  fluidbeam speedtest <host:port> [--mb 256]
  fluidbeam discover
  fluidbeam identity"
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = run(&args);
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let Some(cmd) = args.first().map(|s| s.as_str()) else {
        println!("{}", usage());
        return Ok(());
    };
    match cmd {
        "identity" => {
            let id = Identity::load_or_create(&default_identity_path())?;
            println!("fingerprint: {}", id.fingerprint());
            Ok(())
        }
        "discover" => {
            println!("searching for FluidBeam devices (3s)…");
            let peers = discover(Duration::from_secs(3))?;
            if peers.is_empty() {
                println!("no devices found");
            }
            for peer in peers {
                println!("{}  {}", peer.name, peer.addr);
            }
            Ok(())
        }
        "receive" => receive(&args[1..]),
        "send" => send(&args[1..]),
        "speedtest" => speedtest(&args[1..]),
        "-h" | "--help" | "help" => {
            println!("{}", usage());
            Ok(())
        }
        other => Err(format!("unknown command {other:?}\n\n{}", usage()).into()),
    }
}

fn flag_value(args: &[String], flag: &str) -> Option<String> {
    args.windows(2)
        .find(|w| w[0] == flag)
        .map(|w| w[1].clone())
}

fn receive(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let dir = flag_value(args, "--dir")
        .map(PathBuf::from)
        .ok_or("--dir <path> is required")?;
    let port: u16 = flag_value(args, "--port")
        .map(|v| v.parse())
        .transpose()
        .map_err(|_| "invalid --port")?
        .unwrap_or(DEFAULT_PORT);
    let name = flag_value(args, "--name").unwrap_or_else(|| "fluidbeam".to_string());

    std::fs::create_dir_all(&dir)?;
    let identity = Identity::load_or_create(&default_identity_path())?;
    let listener = TcpListener::bind(("0.0.0.0", port))?;
    println!("FluidBeam receiver '{name}' listening on port {port}");
    println!("saving to {}", dir.display());
    println!("fingerprint: {}", identity.fingerprint());

    // Advertise on the LAN; discovery failure is not fatal (direct IP works).
    let _daemon = match advertise(&name, port, &identity.fingerprint()) {
        Ok(d) => {
            println!("advertising as {name}._fluidbeam._tcp.local.");
            Some(d)
        }
        Err(e) => {
            eprintln!("warning: mDNS advertising failed: {e}");
            None
        }
    };
    println!("waiting for connections… (Ctrl+C to stop)");
    serve(listener, dir, identity, |_| {})?;
    Ok(())
}

fn parse_addr(s: &str) -> Result<SocketAddr, Box<dyn std::error::Error>> {
    // Accept bare host/IP by appending the default port.
    let candidate = if s.contains(':') {
        s.to_string()
    } else {
        format!("{s}:{DEFAULT_PORT}")
    };
    candidate
        .parse::<SocketAddr>()
        .map_err(|_| format!("invalid address {s:?} (expected host:port)").into())
}

fn progress_printer(started: Instant) -> impl FnMut(&Progress) {
    let mut last_pct = -1i64;
    move |p: &Progress| {
        if p.total_bytes == 0 {
            return;
        }
        let pct = (p.done_bytes * 100 / p.total_bytes) as i64;
        if pct != last_pct {
            last_pct = pct;
            let secs = started.elapsed().as_secs_f64();
            let mbps = if secs > 0.0 {
                p.done_bytes as f64 / secs / 1_000_000.0
            } else {
                0.0
            };
            print!("\r{} — {pct}%  {mbps:.1} MB/s   ", p.file);
            use std::io::Write;
            let _ = std::io::stdout().flush();
        }
    }
}

fn send(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let Some(addr_str) = args.first() else {
        return Err("usage: fluidbeam send <host:port> <path...>".into());
    };
    let paths: Vec<PathBuf> = args[1..].iter().map(PathBuf::from).collect();
    if paths.is_empty() {
        return Err("nothing to send: give at least one file or folder".into());
    }
    let addr = parse_addr(addr_str)?;
    let identity = Identity::load_or_create(&default_identity_path())?;
    let mut conn = Connection::connect(addr, &identity)?;
    println!(
        "connected to {addr} (peer fingerprint {}…)",
        &conn.remote_fingerprint()[..12]
    );
    let started = Instant::now();
    let mut printer = progress_printer(started);
    let report = send_files(&mut conn, &paths, &mut printer)?;
    println!(
        "\ndone: {} file(s), {} skipped as duplicates, {:.1} MB moved at {:.1} MB/s",
        report.files,
        report.skipped,
        report.bytes_moved as f64 / 1_000_000.0,
        report.mb_per_sec()
    );
    Ok(())
}

fn speedtest(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let Some(addr_str) = args.first() else {
        return Err("usage: fluidbeam speedtest <host:port> [--mb 256]".into());
    };
    let mb: u64 = flag_value(args, "--mb")
        .map(|v| v.parse())
        .transpose()
        .map_err(|_| "invalid --mb")?
        .unwrap_or(256);
    let addr = parse_addr(addr_str)?;
    let identity = Identity::load_or_create(&default_identity_path())?;
    let mut conn = Connection::connect(addr, &identity)?;
    println!("speedtesting {mb} MiB through the encrypted connection to {addr}…");
    let report = run_speedtest(&mut conn, mb * 1024 * 1024)?;
    println!(
        "result: {:.1} MB in {:.2}s = {:.1} MB/s",
        report.bytes_moved as f64 / 1_000_000.0,
        report.elapsed.as_secs_f64(),
        report.mb_per_sec()
    );
    Ok(())
}
