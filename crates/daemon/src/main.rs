mod checker;
mod daemon;
mod engine;
mod event;
mod paths;
mod pf;
mod resolver;
mod server;
mod watch;

use daemon::{load_json, write_atomic, Daemon};
use engine::Engine;
use exitguard_core::{Config, IpStore};
use paths::Paths;
use pf::{Pf, PfCtl};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::{exit, Command};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn die(what: &str, e: impl std::fmt::Display) -> ! {
    eprintln!("exitguardd: {what}: {e}");
    exit(1)
}

/// Removes everything the installer put on disk, then asks launchd to stop
/// the job shortly after (so the uninstall reply can still be delivered).
fn remove_installation(p: &Paths) {
    let _ = fs::remove_dir_all(&p.dir);
    for f in [&p.socket, &p.plist, &p.daemon] {
        let _ = fs::remove_file(f);
    }
    let target = format!("system/{}", paths::LABEL);
    let _ = Command::new("/bin/sh")
        .args([
            "-c",
            "sleep 1; exec /bin/launchctl bootout \"$1\"",
            "sh",
            &target,
        ])
        .spawn();
}

fn main() {
    let paths = Paths::system();
    let now = unix_now();

    // 1. Data dir.
    if let Err(e) = fs::create_dir_all(&paths.dir)
        .and_then(|_| fs::set_permissions(&paths.dir, fs::Permissions::from_mode(0o755)))
    {
        die("data dir", e);
    }

    // 2. Config and IP store (defaults if missing or corrupt).
    let config: Config = load_json(&paths.config, "config.json").unwrap_or_default();
    let mut store: IpStore = load_json(&paths.ips, "ips.json").unwrap_or_default();
    store.prune(now);
    store.seed(now);

    // 3. Release the previous run's pf token, if any.
    let mut pf = PfCtl;
    if let Ok(old) = fs::read_to_string(&paths.token) {
        let old = old.trim();
        if !old.is_empty() {
            if let Err(e) = pf.release(old) {
                eprintln!("exitguardd: release old token: {e}");
            }
        }
    }

    // 4. Load rules (blocked/empty first), then enable pf.
    let pf_conf = fs::read_to_string(paths::PF_CONF).unwrap_or_else(|e| die("read pf.conf", e));
    let mut engine =
        Engine::start(pf, config, store, now, &pf_conf).unwrap_or_else(|e| die("engine start", e));
    let token = engine
        .pf_mut()
        .enable()
        .unwrap_or_else(|e| die("enable pf", e));
    if let Err(e) = write_atomic(&paths.token, token.as_bytes(), 0o600) {
        eprintln!("exitguardd: write token: {e}");
    }

    // 5. Socket.
    let listener = server::bind(&paths.socket).unwrap_or_else(|e| die("bind socket", e));

    // 6. Threads and event loop.
    let (tx, rx) = channel();
    let (job_tx, job_rx) = channel();
    let hosts = Arc::new(Mutex::new(vec![]));
    watch::spawn_tunnel_watch(tx.clone());
    checker::spawn_checker(tx.clone(), job_rx);
    let kick = resolver::spawn_resolver(tx.clone(), hosts.clone());
    server::spawn_server(listener, tx);
    let mut daemon = Daemon::new(
        engine,
        paths,
        job_tx,
        hosts,
        kick,
        Box::new(unix_now),
        Box::new(remove_installation),
        Some(token),
    );
    eprintln!("exitguardd: started");
    for ev in rx {
        daemon.handle(ev);
    }
}
