use crate::event::Event;
use exitguard_core::{parse_trace, Input, Trace, Tunnel};
use std::process::Command;
use std::sync::mpsc::{Receiver, Sender};
use std::thread;

pub struct CheckJob {
    /// Tunnel snapshot at dispatch time; echoed back with the result.
    pub tunnel: Tunnel,
}

/// The regular Cloudflare host first: some VPNs block TLS to the 1.1.1.1 /
/// 1.0.0.1 DoH addresses. The IPs remain as fallbacks in case that host shares
/// an address with a guarded service (blocked while not Allowed).
const URLS: [&str; 3] = [
    "https://www.cloudflare.com/cdn-cgi/trace",
    "https://1.1.1.1/cdn-cgi/trace",
    "https://1.0.0.1/cdn-cgi/trace",
];

fn valid_ifname(s: &str) -> bool {
    s.strip_prefix("utun")
        .is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
}

/// `-q` first so root's ~/.curlrc is ignored; `--noproxy *` so proxy
/// settings cannot send the check elsewhere.
fn curl_args(ifname: &str, url: &str) -> Vec<String> {
    [
        "-q",
        "--noproxy",
        "*",
        "--interface",
        ifname,
        "-sS",
        "-m",
        "3",
        url,
    ]
    .map(String::from)
    .to_vec()
}

fn fetch(ifname: &str, url: &str) -> Result<String, String> {
    let out = Command::new("/usr/bin/curl")
        .args(curl_args(ifname, url))
        .output()
        .map_err(|e| format!("curl: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "curl failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

pub fn check(ifname: &str) -> Result<Trace, String> {
    if !valid_ifname(ifname) {
        return Err(format!("invalid interface name: {ifname:?}"));
    }
    let mut last = String::new();
    for url in URLS {
        match fetch(ifname, url).and_then(|b| parse_trace(&b)) {
            Ok(t) => return Ok(t),
            Err(e) => last = e,
        }
    }
    Err(last)
}

pub fn spawn_checker(tx: Sender<Event>, rx: Receiver<CheckJob>) {
    thread::spawn(move || {
        while let Ok(mut job) = rx.recv() {
            while let Ok(newer) = rx.try_recv() {
                job = newer;
            }
            let input = match check(&job.tunnel.ifname) {
                Ok(trace) => Input::CheckOk {
                    tunnel: job.tunnel,
                    trace,
                },
                Err(error) => Input::CheckFailed {
                    tunnel: job.tunnel,
                    error,
                },
            };
            if tx.send(Event::Input(input)).is_err() {
                return;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore]
    fn live_check_through_tunnel() {
        let t = check(&std::env::var("EG_IF").unwrap_or("utun5".into())).unwrap();
        assert_eq!(t.loc.len(), 2);
    }
    #[test]
    fn hostname_endpoint_first_then_ip_fallbacks() {
        // Some VPNs block TLS to 1.1.1.1/1.0.0.1 (DoH endpoints), so the
        // regular Cloudflare host goes first; the IPs stay as fallbacks in
        // case that host shares an address with a guarded (blocked) service.
        assert_eq!(
            URLS,
            [
                "https://www.cloudflare.com/cdn-cgi/trace",
                "https://1.1.1.1/cdn-cgi/trace",
                "https://1.0.0.1/cdn-cgi/trace",
            ]
        );
    }
    #[test]
    fn curl_args_for_utun5() {
        let a = curl_args("utun5", "https://1.1.1.1/cdn-cgi/trace");
        assert_eq!(
            a,
            [
                "-q",
                "--noproxy",
                "*",
                "--interface",
                "utun5",
                "-sS",
                "-m",
                "3",
                "https://1.1.1.1/cdn-cgi/trace"
            ]
        );
    }
    #[test]
    fn rejects_bad_ifname() {
        for bad in ["en0", "utun", "utun5; id", "utun5 ", "-utun5", ""] {
            assert!(
                check(bad).unwrap_err().contains("invalid interface"),
                "{bad}"
            );
        }
    }
}
