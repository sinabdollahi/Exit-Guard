use exitguard_core::{Request, Response};
use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(2);

pub const SOCKET_PATH: &str = "/var/run/exitguard.sock";

pub fn request(req: &Request) -> Result<Response, String> {
    request_at(SOCKET_PATH, req)
}

pub fn request_at(path: &str, req: &Request) -> Result<Response, String> {
    let mut stream = UnixStream::connect(path).map_err(|e| match e.kind() {
        ErrorKind::NotFound | ErrorKind::ConnectionRefused => "helper_not_running".to_string(),
        _ => format!("cannot connect to helper: {e}"),
    })?;
    // Unix-socket connect is local and immediate; bound the I/O instead.
    stream
        .set_read_timeout(Some(TIMEOUT))
        .map_err(|e| e.to_string())?;
    stream
        .set_write_timeout(Some(TIMEOUT))
        .map_err(|e| e.to_string())?;
    let mut line = serde_json::to_string(req).map_err(|e| e.to_string())?;
    line.push('\n');
    stream
        .write_all(line.as_bytes())
        .map_err(|e| format!("write to helper failed: {e}"))?;
    let mut reply = String::new();
    BufReader::new(stream)
        .read_line(&mut reply)
        .map_err(|e| format!("read from helper failed: {e}"))?;
    serde_json::from_str(reply.trim()).map_err(|e| format!("bad reply from helper: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_socket_is_helper_not_running() {
        assert_eq!(
            request_at("/tmp/definitely-missing.sock", &Request::Status).unwrap_err(),
            "helper_not_running"
        );
    }
}
