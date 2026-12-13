use crate::config::Config;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request {
    Status,
    SetEnabled { enabled: bool },
    SetServices { ids: Vec<String> },
    SetCustom { lines: String },
    SetCountries { codes: Vec<String> },
    Uninstall,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Response {
    // Boxed: Status is much larger than the other variants.
    Status(Box<Status>),
    Ok,
    Error { message: String },
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Status {
    pub version: String,
    /// "disabled" | "blocked" | "allowed"
    pub state: String,
    pub reason: Option<String>,
    pub ifname: Option<String>,
    pub exit_ip: Option<String>,
    pub loc: Option<String>,
    pub last_check_unix: Option<u64>,
    pub last_error: Option<String>,
    pub ip_counts: BTreeMap<String, usize>,
    pub config: Config,
    pub custom_errors: Vec<(usize, String)>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_json_shape() {
        let r: Request =
            serde_json::from_str(r#"{"type":"set_countries","codes":["GB"]}"#).unwrap();
        assert_eq!(
            r,
            Request::SetCountries {
                codes: vec!["GB".into()]
            }
        );
    }
}
