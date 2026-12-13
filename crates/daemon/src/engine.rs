use crate::pf::Pf;
use exitguard_core::{
    main_ruleset, render, Config, CustomEntry, Effects, Guard, Input, IpStore, Machine, RuleSet,
    Status,
};
use ipnet::IpNet;
const FW_ERR: &str = "Firewall update failed, retrying: ";
const PF_RESET: &str = "pf was reset by another program";
/// How long "pf was reset by another program" stays in status.
const RESET_SHOWN_S: u64 = 60;
/// Watchdog ticks per full check cycle (see `ensure_anchor`).
pub const WATCH_CYCLE: u64 = 6;

use std::time::{SystemTime, UNIX_EPOCH};

pub struct Engine<P: Pf> {
    pub machine: Machine,
    pub store: IpStore,
    pub config: Config,
    pub last_check_unix: Option<u64>,
    /// Pending pf failure (FW_ERR prefix); only a successful re-apply clears it.
    fw_error: Option<String>,
    /// When the watchdog last found pf reset by another program.
    reset_at: Option<u64>,
    /// Last country check error; cleared by a successful check.
    check_error: Option<String>,
    /// The saved config could not be read; cleared when the user saves.
    pub config_error: Option<String>,
    /// Line errors from the last custom-list update, shown in status.
    pub custom_errors: Vec<(usize, String)>,
    pf: P,
    pf_conf: String,
    current: RuleSet,
    /// pf may be out of sync with `current`/tables; the watchdog re-applies.
    dirty: bool,
    /// A state kill was skipped because rules failed to load.
    pending_kill: bool,
    /// Table contents last sent to pf (v4, v6), to find newly added entries.
    pushed: (Vec<String>, Vec<String>),
    /// Watchdog tick counter, selects the rotating check.
    tick: u64,
    /// pf token from a re-enable by the watchdog, for the daemon to persist.
    new_token: Option<String>,
}

fn log_err(what: &str, r: Result<(), String>) {
    if let Err(e) = r {
        eprintln!("exitguardd: {what}: {e}");
    }
}

/// The literal IPs and CIDRs of a custom list (hosts are resolved instead).
fn custom_nets(entries: &[CustomEntry]) -> Vec<IpNet> {
    entries
        .iter()
        .filter_map(|e| match e {
            CustomEntry::Ip(ip) => Some(IpNet::from(*ip)),
            CustomEntry::Net(n) => Some(*n),
            CustomEntry::Host(_) => None,
        })
        .collect()
}

/// The hostnames of a custom list.
pub fn custom_hosts(entries: &[CustomEntry]) -> Vec<String> {
    entries
        .iter()
        .filter_map(|e| match e {
            CustomEntry::Host(h) => Some(h.clone()),
            _ => None,
        })
        .collect()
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
        // ips.json may be lost or stale; config.json is the source of truth.
        store.set_custom(custom_nets(&config.custom), &custom_hosts(&config.custom));
        let machine = Machine::new(config.enabled, config.countries.clone());
        let rules = machine.startup_effects().rules.unwrap_or(RuleSet::Blocked);
        let mut e = Engine {
            machine,
            store,
            config,
            last_check_unix: None,
            fw_error: None,
            reset_at: None,
            check_error: None,
            config_error: None,
            custom_errors: vec![],
            pf,
            pf_conf: pf_conf.to_string(),
            current: rules,
            dirty: false,
            pending_kill: false,
            pushed: (vec![], vec![]),
            tick: 0,
            new_token: None,
        };
        e.pf.load_main(&main_ruleset(pf_conf))?;
        e.load_rules()?;
        Ok(e)
    }

    #[cfg(test)]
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
        self.pushed = (v4, v6);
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
        self.kill(v4.iter().chain(v6.iter()));
    }

    fn kill<'a>(&mut self, addrs: impl Iterator<Item = &'a String>) {
        for a in addrs {
            log_err("kill states", self.pf.kill_states_to(a));
        }
    }

    fn note(&mut self, what: &str, r: Result<(), String>) {
        if let Err(e) = r {
            eprintln!("exitguardd: {what}: {e}");
            self.dirty = true;
            self.fw_error = Some(format!("{FW_ERR}{e}"));
        }
    }

    pub fn input(&mut self, i: Input) -> Effects {
        match &i {
            Input::SetEnabled(on) => self.config.enabled = *on,
            Input::Countries(c) => self.config.countries = c.clone(),
            Input::CheckOk { .. } => {
                self.last_check_unix = Some(unix_now());
                self.check_error = None;
            }
            Input::CheckFailed { error, .. } => {
                self.last_check_unix = Some(unix_now());
                self.check_error = Some(error.clone());
            }
            Input::Tunnel(_) => {}
        }
        let fx = self.machine.step(i);
        // Rules and tables first, kills after, so killed flows cannot reconnect.
        if let Some(rules) = &fx.rules {
            self.current = rules.clone();
            let r = self.load_rules();
            self.note("load rules", r);
        }
        if fx.kill_states {
            if self.dirty {
                self.pending_kill = true;
            } else {
                self.kill_all();
            }
        }
        fx
    }

    /// Pushes the tables. Unless protection is off, also kills states to
    /// entries that were not in the tables before: rules only stop new
    /// states, so a flow opened before the address was guarded (on any
    /// interface, even while Allowed) would otherwise survive.
    pub fn ips_changed(&mut self) {
        let (old4, old6) = std::mem::take(&mut self.pushed);
        let r = self.push_tables();
        self.note("push tables", r);
        if matches!(self.machine.guard(), Guard::Disabled) {
            return;
        }
        let (new4, new6) = self.pushed.clone();
        let added: Vec<String> = new4
            .into_iter()
            .filter(|a| !old4.contains(a))
            .chain(new6.into_iter().filter(|a| !old6.contains(a)))
            .collect();
        if added.is_empty() {
            return;
        }
        if self.dirty {
            // Rules or tables may not be in place yet; the watchdog kills
            // everything in the tables once a re-apply succeeds.
            self.pending_kill = true;
        } else {
            self.kill(added.iter());
        }
    }

    pub fn set_services(&mut self, ids: Vec<String>) {
        self.config.services = ids;
        self.ips_changed();
    }

    pub fn set_custom(&mut self, entries: Vec<CustomEntry>) {
        self.store
            .set_custom(custom_nets(&entries), &custom_hosts(&entries));
        self.config.custom = entries;
        self.ips_changed();
    }

    /// The error shown in status, most important first: a pending pf
    /// failure, a recent pf reset by another program, an unreadable config,
    /// then the last check error.
    fn last_error(&self) -> Option<String> {
        let recent_reset = self
            .reset_at
            .is_some_and(|t| unix_now().saturating_sub(t) < RESET_SHOWN_S);
        self.fw_error
            .clone()
            .or_else(|| recent_reset.then(|| PF_RESET.to_string()))
            .or_else(|| self.config_error.clone())
            .or_else(|| self.check_error.clone())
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
            last_error: self.last_error(),
            ip_counts: self.store.counts(),
            config: self.config.clone(),
            custom_errors: self.custom_errors.clone(),
        }
    }

    /// Persists a new pf token, then releases `old` (if different). If the
    /// write fails the old token stays held: the file still names it, so the
    /// next start can release it.
    pub fn swap_token(&mut self, new: &str, old: Option<&str>, path: &std::path::Path) {
        if let Err(e) = crate::daemon::write_atomic(path, new.as_bytes(), 0o600) {
            eprintln!("exitguardd: write token: {e}");
            return;
        }
        if let Some(old) = old.filter(|o| !o.is_empty() && *o != new) {
            log_err("release old token", self.pf.release(old));
        }
    }

    /// A pf token obtained by a watchdog re-enable, once.
    pub fn take_new_token(&mut self) -> Option<String> {
        self.new_token.take()
    }

    /// True if one of the cheap rotating checks finds our anchor contents
    /// gone. Odd ticks check the anchor rules, then each table, in turn.
    fn anchor_flushed(&mut self) -> bool {
        if self.current == RuleSet::Empty {
            return false;
        }
        let empty = |r: Result<usize, String>| matches!(r, Ok(0));
        match self.tick % WATCH_CYCLE {
            1 => empty(self.pf.anchor_rule_count()),
            3 if !self.pushed.0.is_empty() => empty(self.pf.table_len("eg_v4")),
            5 if !self.pushed.1.is_empty() => empty(self.pf.table_len("eg_v6")),
            _ => false,
        }
    }

    /// Watchdog, run every second. At most two pfctl queries per tick: the
    /// anchor reference every tick, plus pf status on even ticks or one of
    /// the anchor contents (rules, v4 table, v6 table) on odd ticks. If
    /// another program disabled pf or removed the reference, rules or
    /// tables, re-enables pf, reloads everything, kills states to guarded
    /// addresses and reports it. While protection is off it only restores a
    /// missing reference: it neither re-enables pf nor reports a reset.
    /// Also retries a previous failed pf update. Returns true if it tried to
    /// re-apply.
    pub fn ensure_anchor(&mut self) -> bool {
        let missing = !matches!(self.pf.anchor_referenced(), Ok(true));
        // With protection off (empty anchor) pf being disabled is the user's
        // or another tool's business, not a reset of ours.
        let active = self.current != RuleSet::Empty;
        let disabled =
            active && self.tick.is_multiple_of(2) && matches!(self.pf.is_enabled(), Ok(false));
        let flushed = self.tick % 2 == 1 && self.anchor_flushed();
        self.tick = self.tick.wrapping_add(1);
        let reset = missing || disabled || flushed;
        if !reset && !self.dirty {
            return false;
        }
        self.dirty = false;
        if disabled {
            match self.pf.enable() {
                Ok(t) => self.new_token = Some(t),
                Err(e) => self.note("re-enable pf", Err(e)),
            }
        }
        if missing {
            let r = self.pf.load_main(&main_ruleset(&self.pf_conf));
            self.note("reload main", r);
        }
        let r = self.load_rules();
        self.note("reload anchor", r);
        if reset {
            eprintln!("exitguardd: {PF_RESET}; re-applied");
            // Flows may have opened while our rules were not enforced.
            if !matches!(self.machine.guard(), Guard::Disabled) {
                self.pending_kill = true;
            }
        }
        if reset && active {
            self.reset_at = Some(unix_now());
        }
        if !self.dirty {
            self.fw_error = None;
            if self.pending_kill {
                self.pending_kill = false;
                self.kill_all();
            }
        }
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
    fn start_reapplies_custom_entries_from_config() {
        let mut c = cfg(true);
        c.custom = vec![
            CustomEntry::Net("198.51.100.0/24".parse().unwrap()),
            CustomEntry::Ip("2001:db8::1".parse().unwrap()),
            CustomEntry::Host("example.com".into()),
        ];
        let e = Engine::start(FakePf::default(), c, IpStore::default(), 1, "").unwrap();
        assert_eq!(
            e.pf().calls[2..4],
            ["table:eg_v4:198.51.100.0/24", "table:eg_v6:2001:db8::1/128"]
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

    fn kills(e: &Engine<FakePf>) -> Vec<String> {
        e.pf()
            .calls
            .iter()
            .filter(|c| c.starts_with("kill:"))
            .cloned()
            .collect()
    }

    #[test]
    fn adding_service_while_blocked_kills_new_ips_only() {
        let mut s = store();
        s.insert("claude", "192.0.2.10".parse().unwrap(), 1);
        s.insert("claude", "2001:db8::10".parse().unwrap(), 1);
        let mut e = Engine::start(FakePf::default(), cfg(true), s, 1, "").unwrap();
        assert_eq!(e.status().state, "blocked");
        e.pf_mut().calls.clear();
        e.set_services(vec!["chatgpt".into(), "claude".into()]);
        assert_eq!(
            e.pf().calls,
            [
                "table:eg_v4:104.18.32.47/32,192.0.2.10/32",
                "table:eg_v6:2001:db8::10/128",
                "kill:192.0.2.10/32",
                "kill:2001:db8::10/128"
            ]
        );
    }

    #[test]
    fn newly_resolved_ip_while_blocked_is_killed() {
        let mut e = Engine::start(FakePf::default(), cfg(true), store(), 1, "").unwrap();
        e.pf_mut().calls.clear();
        e.store
            .insert("chatgpt", "198.51.100.7".parse().unwrap(), 2);
        e.ips_changed();
        assert_eq!(kills(&e), ["kill:198.51.100.7/32"]);
    }

    #[test]
    fn new_custom_net_while_blocked_is_killed() {
        let mut e = Engine::start(FakePf::default(), cfg(true), store(), 1, "").unwrap();
        e.pf_mut().calls.clear();
        e.set_custom(vec![CustomEntry::Net("198.51.100.0/24".parse().unwrap())]);
        assert_eq!(kills(&e), ["kill:198.51.100.0/24"]);
    }

    #[test]
    fn new_ips_while_disabled_are_not_killed() {
        let mut e = Engine::start(FakePf::default(), cfg(false), store(), 1, "").unwrap();
        e.pf_mut().calls.clear();
        e.store
            .insert("chatgpt", "198.51.100.7".parse().unwrap(), 2);
        e.ips_changed();
        e.set_custom(vec![CustomEntry::Ip("192.0.2.1".parse().unwrap())]);
        assert!(kills(&e).is_empty(), "{:?}", e.pf().calls);
    }

    #[test]
    fn failed_push_of_new_ips_defers_kill_to_watchdog() {
        let mut e = Engine::start(FakePf::default(), cfg(true), store(), 1, "").unwrap();
        e.pf_mut().referenced = true;
        e.pf_mut().fail_on = vec!["table:eg_v4".into()];
        e.pf_mut().calls.clear();
        e.store
            .insert("chatgpt", "198.51.100.7".parse().unwrap(), 2);
        e.ips_changed();
        assert!(kills(&e).is_empty());
        e.pf_mut().calls.clear();
        assert!(e.ensure_anchor());
        assert_eq!(kills(&e), ["kill:104.18.32.47/32", "kill:198.51.100.7/32"]);
    }

    /// Runs the watchdog for up to one full check cycle; true if any tick
    /// re-applied.
    fn watch_cycle(e: &mut Engine<FakePf>) -> bool {
        (0..WATCH_CYCLE).any(|_| e.ensure_anchor())
    }

    const RESET: &str = "pf was reset by another program";

    #[test]
    fn watchdog_is_cheap_and_quiet_when_pf_is_intact() {
        let mut e = Engine::start(FakePf::default(), cfg(true), store(), 1, "").unwrap();
        e.pf_mut().referenced = true;
        e.pf_mut().calls.clear();
        for _ in 0..3 * WATCH_CYCLE {
            let before = e.pf().queries;
            assert!(!e.ensure_anchor());
            assert!(e.pf().queries - before <= 2);
        }
        assert!(e.pf().calls.is_empty());
        assert_eq!(e.status().last_error, None);
    }

    #[test]
    fn watchdog_reenables_pf_disabled_by_another_program() {
        let mut e = Engine::start(FakePf::default(), cfg(true), store(), 1, "").unwrap();
        e.pf_mut().referenced = true;
        e.pf_mut().disabled = true;
        e.pf_mut().calls.clear();
        assert!(watch_cycle(&mut e));
        assert_eq!(
            e.pf().calls,
            [
                "enable",
                "load_anchor:blocked",
                "table:eg_v4:104.18.32.47/32",
                "table:eg_v6:",
                "kill:104.18.32.47/32"
            ]
        );
        assert_eq!(e.take_new_token().as_deref(), Some("1"));
        assert_eq!(e.take_new_token(), None);
        assert_eq!(e.status().last_error.as_deref(), Some(RESET));
    }

    #[test]
    fn watchdog_reloads_flushed_anchor_rules() {
        let mut e = allowed_engine();
        e.pf_mut().referenced = true;
        e.pf_mut().anchor_rules = 0;
        e.pf_mut().calls.clear();
        assert!(watch_cycle(&mut e));
        assert_eq!(e.pf().calls[0], "load_anchor:allowed");
        assert!(e.pf().calls.contains(&"kill:104.18.32.47/32".to_string()));
        assert_eq!(e.status().last_error.as_deref(), Some(RESET));
        e.pf_mut().calls.clear();
        assert!(!watch_cycle(&mut e));
        assert!(e.pf().calls.is_empty());
    }

    #[test]
    fn watchdog_refills_emptied_table() {
        let mut e = Engine::start(FakePf::default(), cfg(true), store(), 1, "").unwrap();
        e.pf_mut().referenced = true;
        e.pf_mut().tables.insert("eg_v4".into(), 0);
        e.pf_mut().calls.clear();
        assert!(watch_cycle(&mut e));
        assert!(e
            .pf()
            .calls
            .contains(&"table:eg_v4:104.18.32.47/32".to_string()));
        assert_eq!(e.status().last_error.as_deref(), Some(RESET));
    }

    #[test]
    fn watchdog_ignores_empty_anchor_while_disabled() {
        let mut e = Engine::start(FakePf::default(), cfg(false), store(), 1, "").unwrap();
        e.pf_mut().referenced = true;
        e.pf_mut().tables.clear();
        e.pf_mut().calls.clear();
        assert!(!watch_cycle(&mut e));
        assert!(e.pf().calls.is_empty());
    }

    #[test]
    fn newly_learned_ip_while_allowed_is_killed() {
        let mut e = allowed_engine();
        e.pf_mut().calls.clear();
        e.store
            .insert("chatgpt", "198.51.100.8".parse().unwrap(), 2);
        e.ips_changed();
        assert_eq!(kills(&e), ["kill:198.51.100.8/32"]);
    }

    #[test]
    fn watchdog_leaves_pf_alone_while_off() {
        let mut e = Engine::start(FakePf::default(), cfg(false), store(), 1, "").unwrap();
        e.pf_mut().referenced = true;
        e.pf_mut().disabled = true;
        e.pf_mut().calls.clear();
        assert!(!watch_cycle(&mut e));
        assert!(e.pf().calls.is_empty(), "{:?}", e.pf().calls);
        assert_eq!(e.take_new_token(), None);
        assert_eq!(e.reset_at, None);
        assert_eq!(e.status().last_error, None);
        // A missing reference is still restored, but not reported as a reset.
        e.pf_mut().referenced = false;
        assert!(e.ensure_anchor());
        assert!(!e.pf().calls.contains(&"enable".to_string()));
        assert_eq!(e.reset_at, None);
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
                "table:eg_v6:",
                "kill:104.18.32.47/32"
            ]
        );
        assert_eq!(
            e.status().last_error.as_deref(),
            Some("pf was reset by another program")
        );
    }

    #[test]
    fn failed_block_load_is_retried_by_watchdog_then_kills() {
        let mut e = allowed_engine();
        e.pf_mut().referenced = true;
        e.pf_mut().calls.clear();
        e.pf_mut().fail_on = vec!["load_anchor".into()];
        e.input(Input::Tunnel(TunnelDetect::None));
        assert!(e.pf().calls.iter().all(|c| !c.starts_with("kill")));
        assert!(e
            .status()
            .last_error
            .unwrap()
            .starts_with("Firewall update failed, retrying"));
        e.pf_mut().calls.clear();
        assert!(e.ensure_anchor());
        assert_eq!(
            e.pf().calls,
            [
                "load_anchor:blocked",
                "table:eg_v4:104.18.32.47/32",
                "table:eg_v6:",
                "kill:104.18.32.47/32"
            ]
        );
        assert_eq!(e.status().last_error, None);
        e.pf_mut().calls.clear();
        assert!(!e.ensure_anchor());
        assert!(e.pf().calls.is_empty());
    }

    #[test]
    fn check_ok_does_not_hide_pending_firewall_error() {
        let mut e = allowed_engine();
        e.pf_mut().referenced = true;
        e.pf_mut().fail_on = vec!["table:eg_v4".into()];
        e.store.insert("chatgpt", "192.0.2.5".parse().unwrap(), 2);
        e.ips_changed();
        e.input(Input::CheckOk {
            tunnel: tunnel(),
            trace: Trace {
                ip: "203.0.113.9".parse().unwrap(),
                loc: "GB".into(),
            },
        });
        let err = e.status().last_error.unwrap();
        assert!(err.starts_with("Firewall update failed, retrying"), "{err}");
        // A check failure does not replace it either.
        e.input(Input::CheckFailed {
            tunnel: tunnel(),
            error: "timeout".into(),
        });
        let err = e.status().last_error.unwrap();
        assert!(err.starts_with("Firewall update failed, retrying"), "{err}");
        // Only a successful re-apply clears it; the check error then shows.
        assert!(e.ensure_anchor());
        assert_eq!(e.status().last_error.as_deref(), Some("timeout"));
    }

    #[test]
    fn failed_table_push_marks_dirty_and_retries() {
        let mut e = Engine::start(FakePf::default(), cfg(true), IpStore::default(), 1, "").unwrap();
        e.pf_mut().referenced = true;
        e.pf_mut().fail_on = vec!["table:eg_v4".into()];
        e.store.insert("chatgpt", IP.parse().unwrap(), 1);
        e.ips_changed();
        assert!(e.status().last_error.is_some());
        e.pf_mut().calls.clear();
        assert!(e.ensure_anchor());
        assert_eq!(
            e.pf().calls,
            [
                "load_anchor:blocked",
                "table:eg_v4:104.18.32.47/32",
                "table:eg_v6:",
                "kill:104.18.32.47/32"
            ]
        );
        assert_eq!(e.status().last_error, None);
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
            [
                "table:eg_v4:1.2.3.4/32,10.0.0.0/8",
                "table:eg_v6:",
                "kill:1.2.3.4/32",
                "kill:10.0.0.0/8"
            ]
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
