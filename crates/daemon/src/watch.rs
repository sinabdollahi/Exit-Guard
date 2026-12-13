use crate::event::Event;
use exitguard_core::{detect_tunnel, Input, TunnelDetect};
use std::process::Command;
use std::sync::mpsc::Sender;
use std::thread;
use std::time::Duration;

/// Passes a value through only when it differs from the previous one
/// (the first value always passes).
#[derive(Default)]
pub struct ChangeFilter {
    last: Option<TunnelDetect>,
}

impl ChangeFilter {
    pub fn update(&mut self, d: TunnelDetect) -> Option<TunnelDetect> {
        if self.last.as_ref() == Some(&d) {
            return None;
        }
        self.last = Some(d.clone());
        Some(d)
    }
}

/// Stdout of a command; empty on any failure (fail closed: detects no tunnel).
fn run(cmd: &str, args: &[&str]) -> String {
    Command::new(cmd)
        .args(args)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}

pub fn spawn_tunnel_watch(tx: Sender<Event>) {
    thread::spawn(move || {
        let mut filter = ChangeFilter::default();
        loop {
            let netstat = run("/usr/sbin/netstat", &["-rn", "-f", "inet"]);
            let ifconfig = run("/sbin/ifconfig", &[]);
            if let Some(d) = filter.update(detect_tunnel(&netstat, &ifconfig)) {
                if tx.send(Event::Input(Input::Tunnel(d))).is_err() {
                    return;
                }
            }
            if tx.send(Event::AnchorTick).is_err() {
                return;
            }
            thread::sleep(Duration::from_secs(1));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn change_filter_sends_first_and_changes_only() {
        let mut f = ChangeFilter::default();
        assert_eq!(f.update(TunnelDetect::None), Some(TunnelDetect::None));
        assert_eq!(f.update(TunnelDetect::None), None);
        let s = TunnelDetect::SplitOnly("utun4".into());
        assert_eq!(f.update(s.clone()), Some(s.clone()));
        assert_eq!(f.update(s), None);
        assert_eq!(f.update(TunnelDetect::None), Some(TunnelDetect::None));
    }
}
