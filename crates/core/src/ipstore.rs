use crate::services::presets;
use ipnet::IpNet;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;

const MAX_AGE: u64 = 2_592_000;
/// last_seen marker for entries that are never pruned (seeds, literal custom nets).
const PINNED: u64 = u64::MAX;
const CUSTOM: &str = "custom";

#[derive(Serialize, Deserialize, Default, Debug, PartialEq)]
pub struct IpStore {
    entries: BTreeMap<String, BTreeMap<IpNet, u64>>,
}

fn host(ip: IpAddr) -> IpNet {
    IpNet::from(ip)
}

impl IpStore {
    pub fn insert(&mut self, service: &str, ip: IpAddr, now: u64) -> bool {
        let slot = self
            .entries
            .entry(service.to_string())
            .or_default()
            .entry(host(ip));
        match slot {
            std::collections::btree_map::Entry::Vacant(v) => {
                v.insert(now);
                true
            }
            std::collections::btree_map::Entry::Occupied(mut o) => {
                if *o.get() != PINNED {
                    o.insert(now);
                }
                false
            }
        }
    }

    pub fn prune(&mut self, now: u64) {
        for (svc, nets) in self.entries.iter_mut() {
            if svc == CUSTOM {
                continue;
            }
            nets.retain(|_, seen| *seen == PINNED || now.saturating_sub(*seen) <= MAX_AGE);
        }
        self.entries.retain(|_, nets| !nets.is_empty());
    }

    pub fn seed(&mut self, _now: u64) {
        for svc in presets() {
            let nets = self.entries.entry(svc.id.to_string()).or_default();
            for s in svc.seeds {
                let net = match s.parse::<IpNet>() {
                    Ok(n) => n.trunc(),
                    Err(_) => match s.parse::<IpAddr>() {
                        Ok(ip) => host(ip),
                        Err(_) => continue,
                    },
                };
                nets.insert(net, PINNED);
            }
        }
    }

    pub fn set_custom(&mut self, nets: Vec<IpNet>) {
        let custom = self.entries.entry(CUSTOM.to_string()).or_default();
        custom.retain(|_, seen| *seen != PINNED);
        for n in nets {
            custom.insert(n.trunc(), PINNED);
        }
    }

    pub fn tables(&self, services: &[String]) -> (Vec<String>, Vec<String>) {
        let mut v4 = BTreeSet::new();
        let mut v6 = BTreeSet::new();
        for (svc, nets) in &self.entries {
            if svc != CUSTOM && !services.iter().any(|s| s == svc) {
                continue;
            }
            for n in nets.keys() {
                match n {
                    IpNet::V4(_) => v4.insert(*n),
                    IpNet::V6(_) => v6.insert(*n),
                };
            }
        }
        (
            v4.iter().map(|n| n.to_string()).collect(),
            v6.iter().map(|n| n.to_string()).collect(),
        )
    }

    pub fn counts(&self) -> BTreeMap<String, usize> {
        self.entries
            .iter()
            .map(|(k, v)| (k.clone(), v.len()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insert_and_tables_filter_by_service() {
        let mut s = IpStore::default();
        s.insert("chatgpt", "104.18.32.47".parse().unwrap(), 100);
        s.insert("claude", "160.79.104.10".parse().unwrap(), 100);
        s.insert("chatgpt", "2606:4700::6812:202f".parse().unwrap(), 100);
        let (v4, v6) = s.tables(&["chatgpt".into()]);
        assert_eq!(v4, vec!["104.18.32.47/32"]);
        assert_eq!(v6, vec!["2606:4700::6812:202f/128"]);
    }

    #[test]
    fn insert_reports_new() {
        let mut s = IpStore::default();
        let ip: IpAddr = "1.2.3.4".parse().unwrap();
        assert!(s.insert("claude", ip, 10));
        assert!(!s.insert("claude", ip, 20));
        let net: IpNet = "1.2.3.4/32".parse().unwrap();
        assert_eq!(s.entries["claude"][&net], 20);
    }

    #[test]
    fn prune_30_days() {
        let mut s = IpStore::default();
        s.insert("claude", "1.2.3.4".parse().unwrap(), 0);
        s.insert("claude", "1.2.3.5".parse().unwrap(), 10);
        s.prune(2_592_001);
        let (v4, _) = s.tables(&["claude".into()]);
        assert_eq!(v4, vec!["1.2.3.5/32"]);
        s.prune(2_592_011);
        assert!(s.tables(&["claude".into()]).0.is_empty());
    }

    #[test]
    fn custom_always_included() {
        let mut s = IpStore::default();
        s.set_custom(vec!["10.0.0.0/8".parse().unwrap()]);
        let (v4, v6) = s.tables(&[]);
        assert_eq!(v4, vec!["10.0.0.0/8"]);
        assert!(v6.is_empty());
    }

    #[test]
    fn custom_never_pruned_and_set_custom_replaces_literals() {
        let mut s = IpStore::default();
        s.set_custom(vec!["10.0.0.0/8".parse().unwrap()]);
        s.insert("custom", "9.9.9.9".parse().unwrap(), 0);
        s.prune(10_000_000);
        assert_eq!(s.tables(&[]).0, vec!["9.9.9.9/32", "10.0.0.0/8"]);
        s.set_custom(vec!["172.16.0.0/12".parse().unwrap()]);
        assert_eq!(s.tables(&[]).0, vec!["9.9.9.9/32", "172.16.0.0/12"]);
    }

    #[test]
    fn seeds_included_and_never_pruned() {
        let mut s = IpStore::default();
        s.seed(0);
        let p = presets();
        let total: usize = p.iter().map(|x| x.seeds.len()).sum();
        assert!(total > 0);
        s.prune(u64::MAX - 1);
        let counts = s.counts();
        for svc in p {
            if !svc.seeds.is_empty() {
                assert!(counts.get(svc.id).copied().unwrap_or(0) > 0, "{}", svc.id);
                let ids = vec![svc.id.to_string()];
                let (v4, v6) = s.tables(&ids);
                assert!(!v4.is_empty() || !v6.is_empty());
            }
        }
        // inserting an already-seeded host is not new and does not unpin it
        let first = p.iter().find(|x| !x.seeds.is_empty()).unwrap();
        if let Ok(ip) = first.seeds[0].parse::<IpAddr>() {
            assert!(!s.insert(first.id, ip, 5));
            s.prune(10_000_000);
            assert!(s.counts()[first.id] > 0);
        }
    }

    #[test]
    fn cidr_dedupe() {
        let mut s = IpStore::default();
        s.set_custom(vec![
            "10.1.2.3/8".parse().unwrap(),
            "10.0.0.0/8".parse().unwrap(),
        ]);
        assert_eq!(s.tables(&[]).0, vec!["10.0.0.0/8"]);
        assert_eq!(s.counts()["custom"], 1);
    }

    #[test]
    fn json_roundtrip() {
        let mut s = IpStore::default();
        s.seed(1);
        s.insert("claude", "1.2.3.4".parse().unwrap(), 50);
        s.insert("claude", "2606:4700::1".parse().unwrap(), 50);
        s.set_custom(vec!["10.0.0.0/8".parse().unwrap()]);
        let j = serde_json::to_string(&s).unwrap();
        let back: IpStore = serde_json::from_str(&j).unwrap();
        assert_eq!(s, back);
    }
}
