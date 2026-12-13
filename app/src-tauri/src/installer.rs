//! Installs, updates and removes the root helper (`exitguardd`).
//!
//! Install copies the daemon and its launchd plist out of the app bundle
//! into a private temp dir first (as the user), because a root process
//! started by `osascript … with administrator privileges` can't read files
//! under TCC-protected folders such as ~/Desktop or ~/Downloads. One admin
//! prompt then installs from that staging dir.

use crate::client;
use exitguard_core::{detect_tunnel, parse_trace, Request, Response, TunnelDetect};
use serde::Serialize;
use std::fs;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const LABEL: &str = "com.exitguard.daemon";
const DAEMON_DST: &str = "/Library/PrivilegedHelperTools/com.exitguard.daemon";
const PLIST_DST: &str = "/Library/LaunchDaemons/com.exitguard.daemon.plist";
const SUPPORT_DIR: &str = "/Library/Application Support/ExitGuard";
const LOG: &str = "/var/log/exitguard.log";

/// Error text for a cancelled password prompt; the UI shows "… cancelled".
pub const CANCELLED: &str = "cancelled";

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum HelperState {
    Missing,
    /// Installed but not answering (timeout, busy): not a reason to set up again.
    Unresponsive,
    Running {
        version: String,
    },
    Outdated {
        version: String,
    },
}

pub trait HelperInstaller {
    fn state(&self) -> HelperState;
    fn install(&self) -> Result<(), String>;
    fn uninstall(&self) -> Result<(), String>;
}

pub struct ScriptInstaller {
    pub bundle_daemon: PathBuf,
    pub bundle_plist: PathBuf,
}

impl ScriptInstaller {
    /// Helper files inside the running app bundle (`Contents/MacOS/exitguardd`,
    /// `Contents/Library/LaunchDaemons/…plist`). Debug builds outside a bundle
    /// fall back to the repo's release build.
    pub fn from_bundle() -> Self {
        let exe = std::env::current_exe().unwrap_or_default();
        let macos = exe.parent().map(Path::to_path_buf).unwrap_or_default();
        let s = ScriptInstaller {
            bundle_daemon: macos.join("exitguardd"),
            bundle_plist: macos
                .join("../Library/LaunchDaemons")
                .join(format!("{LABEL}.plist")),
        };
        #[cfg(debug_assertions)]
        if !s.bundle_daemon.exists() || !s.bundle_plist.exists() {
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
            return ScriptInstaller {
                bundle_daemon: root.join("target/release/exitguardd"),
                bundle_plist: root
                    .join("crates/daemon/launchd")
                    .join(format!("{LABEL}.plist")),
            };
        }
        s
    }
}

impl HelperInstaller for ScriptInstaller {
    fn state(&self) -> HelperState {
        helper_state_from(client::request(&Request::Status), env!("CARGO_PKG_VERSION"))
    }

    fn install(&self) -> Result<(), String> {
        for f in [&self.bundle_daemon, &self.bundle_plist] {
            if !f.is_file() {
                return Err(format!("Helper file missing from the app: {}", f.display()));
            }
        }
        let stage = make_stage_dir().map_err(|e| format!("Couldn't prepare the helper: {e}"))?;
        let daemon = stage.join("exitguardd");
        let plist = stage.join(format!("{LABEL}.plist"));
        let result = fs::copy(&self.bundle_daemon, &daemon)
            .and_then(|_| fs::copy(&self.bundle_plist, &plist))
            .map_err(|e| format!("Couldn't prepare the helper: {e}"))
            .and_then(|_| run_admin(&install_script(&daemon, &plist)));
        let _ = fs::remove_dir_all(&stage);
        result
    }

    fn uninstall(&self) -> Result<(), String> {
        // The helper removes itself (rules, files, launchd job) when asked;
        // only if it can't be asked do we need the password.
        match client::request(&Request::Uninstall) {
            Ok(Response::Ok) => Ok(()),
            _ => run_admin(&uninstall_script()),
        }
    }
}

pub fn helper_state_from(res: Result<Response, String>, app_version: &str) -> HelperState {
    match res {
        Ok(Response::Status(s)) if s.version == app_version => {
            HelperState::Running { version: s.version }
        }
        Ok(Response::Status(s)) => HelperState::Outdated { version: s.version },
        Err(e) if e != "helper_not_running" => HelperState::Unresponsive,
        _ => HelperState::Missing,
    }
}

/// Single-quote for /bin/sh.
pub fn shell_quote(p: &Path) -> String {
    format!("'{}'", p.to_string_lossy().replace('\'', r"'\''"))
}

pub fn install_script(daemon: &Path, plist: &Path) -> String {
    // Stop the old job and wait (≤5 s) for it to go: bootstrapping right after
    // bootout races, and `install` replaces the binary rather than writing
    // over the running one.
    let stop = format!(
        "launchctl bootout system/{LABEL} 2>/dev/null || true; \
         i=0; while launchctl print system/{LABEL} >/dev/null 2>&1 && [ $i -lt 50 ]; do sleep 0.1; i=$((i+1)); done"
    );
    let steps = [
        "install -d -o root -g wheel -m 0755 /Library/PrivilegedHelperTools".to_string(),
        format!(
            "install -m 0755 -o root -g wheel {} {DAEMON_DST}",
            shell_quote(daemon)
        ),
        format!(
            "install -m 0644 -o root -g wheel {} {PLIST_DST}",
            shell_quote(plist)
        ),
        // A downloaded app is quarantined and the copies inherit it; launchd
        // then refuses the job ("Bootstrap failed: 5"). The user already
        // approved the app (Open Anyway), so clear it on our two files only.
        format!(
            "{{ /usr/bin/xattr -d com.apple.quarantine {DAEMON_DST} {PLIST_DST} 2>/dev/null || true; }}"
        ),
        format!("launchctl bootstrap system {PLIST_DST}"),
    ];
    format!("{stop}; {}", steps.join(" && "))
}

/// Fallback when the helper does not answer: does what the helper's own
/// uninstall does, including releasing its pf enable token.
pub fn uninstall_script() -> String {
    let support = Path::new(SUPPORT_DIR);
    format!(
        "launchctl bootout system/{LABEL} 2>/dev/null; pfctl -f /etc/pf.conf 2>/dev/null; \
         t=$(cat {token} 2>/dev/null); [ -n \"$t\" ] && pfctl -X \"$t\" 2>/dev/null; \
         rm -f {DAEMON_DST} {PLIST_DST} {sock} {LOG} && rm -rf {support}",
        token = shell_quote(&support.join("pf.token")),
        sock = client::SOCKET_PATH,
        support = shell_quote(support),
    )
}

/// AppleScript that runs `script` as root after one password prompt.
pub fn applescript(script: &str) -> String {
    let escaped = script.replace('\\', r"\\").replace('"', "\\\"");
    format!("do shell script \"{escaped}\" with administrator privileges")
}

pub fn osascript_error(stderr: &str) -> String {
    if stderr.contains("(-128)") {
        CANCELLED.to_string()
    } else {
        stderr.trim().to_string()
    }
}

fn run_admin(script: &str) -> Result<(), String> {
    let out = Command::new("/usr/bin/osascript")
        .args(["-e", &applescript(script)])
        .output()
        .map_err(|e| format!("osascript: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(osascript_error(&String::from_utf8_lossy(&out.stderr)))
    }
}

/// A fresh, private (0700) directory under the temp dir, like `mkdtemp`.
pub fn make_stage_dir() -> std::io::Result<PathBuf> {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let mut last = None;
    for _ in 0..16 {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "exitguard-install.{}.{nanos:x}.{n}",
            std::process::id()
        ));
        match fs::DirBuilder::new().mode(0o700).create(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => last = Some(e),
            Err(e) => return Err(e),
        }
    }
    Err(last.unwrap_or_else(|| std::io::Error::other("no temp dir")))
}

/// Country to pre-select in onboarding: the current exit, but only when a
/// full VPN tunnel is up (otherwise the trace shows the real location).
pub fn preselect(
    detect: &TunnelDetect,
    fetch_trace: impl FnOnce() -> Result<String, String>,
) -> Option<String> {
    if !matches!(detect, TunnelDetect::Full(_)) {
        return None;
    }
    let loc = parse_trace(&fetch_trace().ok()?).ok()?.loc;
    exitguard_core::country_name(&loc).map(|_| loc)
}

fn run(cmd: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(cmd)
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!("{cmd} failed"));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// `-q` first so ~/.curlrc is ignored; `--noproxy *` so proxy env can't redirect it.
const TRACE_CURL_ARGS: &[&str] = &["-q", "--noproxy", "*", "-sS", "-m", "3"];

/// Regular Cloudflare host first (some VPNs block TLS to 1.1.1.1), IP as fallback.
const TRACE_URLS: [&str; 2] = [
    "https://www.cloudflare.com/cdn-cgi/trace",
    "https://1.1.1.1/cdn-cgi/trace",
];

fn fetch_trace() -> Result<String, String> {
    let mut last = String::new();
    for url in TRACE_URLS {
        let mut args = TRACE_CURL_ARGS.to_vec();
        args.push(url);
        match run("/usr/bin/curl", &args) {
            Ok(body) if parse_trace(&body).is_ok() => return Ok(body),
            Ok(_) => last = format!("unexpected trace reply from {url}"),
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// One-off, app-side exit-country lookup for onboarding.
pub fn current_exit_country() -> Option<String> {
    let netstat = run("/usr/sbin/netstat", &["-rn", "-f", "inet"]).ok()?;
    let ifconfig = run("/sbin/ifconfig", &[]).ok()?;
    preselect(&detect_tunnel(&netstat, &ifconfig), fetch_trace)
}

#[cfg(test)]
mod tests {
    use super::*;
    use exitguard_core::{Config, Response, Status, TunnelDetect};
    use std::path::Path;

    fn status_with_version(v: &str) -> Response {
        Response::Status(Box::new(Status {
            version: v.into(),
            state: "disabled".into(),
            reason: None,
            ifname: None,
            exit_ip: None,
            loc: None,
            last_check_unix: None,
            last_error: None,
            ip_counts: Default::default(),
            config: Config::default(),
            custom_errors: vec![],
        }))
    }

    #[test]
    fn install_script_quotes_paths() {
        let s = install_script(
            Path::new("/Applications/Exit Guard.app/Contents/MacOS/exitguardd"),
            Path::new("/x/y.plist"),
        );
        assert!(s.contains("'/Applications/Exit Guard.app/Contents/MacOS/exitguardd'"));
        assert!(s.contains(
            "launchctl bootstrap system /Library/LaunchDaemons/com.exitguard.daemon.plist"
        ));
    }

    #[test]
    fn install_script_clears_quarantine_before_bootstrap() {
        // A downloaded app carries com.apple.quarantine; copied onto the
        // helper it makes `launchctl bootstrap` fail with error 5.
        let s = install_script(Path::new("/s/d"), Path::new("/s/p.plist"));
        let clear = s
            .find("{ /usr/bin/xattr -d com.apple.quarantine /Library/PrivilegedHelperTools/com.exitguard.daemon /Library/LaunchDaemons/com.exitguard.daemon.plist 2>/dev/null || true; }")
            .expect("quarantine clear step");
        let plist = s.find("install -m 0644").unwrap();
        let boot = s.find("launchctl bootstrap").unwrap();
        assert!(plist < clear && clear < boot);
        assert!(std::process::Command::new("/bin/sh")
            .args(["-n", "-c", &s])
            .status()
            .unwrap()
            .success());
    }

    #[test]
    fn install_script_order_and_modes() {
        let s = install_script(Path::new("/s/d"), Path::new("/s/p.plist"));
        let at = |needle: &str| {
            s.find(needle)
                .unwrap_or_else(|| panic!("missing {needle:?} in {s}"))
        };
        let bootout = at("launchctl bootout system/com.exitguard.daemon 2>/dev/null || true");
        let wait = at("launchctl print system/com.exitguard.daemon");
        let dir = at("install -d -o root -g wheel -m 0755 /Library/PrivilegedHelperTools");
        let bin = at("install -m 0755 -o root -g wheel '/s/d' /Library/PrivilegedHelperTools/com.exitguard.daemon");
        let plist = at("install -m 0644 -o root -g wheel '/s/p.plist' /Library/LaunchDaemons/com.exitguard.daemon.plist");
        let boot = at("launchctl bootstrap system");
        assert!(bootout < wait && wait < dir && dir < bin && bin < plist && plist < boot);
        assert!(!s.contains("cp "), "never cp over the live binary");
    }

    #[test]
    fn shell_quote_escapes_single_quotes() {
        assert_eq!(shell_quote(Path::new("/a b/it's")), r"'/a b/it'\''s'");
        let s = install_script(Path::new("/t/it's/d"), Path::new("/t/p"));
        assert!(s.contains(r"'/t/it'\''s/d'"));
    }

    #[test]
    fn applescript_wraps_and_escapes() {
        let a = applescript(r#"echo "x" '\'"#);
        assert_eq!(
            a,
            r#"do shell script "echo \"x\" '\\'" with administrator privileges"#
        );
    }

    #[test]
    fn uninstall_script_removes_everything() {
        let s = uninstall_script();
        for needle in [
            "launchctl bootout system/com.exitguard.daemon",
            "pfctl -f /etc/pf.conf",
            "rm -f /Library/PrivilegedHelperTools/com.exitguard.daemon /Library/LaunchDaemons/com.exitguard.daemon.plist /var/run/exitguard.sock",
            "rm -rf '/Library/Application Support/ExitGuard'",
            "pfctl -X \"$t\"",
            "exitguard.sock /var/log/exitguard.log && rm -rf",
        ] {
            assert!(s.contains(needle), "missing {needle:?} in {s}");
        }
        // The token is released before the support dir (which holds it) goes.
        assert!(s.find("pfctl -X").unwrap() < s.find("rm -rf").unwrap());
    }

    #[test]
    fn scripts_are_valid_sh() {
        // `sh -n` parses without running anything.
        for s in [
            install_script(Path::new("/t/it's here/d"), Path::new("/t/p")),
            uninstall_script(),
        ] {
            let ok = std::process::Command::new("/bin/sh")
                .args(["-n", "-c", &s])
                .status()
                .unwrap()
                .success();
            assert!(ok, "sh -n rejected: {s}");
        }
    }

    #[test]
    fn cancelled_password_prompt_is_recognised() {
        assert_eq!(
            osascript_error("0:47: execution error: User canceled. (-128)"),
            CANCELLED
        );
        assert!(osascript_error("execution error: boom (1)").contains("boom"));
    }

    #[test]
    fn outdated_when_version_differs() {
        assert!(matches!(
            helper_state_from(Ok(status_with_version("0.0.1")), "0.1.0"),
            HelperState::Outdated { .. }
        ));
    }

    #[test]
    fn running_when_version_matches() {
        assert_eq!(
            helper_state_from(Ok(status_with_version("0.1.0")), "0.1.0"),
            HelperState::Running {
                version: "0.1.0".into()
            }
        );
    }

    #[test]
    fn unresponsive_when_helper_errors_or_times_out() {
        for e in [
            "read from helper failed: timed out",
            "cannot connect to helper: busy",
        ] {
            assert_eq!(
                helper_state_from(Err(e.into()), "0.1.0"),
                HelperState::Unresponsive
            );
        }
    }

    #[test]
    fn missing_when_not_reachable() {
        assert_eq!(
            helper_state_from(Err("helper_not_running".into()), "0.1.0"),
            HelperState::Missing
        );
        assert_eq!(
            helper_state_from(
                Ok(Response::Error {
                    message: "uninstalled".into()
                }),
                "0.1.0"
            ),
            HelperState::Missing
        );
    }

    fn full() -> TunnelDetect {
        TunnelDetect::Full(exitguard_core::Tunnel {
            ifname: "utun4".into(),
            local_ip: "10.0.0.2".parse().unwrap(),
            server_ip: None,
        })
    }

    #[test]
    fn preselect_only_with_full_tunnel() {
        let mut called = false;
        assert_eq!(
            preselect(&TunnelDetect::None, || {
                called = true;
                Ok(String::new())
            }),
            None
        );
        assert_eq!(
            preselect(&TunnelDetect::SplitOnly("utun4".into()), || {
                called = true;
                Ok(String::new())
            }),
            None
        );
        assert!(!called, "no trace request without a full tunnel");
        assert_eq!(
            preselect(&full(), || Ok("ip=203.0.113.24\nloc=GB\n".into())),
            Some("GB".into())
        );
    }

    #[test]
    fn preselect_nothing_on_failure_or_unknown() {
        assert_eq!(preselect(&full(), || Err("timeout".into())), None);
        assert_eq!(preselect(&full(), || Ok("garbage".into())), None);
        assert_eq!(
            preselect(&full(), || Ok("ip=1.2.3.4\nloc=XX\n".into())),
            None
        );
        assert_eq!(
            preselect(&full(), || Ok("ip=1.2.3.4\nloc=T1\n".into())),
            None
        );
    }

    #[test]
    fn trace_tries_cloudflare_host_then_ip() {
        assert_eq!(
            TRACE_URLS,
            [
                "https://www.cloudflare.com/cdn-cgi/trace",
                "https://1.1.1.1/cdn-cgi/trace",
            ]
        );
    }
    #[test]
    fn trace_curl_ignores_curlrc_and_proxies() {
        assert_eq!(TRACE_CURL_ARGS[0], "-q");
        assert!(TRACE_CURL_ARGS.windows(2).any(|w| w == ["--noproxy", "*"]));
        assert!(TRACE_CURL_ARGS.windows(2).any(|w| w == ["-m", "3"]));
    }

    #[test]
    fn stage_dir_is_private_and_unique() {
        use std::os::unix::fs::PermissionsExt;
        let a = make_stage_dir().unwrap();
        let b = make_stage_dir().unwrap();
        assert_ne!(a, b);
        assert_eq!(
            std::fs::metadata(&a).unwrap().permissions().mode() & 0o777,
            0o700
        );
        std::fs::remove_dir(&a).unwrap();
        std::fs::remove_dir(&b).unwrap();
    }
}
