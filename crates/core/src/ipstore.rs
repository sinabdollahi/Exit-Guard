use crate::services::presets;
use ipnet::IpNet;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;

const MAX_AGE: u64 = 2_592_000;
/// last_seen marker for entries that are never pruned (seeds, literal custom nets).
const PINNED: u64 = u64::MAX;
/// Bucket of the custom list's literal IPs and CIDRs (all pinned).
const CUSTOM: &str = "custom";
/// Prefix of the per-host buckets of resolved custom hostnames.
const CUSTOM_HOST: &str = "custom:";

/// Store bucket for the IPs resolved for a custom hostname.
pub fn custom_host_key(host: &str) -> String {
    format!("{CUSTOM_HOST}{host}")
}

/// Custom buckets are always in the tables; preset buckets only when selected.
fn is_custom(bucket: &str) -> bool {
    bucket == CUSTOM || bucket.starts_with(CUSTOM_HOST)
}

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
        for nets in self.entries.values_mut() {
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

    /// Replaces the custom literals with `nets` and drops the resolved IPs
    /// of custom hostnames no longer in `hosts`.
    pub fn set_custom(&mut self, nets: Vec<IpNet>, hosts: &[String]) {
        let keep: BTreeSet<String> = hosts.iter().map(|h| custom_host_key(h)).collect();
        self.entries
            .retain(|k, _| !k.starts_with(CUSTOM_HOST) || keep.contains(k));
        let custom: BTreeMap<IpNet, u64> = nets.into_iter().map(|n| (n.trunc(), PINNED)).collect();
        if custom.is_empty() {
            self.entries.remove(CUSTOM);
        } else {
            self.entries.insert(CUSTOM.to_string(), custom);
        }
    }

    pub fn tables(&self, services: &[String]) -> (Vec<String>, Vec<String>) {
        let mut v4 = BTreeSet::new();
        let mut v6 = BTreeSet::new();
        for (svc, nets) in &self.entries {
            if !is_custom(svc) && !services.iter().any(|s| s == svc) {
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

    /// Entries per bucket; all custom buckets are summed under "custom".
    pub fn counts(&self) -> BTreeMap<String, usize> {
        let mut out = BTreeMap::new();
        for (k, v) in &self.entries {
            let key = if is_custom(k) { CUSTOM } else { k.as_str() };
            *out.entry(key.to_string()).or_default() += v.len();
        }
        out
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

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn custom_always_included() {
        let mut s = IpStore::default();
        s.set_custom(vec!["10.0.0.0/8".parse().unwrap()], &[]);
        let (v4, v6) = s.tables(&[]);
        assert_eq!(v4, vec!["10.0.0.0/8"]);
        assert!(v6.is_empty());
    }

    #[test]
    fn set_custom_replaces_literals_and_keeps_listed_hosts() {
        let mut s = IpStore::default();
        let hosts = vec!["a.example".to_string()];
        s.set_custom(vec!["10.0.0.0/8".parse().unwrap()], &hosts);
        s.insert(&custom_host_key("a.example"), ip("192.0.2.1"), 0);
        assert_eq!(s.tables(&[]).0, vec!["10.0.0.0/8", "192.0.2.1/32"]);
        s.set_custom(vec!["172.16.0.0/12".parse().unwrap()], &hosts);
        assert_eq!(s.tables(&[]).0, vec!["172.16.0.0/12", "192.0.2.1/32"]);
        assert_eq!(s.counts()["custom"], 2);
    }

    #[test]
    fn removing_custom_host_drops_only_its_ips() {
        let mut s = IpStore::default();
        let both = vec!["a.example".to_string(), "b.example".to_string()];
        s.set_custom(vec![], &both);
        s.insert(&custom_host_key("a.example"), ip("192.0.2.1"), 0);
        s.insert(&custom_host_key("b.example"), ip("198.51.100.1"), 0);
        s.insert(&custom_host_key("b.example"), ip("2001:db8::b"), 0);
        s.set_custom(vec![], &["b.example".to_string()]);
        assert_eq!(
            s.tables(&[]),
            (
                vec!["198.51.100.1/32".into()],
                vec!["2001:db8::b/128".into()]
            )
        );
        s.set_custom(vec![], &[]);
        assert_eq!(s.tables(&[]), (vec![], vec![]));
    }

    #[test]
    fn legacy_resolved_custom_ips_are_dropped() {
        // Before per-host buckets, resolved custom IPs went into "custom"
        // unpinned and were never removed.
        let mut s = IpStore::default();
        s.insert("custom", ip("192.0.2.9"), 5);
        s.set_custom(vec!["10.0.0.0/8".parse().unwrap()], &[]);
        assert_eq!(s.tables(&[]).0, vec!["10.0.0.0/8"]);
    }

    #[test]
    fn custom_host_ips_age_out_but_literals_do_not() {
        let mut s = IpStore::default();
        s.set_custom(vec!["10.0.0.0/8".parse().unwrap()], &["a.example".into()]);
        s.insert(&custom_host_key("a.example"), ip("192.0.2.1"), 0);
        s.prune(10_000_000);
        assert_eq!(s.tables(&[]).0, vec!["10.0.0.0/8"]);
    }

    #[test]
    fn deselected_service_keeps_its_ips_but_leaves_the_tables() {
        let mut s = IpStore::default();
        s.insert("claude", ip("192.0.2.7"), 1);
        assert_eq!(s.tables(&["claude".into()]).0, vec!["192.0.2.7/32"]);
        assert!(s.tables(&[]).0.is_empty());
        assert_eq!(s.counts()["claude"], 1);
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
        s.set_custom(
            vec!["10.1.2.3/8".parse().unwrap(), "10.0.0.0/8".parse().unwrap()],
            &[],
        );
        assert_eq!(s.tables(&[]).0, vec!["10.0.0.0/8"]);
        assert_eq!(s.counts()["custom"], 1);
    }

    #[test]
    fn json_roundtrip() {
        let mut s = IpStore::default();
        s.seed(1);
        s.insert("claude", "1.2.3.4".parse().unwrap(), 50);
        s.insert("claude", "2606:4700::1".parse().unwrap(), 50);
        s.set_custom(vec!["10.0.0.0/8".parse().unwrap()], &[]);
        let j = serde_json::to_string(&s).unwrap();
        let back: IpStore = serde_json::from_str(&j).unwrap();
        assert_eq!(s, back);
    }
}
