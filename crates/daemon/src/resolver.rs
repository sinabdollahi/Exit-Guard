use crate::event::Event;
use std::net::{IpAddr, ToSocketAddrs};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

pub fn resolve_host(host: &str) -> Vec<IpAddr> {
    match (host, 443).to_socket_addrs() {
        Ok(it) => it.map(|sa| sa.ip()).collect(),
        Err(_) => Vec::new(),
    }
}

/// Resolves every (service, hosts) pair every 60 s and whenever `()` is sent
/// on the returned channel; emits one `Event::Resolved` per service.
pub fn spawn_resolver(
    tx: Sender<Event>,
    hosts: Arc<Mutex<Vec<(String, Vec<String>)>>>,
) -> Sender<()> {
    let (kick_tx, kick_rx) = channel::<()>();
    thread::spawn(move || loop {
        let list = hosts.lock().map(|g| g.clone()).unwrap_or_default();
        for (service, hs) in list {
            let mut ips: Vec<IpAddr> = hs.iter().flat_map(|h| resolve_host(h)).collect();
            ips.sort();
            ips.dedup();
            if tx.send(Event::Resolved { service, ips }).is_err() {
                return;
            }
        }
        match kick_rx.recv_timeout(Duration::from_secs(60)) {
            // Several kicks while resolving need only one more pass.
            Ok(()) => while kick_rx.try_recv().is_ok() {},
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => thread::sleep(Duration::from_secs(60)),
        }
    });
    kick_tx
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resolve_localhost() {
        assert!(resolve_host("localhost").iter().any(|ip| ip.is_loopback()));
    }
}
