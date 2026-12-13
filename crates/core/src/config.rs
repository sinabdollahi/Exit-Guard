use ipnet::IpNet;
use serde::{Deserialize, Serialize};
use std::net::IpAddr;

/// Every field has a serde default, so a file from an older or newer
/// version still loads. A missing `enabled` reads as on (fail closed).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Config {
    #[serde(default = "enabled_default")]
    pub enabled: bool,
    #[serde(default)]
    pub services: Vec<String>,
    #[serde(default)]
    pub custom: Vec<CustomEntry>,
    #[serde(default)]
    pub countries: Vec<String>,
    #[serde(default = "check_interval_default")]
    pub check_interval_s: u64,
}

fn enabled_default() -> bool {
    true
}

fn check_interval_default() -> u64 {
    5
}

impl Config {
    /// Used when the saved config cannot be read: protection on, default
    /// services, no allowed countries, so every guarded service is blocked.
    pub fn fail_closed() -> Self {
        Config {
            enabled: true,
            services: crate::default_services(),
            ..Default::default()
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Config {
            enabled: false,
            services: vec![],
            custom: vec![],
            countries: vec![],
            check_interval_s: check_interval_default(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "kind", content = "value")]
pub enum CustomEntry {
    Host(String),
    Ip(IpAddr),
    Net(IpNet),
}

fn valid_host(s: &str) -> bool {
    s.contains('.')
        && s.split('.').all(|l| {
            !l.is_empty()
                && l.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        })
}

fn parse_line(s: &str) -> Result<CustomEntry, String> {
    if let Ok(ip) = s.parse::<IpAddr>() {
        return Ok(CustomEntry::Ip(ip));
    }
    if s.contains('/') {
        return s
            .parse::<IpNet>()
            .map(CustomEntry::Net)
            .map_err(|_| format!("invalid CIDR or hostname: {s}"));
    }
    if s.chars().all(|c| c.is_ascii_digit() || c == '.') {
        return Err(format!("invalid IP address: {s}"));
    }
    let host = s.to_ascii_lowercase();
    if valid_host(&host) {
        Ok(CustomEntry::Host(host))
    } else {
        Err(format!("invalid hostname: {s}"))
    }
}

/// Parse one entry per line. Blank lines and `#` comments are skipped.
/// Errors carry 1-based line numbers.
pub fn parse_custom_list(text: &str) -> (Vec<CustomEntry>, Vec<(usize, String)>) {
    let (mut ok, mut errs) = (vec![], vec![]);
    for (i, line) in text.lines().enumerate() {
        let s = line.trim();
        if s.is_empty() || s.starts_with('#') {
            continue;
        }
        match parse_line(s) {
            Ok(e) => ok.push(e),
            Err(m) => errs.push((i + 1, m)),
        }
    }
    (ok, errs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_parses_hosts_ips_cidrs() {
        let (ok, err) = parse_custom_list("chatgpt.com\n1.2.3.4\n10.0.0.0/8\n2606:4700::/32\n");
        assert!(err.is_empty());
        assert_eq!(
            ok,
            vec![
                CustomEntry::Host("chatgpt.com".into()),
                CustomEntry::Ip("1.2.3.4".parse().unwrap()),
                CustomEntry::Net("10.0.0.0/8".parse().unwrap()),
                CustomEntry::Net("2606:4700::/32".parse().unwrap())
            ]
        );
    }

    #[test]
    fn custom_rejects_bad_lines_with_line_numbers() {
        let (ok, err) = parse_custom_list(
            "# mine\n\n*.openai.com\nhttps://chatgpt.com/\n300.1.1.1\n Claude.AI \n",
        );
        assert_eq!(ok, vec![CustomEntry::Host("claude.ai".into())]);
        assert_eq!(err.iter().map(|e| e.0).collect::<Vec<_>>(), vec![3, 4, 5]);
    }

    #[test]
    fn missing_fields_default_and_unknown_fields_are_ignored() {
        let c: Config =
            serde_json::from_str(r#"{"services":["claude"],"future_field":1}"#).unwrap();
        assert!(c.enabled, "a missing enabled flag fails closed");
        assert_eq!(c.services, ["claude"]);
        assert!(c.custom.is_empty() && c.countries.is_empty());
        assert_eq!(c.check_interval_s, 5);
        let c: Config = serde_json::from_str(r#"{"enabled":false}"#).unwrap();
        assert!(!c.enabled);
    }

    #[test]
    fn fail_closed_config() {
        let c = Config::fail_closed();
        assert!(c.enabled);
        assert_eq!(c.services, crate::default_services());
        assert!(c.countries.is_empty() && c.custom.is_empty());
        assert_eq!(c.check_interval_s, 5);
    }

    #[test]
    fn config_default_roundtrip() {
        let c = Config::default();
        assert_eq!(c.check_interval_s, 5);
        assert_eq!(
            serde_json::from_str::<Config>(&serde_json::to_string(&c).unwrap()).unwrap(),
            c
        );
    }
}
