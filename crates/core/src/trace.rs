use std::net::IpAddr;

#[derive(Clone, Debug, PartialEq)]
pub struct Trace {
    pub ip: IpAddr,
    pub loc: String,
}

/// Parse a Cloudflare `/cdn-cgi/trace` body. Fails closed: both `ip` and a
/// two-letter uppercase `loc` must be present and valid.
pub fn parse_trace(body: &str) -> Result<Trace, String> {
    let mut ip = None;
    let mut loc = None;
    for line in body.lines() {
        if let Some(v) = line.strip_prefix("ip=") {
            ip = Some(
                v.trim()
                    .parse::<IpAddr>()
                    .map_err(|e| format!("bad ip: {e}"))?,
            );
        } else if let Some(v) = line.strip_prefix("loc=") {
            let v = v.trim();
            if v.len() != 2 || !v.bytes().all(|b| b.is_ascii_uppercase()) {
                return Err(format!("bad loc: {v:?}"));
            }
            loc = Some(v.to_string());
        }
    }
    match (ip, loc) {
        (Some(ip), Some(loc)) => Ok(Trace { ip, loc }),
        (None, _) => Err("missing ip".into()),
        (_, None) => Err("missing loc".into()),
    }
}

/// Cloudflare's unknown (`XX`) and Tor (`T1`) codes never match a country.
pub fn loc_allowed(loc: &str, allowed: &[String]) -> bool {
    loc != "XX" && loc != "T1" && allowed.iter().any(|a| a == loc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_real_body() {
        let t = parse_trace(include_str!("../tests/fixtures/trace_ok.txt")).unwrap();
        assert_eq!(t.ip, "203.0.113.7".parse::<IpAddr>().unwrap());
        assert_eq!(t.loc, "GB");
    }
    #[test]
    fn crlf_ok() {
        let t = parse_trace("fl=1\r\nip=203.0.113.7\r\nloc=GB\r\n").unwrap();
        assert_eq!(
            t,
            Trace {
                ip: "203.0.113.7".parse().unwrap(),
                loc: "GB".into()
            }
        );
    }
    #[test]
    fn bad_bodies_fail() {
        assert!(parse_trace("").is_err());
        assert!(parse_trace("ip=1.2.3.4\n").is_err());
        assert!(parse_trace("loc=GB\n").is_err());
        assert!(parse_trace(include_str!("../tests/fixtures/trace_portal.html")).is_err());
        assert!(parse_trace("ip=1.2.3.4\nloc=gbr\n").is_err());
        assert!(parse_trace("ip=1.2.3.4\nloc=gb\n").is_err());
        assert!(parse_trace("ip=notanip\nloc=GB\n").is_err());
    }
    #[test]
    fn loc_rules() {
        let a = vec!["GB".to_string()];
        assert!(loc_allowed("GB", &a));
        assert!(!loc_allowed("DE", &a));
        assert!(!loc_allowed("T1", &vec!["T1".into()]));
        assert!(!loc_allowed("XX", &vec!["XX".into()]));
        assert!(!loc_allowed("GB", &vec![]));
    }
}
