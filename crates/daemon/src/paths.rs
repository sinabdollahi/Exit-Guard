#![allow(dead_code)]
use std::path::PathBuf;

pub const SUPPORT_DIR: &str = "/Library/Application Support/ExitGuard";
pub const CONFIG: &str = "/Library/Application Support/ExitGuard/config.json";
pub const IPS: &str = "/Library/Application Support/ExitGuard/ips.json";
pub const TOKEN: &str = "/Library/Application Support/ExitGuard/pf.token";
pub const SOCKET: &str = "/var/run/exitguard.sock";
pub const DAEMON: &str = "/Library/PrivilegedHelperTools/com.exitguard.daemon";
pub const PLIST: &str = "/Library/LaunchDaemons/com.exitguard.daemon.plist";
pub const LABEL: &str = "com.exitguard.daemon";
pub const PF_CONF: &str = "/etc/pf.conf";
/// launchd's stdout/stderr file for the daemon (see the plist).
pub const LOG: &str = "/var/log/exitguard.log";

/// Filesystem locations used by the daemon; injectable so tests never touch
/// system directories.
#[derive(Clone, Debug)]
pub struct Paths {
    pub dir: PathBuf,
    pub config: PathBuf,
    pub ips: PathBuf,
    pub token: PathBuf,
    pub socket: PathBuf,
    pub daemon: PathBuf,
    pub plist: PathBuf,
    pub log: PathBuf,
}

impl Paths {
    pub fn system() -> Self {
        Paths {
            dir: SUPPORT_DIR.into(),
            config: CONFIG.into(),
            ips: IPS.into(),
            token: TOKEN.into(),
            socket: SOCKET.into(),
            daemon: DAEMON.into(),
            plist: PLIST.into(),
            log: LOG.into(),
        }
    }
}
