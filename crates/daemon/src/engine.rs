use crate::pf::Pf;
use exitguard_core::{
    main_ruleset, render, Config, CustomEntry, Effects, Guard, Input, IpStore, Machine, RuleSet,
    Status,
};
use ipnet::IpNet;
use std::time::{SystemTime, UNIX_EPOCH};

pub struct Engine<P: Pf> {
    pub machine: Machine,
    pub store: IpStore,
    pub config: Config,
    pub last_check_unix: Option<u64>,
    pub last_error: Option<String>,
    pf: P,
    pf_conf: String,
    current: RuleSet,
}

fn log_err(what: &str, r: Result<(), String>) {
    if let Err(e) = r {
        eprintln!("exitguardd: {what}: {e}");
    }
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl<P: Pf> Engine<P> {
    /// Loads main ruleset, startup rules and tables, in that order. Does not
    /// call `enable()`; the caller does. `pf_conf` is the on-disk pf.conf text.
    pub fn start(
        pf: P,
        config: Config,
        mut store: IpStore,
        now: u64,
        pf_conf: &str,
    ) -> Result<Self, String> {
        store.prune(now);
        let machine = Machine::new(config.enabled, config.countries.clone());
        let rules = machine.startup_effects().rules.unwrap_or(RuleSet::Blocked);
        let mut e = Engine {
            machine,
            store,
            config,
            last_check_unix: None,
            last_error: None,
            pf,
            pf_conf: pf_conf.to_string(),
            current: rules,
        };
        e.pf.load_main(&main_ruleset(pf_conf))?;
        e.load_rules()?;
        Ok(e)
    }

    pub fn pf(&self) -> &P {
        &self.pf
    }

    pub fn pf_mut(&mut self) -> &mut P {
        &mut self.pf
    }

    fn tables(&self) -> (Vec<String>, Vec<String>) {
        self.store.tables(&self.config.services)
    }

    fn push_tables(&mut self) -> Result<(), String> {
        let (v4, v6) = self.tables();
        let a = self.pf.replace_table("eg_v4", &v4);
        let b = self.pf.replace_table("eg_v6", &v6);
        a.and(b)
    }

    /// Loads the current anchor rules, then re-pushes both tables (an anchor
    /// reload may reset them).
    fn load_rules(&mut self) -> Result<(), String> {
        let r = self.pf.load_anchor(&render(&self.current));
        let t = self.push_tables();
        r.and(t)
    }

    fn kill_all(&mut self) {
        let (v4, v6) = self.tables();
        for a in v4.iter().chain(v6.iter()) {
            log_err("kill states", self.pf.kill_states_to(a));
        }
    }

    pub fn input(&mut self, i: Input) -> Effects {
        match &i {
            Input::SetEnabled(on) => self.config.enabled = *on,
            Input::Countries(c) => self.config.countries = c.clone(),
            Input::CheckOk { .. } => {
                self.last_check_unix = Some(unix_now());
                self.last_error = None;
            }
            Input::CheckFailed { error, .. } => {
                self.last_check_unix = Some(unix_now());
                self.last_error = Some(error.clone());
            }
            Input::Tunnel(_) => {}
        }
        let fx = self.machine.step(i);
        // Rules and tables first, kills after, so killed flows cannot reconnect.
        if let Some(rules) = &fx.rules {
            self.current = rules.clone();
            log_err("load rules", self.load_rules());
        }
        if fx.kill_states {
            self.kill_all();
        }
        fx
    }

    pub fn ips_changed(&mut self) {
        log_err("push tables", self.push_tables());
    }

    pub fn set_services(&mut self, ids: Vec<String>) {
        self.config.services = ids;
        self.ips_changed();
    }

    pub fn set_custom(&mut self, entries: Vec<CustomEntry>) {
        let nets: Vec<IpNet> = entries
            .iter()
            .filter_map(|e| match e {
                CustomEntry::Ip(ip) => Some(IpNet::from(*ip)),
                CustomEntry::Net(n) => Some(*n),
                CustomEntry::Host(_) => None,
            })
            .collect();
        self.store.set_custom(nets);
        self.config.custom = entries;
        self.ips_changed();
    }

    pub fn status(&self) -> Status {
        let (state, reason, ifname, exit_ip, loc) = match self.machine.guard() {
            Guard::Disabled => ("disabled", None, None, None, None),
            Guard::Blocked { reason } => ("blocked", Some(reason.clone()), None, None, None),
            Guard::Allowed { tunnel, ip, loc } => (
                "allowed",
                None,
                Some(tunnel.ifname.clone()),
                Some(ip.to_string()),
                Some(loc.clone()),
            ),
        };
        Status {
            version: env!("CARGO_PKG_VERSION").to_string(),
            state: state.to_string(),
            reason,
            ifname,
            exit_ip,
            loc,
            last_check_unix: self.last_check_unix,
            last_error: self.last_error.clone(),
            ip_counts: self.store.counts(),
            config: self.config.clone(),
            custom_errors: vec![],
        }
    }

    /// Watchdog: re-applies main ruleset, anchor and tables if the anchor
    /// reference vanished. Returns true if it re-applied.
    pub fn ensure_anchor(&mut self) -> bool {
        if matches!(self.pf.anchor_referenced(), Ok(true)) {
            return false;
        }
        log_err(
            "reload main",
            self.pf.load_main(&main_ruleset(&self.pf_conf)),
        );
        log_err("reload anchor", self.load_rules());
        true
    }

    /// Empties the anchor, restores the original main ruleset and releases
    /// the pf enable token if given.
    pub fn uninstall(&mut self, token: Option<&str>) {
        self.current = RuleSet::Empty;
        log_err(
            "empty anchor",
            self.pf.load_anchor(&render(&RuleSet::Empty)),
        );
        log_err("flush v4", self.pf.replace_table("eg_v4", &[]));
        log_err("flush v6", self.pf.replace_table("eg_v6", &[]));
        log_err("restore main", self.pf.load_main(&self.pf_conf));
        if let Some(t) = token {
            log_err("release", self.pf.release(t));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pf::FakePf;
    use exitguard_core::{Trace, Tunnel, TunnelDetect};

    const IP: &str = "104.18.32.47";

    fn cfg(enabled: bool) -> Config {
        Config {
            enabled,
            services: vec!["chatgpt".into()],
            countries: vec!["GB".into()],
            ..Default::default()
        }
    }

    fn store() -> IpStore {
        let mut s = IpStore::default();
        s.insert("chatgpt", IP.parse().unwrap(), 1);
        s
    }

    fn tunnel() -> Tunnel {
        Tunnel {
            ifname: "utun5".into(),
            local_ip: "10.0.0.2".parse().unwrap(),
            server_ip: None,
        }
    }

    fn allowed_engine() -> Engine<FakePf> {
        let mut e = Engine::start(FakePf::default(), cfg(true), store(), 1, "").unwrap();
        e.input(Input::Tunnel(TunnelDetect::Full(tunnel())));
        e.input(Input::CheckOk {
            tunnel: tunnel(),
            trace: Trace {
                ip: "203.0.113.9".parse().unwrap(),
                loc: "GB".into(),
            },
        });
        e
    }

    #[test]
    fn startup_order_tables_then_blocked_rules_before_anything_else() {
        let e = Engine::start(FakePf::default(), cfg(true), store(), 1, "").unwrap();
        assert_eq!(
            &e.pf().calls[..4],
            [
                "load_main",
                "load_anchor:blocked",
                "table:eg_v4:104.18.32.47/32",
                "table:eg_v6:"
            ]
        );
        assert_eq!(e.pf().calls.len(), 4); // no enable/release/kill
    }

    #[test]
    fn block_rules_load_before_kills() {
        let mut e = allowed_engine();
        assert_eq!(e.status().state, "allowed");
        e.pf_mut().calls.clear();
        e.input(Input::Tunnel(TunnelDetect::None));
        assert_eq!(
            e.pf().calls,
            [
                "load_anchor:blocked",
                "table:eg_v4:104.18.32.47/32",
                "table:eg_v6:",
                "kill:104.18.32.47/32"
            ]
        );
    }

    #[test]
    fn disabled_start_loads_empty_anchor() {
        let e = Engine::start(FakePf::default(), cfg(false), store(), 1, "").unwrap();
        assert_eq!(e.pf().calls[1], "load_anchor:empty");
        assert_eq!(e.status().state, "disabled");
    }

    #[test]
    fn deselecting_service_shrinks_table() {
        let mut e = Engine::start(FakePf::default(), cfg(true), store(), 1, "").unwrap();
        e.pf_mut().calls.clear();
        e.set_services(vec![]);
        assert_eq!(e.pf().calls, ["table:eg_v4:", "table:eg_v6:"]);
    }

    #[test]
    fn anchor_watchdog_reapplies() {
        let mut e = allowed_engine();
        e.pf_mut().referenced = true;
        e.pf_mut().calls.clear();
        assert!(!e.ensure_anchor());
        assert!(e.pf().calls.is_empty());
        e.pf_mut().referenced = false;
        assert!(e.ensure_anchor());
        assert_eq!(
            e.pf().calls,
            [
                "load_main",
                "load_anchor:allowed",
                "table:eg_v4:104.18.32.47/32",
                "table:eg_v6:"
            ]
        );
    }

    #[test]
    fn status_reflects_guard() {
        let e = allowed_engine();
        let s = e.status();
        assert_eq!(s.state, "allowed");
        assert_eq!(s.ifname.as_deref(), Some("utun5"));
        assert_eq!(s.loc.as_deref(), Some("GB"));
        assert_eq!(s.exit_ip.as_deref(), Some("203.0.113.9"));
        assert_eq!(s.version, env!("CARGO_PKG_VERSION"));
    }

    #[test]
    fn custom_ip_net_go_to_tables_hosts_stay_in_config() {
        let mut e = Engine::start(FakePf::default(), cfg(true), IpStore::default(), 1, "").unwrap();
        e.pf_mut().calls.clear();
        let entries = vec![
            CustomEntry::Ip("1.2.3.4".parse().unwrap()),
            CustomEntry::Net("10.0.0.0/8".parse().unwrap()),
            CustomEntry::Host("example.com".into()),
        ];
        e.set_custom(entries.clone());
        assert_eq!(e.config.custom, entries);
        assert_eq!(
            e.pf().calls,
            ["table:eg_v4:1.2.3.4/32,10.0.0.0/8", "table:eg_v6:"]
        );
    }

    #[test]
    fn uninstall_empties_and_releases() {
        let mut e = allowed_engine();
        e.pf_mut().calls.clear();
        e.uninstall(Some("77"));
        assert_eq!(
            e.pf().calls,
            [
                "load_anchor:empty",
                "table:eg_v4:",
                "table:eg_v6:",
                "load_main",
                "release:77"
            ]
        );
    }
}
