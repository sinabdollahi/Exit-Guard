use crate::event::Event;
use exitguard_core::{Request, Response};
use std::ffi::CStr;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::mpsc::{channel, Sender};
use std::thread;
use std::time::Duration;

const ADMIN_GID: u32 = 80;
const MAX_REQUEST: u64 = 64 * 1024;
const IO_TIMEOUT: Duration = Duration::from_secs(5);
const REPLY_TIMEOUT: Duration = Duration::from_secs(30);

/// Root, or a member of the admin group, may talk to the daemon.
pub fn peer_allowed(uid: u32, groups: &[u32]) -> bool {
    uid == 0 || groups.contains(&ADMIN_GID)
}

/// All group ids of `uid` (primary + supplementary), or None on failure.
fn groups_of(uid: u32) -> Option<Vec<u32>> {
    // SAFETY: getpwuid returns a pointer to static storage or null; we read
    // the name and gid immediately, before any other libc call.
    let (name, gid) = unsafe {
        let pw = libc::getpwuid(uid);
        if pw.is_null() {
            return None;
        }
        (CStr::from_ptr((*pw).pw_name).to_owned(), (*pw).pw_gid)
    };
    let mut cap: libc::c_int = 32;
    loop {
        let mut buf = vec![0 as libc::c_int; cap as usize];
        let mut n = cap;
        // SAFETY: buf holds `n` ints; name is a valid NUL-terminated string.
        let r = unsafe {
            libc::getgrouplist(name.as_ptr(), gid as libc::c_int, buf.as_mut_ptr(), &mut n)
        };
        if r >= 0 {
            buf.truncate(n as usize);
            return Some(buf.into_iter().map(|g| g as u32).collect());
        }
        if n <= cap || cap > 4096 {
            return None;
        }
        cap = n;
    }
}

fn peer_ok(stream: &UnixStream) -> bool {
    let (mut uid, mut gid) = (0 as libc::uid_t, 0 as libc::gid_t);
    // SAFETY: valid fd and out-pointers.
    if unsafe { libc::getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) } != 0 {
        return false;
    }
    if uid == 0 {
        return true;
    }
    groups_of(uid).is_some_and(|g| peer_allowed(uid, &g))
}

/// Removes a stale socket, binds, chmod 0660, chown root:admin. Any failure
/// is an error (never serve with looser permissions).
pub fn bind(path: &Path) -> std::io::Result<UnixListener> {
    let _ = std::fs::remove_file(path);
    let l = UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o660))?;
    let c = std::ffi::CString::new(path.as_os_str().as_encoded_bytes())
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e))?;
    // SAFETY: c is a valid NUL-terminated path.
    if unsafe { libc::chown(c.as_ptr(), 0, ADMIN_GID) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(l)
}

fn err(message: impl Into<String>) -> Response {
    Response::Error {
        message: message.into(),
    }
}

/// Reads one newline-terminated line of at most `MAX_REQUEST` bytes.
pub fn read_request(r: impl Read) -> Result<Request, String> {
    let mut line = String::new();
    BufReader::new(r.take(MAX_REQUEST + 1))
        .read_line(&mut line)
        .map_err(|e| format!("read: {e}"))?;
    if line.len() as u64 > MAX_REQUEST {
        return Err("request too large".into());
    }
    serde_json::from_str(line.trim()).map_err(|e| format!("bad request: {e}"))
}

fn serve_conn(mut s: UnixStream, tx: Sender<Event>) {
    let _ = s.set_read_timeout(Some(IO_TIMEOUT));
    let _ = s.set_write_timeout(Some(IO_TIMEOUT));
    let resp = if !peer_ok(&s) {
        err("permission denied")
    } else {
        match read_request(&s) {
            Err(m) => err(m),
            Ok(req) => {
                let (rtx, rrx) = channel();
                if tx.send(Event::Request(req, rtx)).is_err() {
                    err("daemon shutting down")
                } else {
                    rrx.recv_timeout(REPLY_TIMEOUT)
                        .unwrap_or_else(|_| err("timed out"))
                }
            }
        }
    };
    if let Ok(mut json) = serde_json::to_string(&resp) {
        json.push('\n');
        let _ = s.write_all(json.as_bytes());
    }
}

/// Accept loop; each connection gets its own short-lived thread.
pub fn spawn_server(listener: UnixListener, tx: Sender<Event>) {
    thread::spawn(move || {
        for conn in listener.incoming() {
            match conn {
                Ok(s) => {
                    let tx = tx.clone();
                    thread::spawn(move || serve_conn(s, tx));
                }
                Err(e) => eprintln!("exitguardd: accept: {e}"),
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peer_membership() {
        assert!(peer_allowed(0, &[]));
        assert!(peer_allowed(501, &[20, 80, 12]));
        assert!(!peer_allowed(501, &[20, 12]));
        assert!(!peer_allowed(501, &[]));
    }

    #[test]
    fn reads_one_json_line() {
        let r = read_request(&b"{\"type\":\"status\"}\n"[..]).unwrap();
        assert_eq!(r, Request::Status);
        assert!(read_request(&b"garbage\n"[..]).is_err());
    }

    #[test]
    fn oversized_request_rejected() {
        let big = vec![b'a'; MAX_REQUEST as usize + 10];
        assert_eq!(read_request(&big[..]).unwrap_err(), "request too large");
    }

    #[test]
    fn own_groups_resolve() {
        let uid = unsafe { libc::getuid() };
        assert!(groups_of(uid).is_some_and(|g| !g.is_empty()));
    }
}
