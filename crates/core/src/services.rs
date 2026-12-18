use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct Service {
    pub id: &'static str,
    pub name: &'static str,
    pub hosts: &'static [&'static str],
    /// Pre-resolved IPs (one-time snapshot) used until live DNS refresh.
    pub seeds: &'static [&'static str],
    pub note: Option<&'static str>,
}

static PRESETS: &[Service] = &[
    Service {
        id: "chatgpt",
        name: "ChatGPT",
        hosts: &[
            "chatgpt.com",
            "chat.openai.com",
            "openai.com",
            "api.openai.com",
            "auth.openai.com",
            "cdn.oaistatic.com",
            "oaistatic.com",
            "oaiusercontent.com",
            "files.oaiusercontent.com",
            "ab.chatgpt.com",
            "ios.chat.openai.com",
        ],
        seeds: &[
            "104.18.32.47",
            "104.18.33.45",
            "104.18.37.228",
            "104.18.39.85",
            "104.18.41.158",
            "104.18.41.241",
            "104.18.43.204",
            "162.159.140.245",
            "172.64.144.52",
            "172.64.146.15",
            "172.64.146.98",
            "172.64.148.171",
            "172.64.150.28",
            "172.64.154.211",
            "172.64.155.209",
            "172.66.0.243",
            "2606:4700:7::f3",
            "2606:4700:4400::6812:29f1",
            "2606:4700:4402::6812:25e4",
            "2606:4700:4408::ac40:9bd1",
            "2606:4700:4409::ac40:961c",
            "2606:4700:440b::ac40:9034",
            "2a06:98c1:58::f3",
            "2a06:98c1:3100::6812:2755",
            "2a06:98c1:3101::6812:202f",
            "2a06:98c1:3103::ac40:94ab",
            "2a06:98c1:3108::6812:299e",
            "2a06:98c1:310b::ac40:9262",
            "2a06:98c1:310c::ac40:920f",
            "2a06:98c1:310d::6812:2bcc",
        ],
        note: None,
    },
    Service {
        id: "claude",
        name: "Claude",
        hosts: &[
            "claude.ai",
            "anthropic.com",
            "api.anthropic.com",
            "statsig.anthropic.com",
        ],
        seeds: &["160.79.104.10", "2607:6bc0::10"],
        note: None,
    },
    Service {
        id: "gemini",
        name: "Gemini",
        hosts: &[
            "gemini.google.com",
            "generativelanguage.googleapis.com",
            "aistudio.google.com",
        ],
        seeds: &[],
        note: Some("Shares IPs with other Google services"),
    },
    Service {
        id: "copilot",
        name: "Copilot",
        hosts: &[
            "copilot.microsoft.com",
            "api.githubcopilot.com",
            "githubcopilot.com",
        ],
        seeds: &[],
        note: None,
    },
    Service {
        id: "spotify",
        name: "Spotify",
        hosts: &[
            "spotify.com",
            "www.spotify.com",
            "open.spotify.com",
            "accounts.spotify.com",
            "api.spotify.com",
            "apresolve.spotify.com",
            "spclient.wg.spotify.com",
            "dealer.spotify.com",
            "open.spotifycdn.com",
            "i.scdn.co",
            "audio-fa.scdn.co",
            "audio-ak-spotify-com.akamaized.net",
            "audio4-ak-spotify-com.akamaized.net",
        ],
        seeds: &[],
        note: Some("Shares CDN IPs with other sites"),
    },
    Service {
        id: "grok",
        name: "Grok",
        hosts: &["grok.com", "x.ai", "api.x.ai"],
        seeds: &[],
        note: None,
    },
    Service {
        id: "figma",
        name: "Figma",
        hosts: &[
            "figma.com",
            "www.figma.com",
            "api.figma.com",
            "static.figma.com",
            "embed.figma.com",
            "events.figma.com",
            "mcp.figma.com",
            "s3-alpha.figma.com",
            "s3-alpha-sig.figma.com",
            "s3-figma-hubfile-images-production.figma.com",
        ],
        seeds: &[],
        note: Some("Shares CDN IPs with other sites"),
    },
];

pub fn presets() -> &'static [Service] {
    PRESETS
}

pub fn preset(id: &str) -> Option<&'static Service> {
    PRESETS.iter().find(|s| s.id == id)
}

/// Services left off by default (Gemini can also block other Google
/// services, Spotify and Figma other sites on their CDNs). Mirrors `OFF_BY_DEFAULT` in
/// the app's onboarding.
const OFF_BY_DEFAULT: &[&str] = &["gemini", "spotify", "grok", "figma"];

/// The services onboarding selects by default.
pub fn default_services() -> Vec<String> {
    PRESETS
        .iter()
        .filter(|s| !OFF_BY_DEFAULT.contains(&s.id))
        .map(|s| s.id.to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_ids() {
        let ids: Vec<_> = presets().iter().map(|s| s.id).collect();
        assert_eq!(
            ids,
            ["chatgpt", "claude", "gemini", "copilot", "spotify", "grok", "figma"]
        );
    }
    #[test]
    fn chatgpt_hosts_from_spec() {
        let s = preset("chatgpt").unwrap();
        for h in [
            "chatgpt.com",
            "chat.openai.com",
            "openai.com",
            "api.openai.com",
            "auth.openai.com",
            "cdn.oaistatic.com",
            "oaistatic.com",
            "oaiusercontent.com",
            "files.oaiusercontent.com",
            "ab.chatgpt.com",
            "ios.chat.openai.com",
        ] {
            assert!(s.hosts.contains(&h), "{h}");
        }
    }
    #[test]
    fn default_services_match_onboarding() {
        assert_eq!(default_services(), ["chatgpt", "claude", "copilot"]);
    }
    #[test]
    fn gemini_has_shared_ip_note() {
        assert!(preset("gemini").unwrap().note.is_some());
    }
    #[test]
    fn every_seed_parses() {
        for s in presets() {
            for seed in s.seeds {
                assert!(
                    seed.parse::<ipnet::IpNet>().is_ok()
                        || seed.parse::<std::net::IpAddr>().is_ok(),
                    "{seed}"
                );
            }
        }
    }
}
