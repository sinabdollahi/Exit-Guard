use crate::rules::RuleSet;
use crate::trace::{loc_allowed, Trace};
use crate::tunnel::{Tunnel, TunnelDetect};
use std::net::IpAddr;

#[derive(Clone, Debug, PartialEq)]
pub enum Guard {
    Disabled,
    Blocked {
        reason: String,
    },
    Allowed {
        tunnel: Tunnel,
        ip: IpAddr,
        loc: String,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    SetEnabled(bool),
    Tunnel(TunnelDetect),
    CheckOk { tunnel: Tunnel, trace: Trace },
    CheckFailed { tunnel: Tunnel, error: String },
    Countries(Vec<String>),
}

#[derive(Debug, Default, PartialEq)]
pub struct Effects {
    pub rules: Option<RuleSet>,
    pub kill_states: bool,
    pub check_now: bool,
}

pub struct Machine {
    guard: Guard,
    countries: Vec<String>,
    /// Last tunnel detection seen; `None` until the first tunnel event.
    /// Kept even while disabled so enabling can resume from it.
    detect: Option<TunnelDetect>,
    /// Consecutive failed country checks for the current tunnel.
    fails: u8,
}

fn blocked(reason: &str) -> Guard {
    Guard::Blocked {
        reason: reason.to_string(),
    }
}

fn reason_for(d: &TunnelDetect) -> &'static str {
    match d {
        TunnelDetect::None => "No VPN connected",
        TunnelDetect::SplitOnly(_) => "VPN does not route all traffic",
        TunnelDetect::Full(_) => "Checking exit country…",
    }
}

impl Machine {
    pub fn new(enabled: bool, countries: Vec<String>) -> Self {
        Machine {
            guard: if enabled {
                blocked("starting")
            } else {
                Guard::Disabled
            },
            countries,
            detect: None,
            fails: 0,
        }
    }

    pub fn startup_effects(&self) -> Effects {
        let rules = match &self.guard {
            Guard::Disabled => RuleSet::Empty,
            Guard::Blocked { .. } => RuleSet::Blocked,
            Guard::Allowed { tunnel, .. } => RuleSet::Allowed {
                ifname: tunnel.ifname.clone(),
            },
        };
        Effects {
            rules: Some(rules),
            ..Effects::default()
        }
    }

    pub fn guard(&self) -> &Guard {
        &self.guard
    }

    pub fn tunnel(&self) -> Option<&Tunnel> {
        match &self.detect {
            Some(TunnelDetect::Full(t)) => Some(t),
            _ => None,
        }
    }

    pub fn step(&mut self, input: Input) -> Effects {
        if let Input::SetEnabled(on) = input {
            return self.set_enabled(on);
        }
        if self.guard == Guard::Disabled {
            // Remember the tunnel so enabling can pick up where things are.
            if let Input::Tunnel(d) = input {
                self.detect = Some(d);
                self.fails = 0;
            } else if let Input::Countries(c) = input {
                self.countries = c;
            }
            return Effects::default();
        }
        match input {
            Input::SetEnabled(_) => unreachable!(),
            Input::Tunnel(d) => self.on_tunnel(d),
            Input::CheckOk { tunnel, trace } => self.on_check_ok(tunnel, trace),
            Input::CheckFailed { tunnel, error } => self.on_check_failed(tunnel, error),
            Input::Countries(c) => self.on_countries(c),
        }
    }

    fn set_enabled(&mut self, on: bool) -> Effects {
        match (on, &self.guard) {
            (false, Guard::Disabled) | (true, Guard::Blocked { .. } | Guard::Allowed { .. }) => {
                Effects::default()
            }
            (false, _) => {
                self.guard = Guard::Disabled;
                self.fails = 0;
                Effects {
                    rules: Some(RuleSet::Empty),
                    ..Effects::default()
                }
            }
            (true, Guard::Disabled) => {
                self.fails = 0;
                self.guard = match &self.detect {
                    Some(d) => blocked(reason_for(d)),
                    None => blocked("starting"),
                };
                // pf block rules do not tear down states opened while Disabled.
                Effects {
                    rules: Some(RuleSet::Blocked),
                    kill_states: true,
                    check_now: true,
                }
            }
        }
    }

    fn on_tunnel(&mut self, d: TunnelDetect) -> Effects {
        if self.detect.as_ref() == Some(&d) {
            return Effects::default();
        }
        // Per coordinator ruling: any tunnel-identity change (including the
        // first tunnel event) emits Blocked rules and kills states.
        let check_now = matches!(d, TunnelDetect::Full(_));
        self.guard = blocked(reason_for(&d));
        self.detect = Some(d);
        self.fails = 0;
        Effects {
            rules: Some(RuleSet::Blocked),
            kill_states: true,
            check_now,
        }
    }

    fn on_check_ok(&mut self, tunnel: Tunnel, tr: Trace) -> Effects {
        // Ignore results measured under a tunnel that is no longer current.
        if self.tunnel() != Some(&tunnel) {
            return Effects::default();
        }
        self.fails = 0;
        if loc_allowed(&tr.loc, &self.countries) {
            let was = std::mem::replace(
                &mut self.guard,
                Guard::Allowed {
                    tunnel: tunnel.clone(),
                    ip: tr.ip,
                    loc: tr.loc,
                },
            );
            match was {
                Guard::Allowed { ip, .. } if ip == tr.ip => Effects::default(),
                Guard::Allowed { .. } => Effects {
                    kill_states: true,
                    ..Effects::default()
                },
                _ => Effects {
                    rules: Some(RuleSet::Allowed {
                        ifname: tunnel.ifname,
                    }),
                    ..Effects::default()
                },
            }
        } else {
            self.block(format!("Exit country {} is not allowed", tr.loc))
        }
    }

    fn on_check_failed(&mut self, tunnel: Tunnel, msg: String) -> Effects {
        if self.tunnel() != Some(&tunnel) {
            return Effects::default();
        }
        self.fails = self.fails.saturating_add(1);
        if self.fails < 2 {
            return Effects {
                check_now: true,
                ..Effects::default()
            };
        }
        self.block(format!("Country check failed: {msg}"))
    }

    fn on_countries(&mut self, c: Vec<String>) -> Effects {
        self.countries = c;
        match &self.guard {
            Guard::Allowed { loc, .. } if !loc_allowed(loc, &self.countries) => {
                let reason = format!("Exit country {loc} is not allowed");
                self.block(reason)
            }
            Guard::Blocked { .. } if self.tunnel().is_some() => Effects {
                check_now: true,
                ..Effects::default()
            },
            _ => Effects::default(),
        }
    }

    /// Move to Blocked with `reason`. Rules/kill only when leaving Allowed;
    /// Blocked -> Blocked just updates the reason.
    fn block(&mut self, reason: String) -> Effects {
        let was_allowed = matches!(self.guard, Guard::Allowed { .. });
        self.guard = Guard::Blocked { reason };
        if was_allowed {
            Effects {
                rules: Some(RuleSet::Blocked),
                kill_states: true,
                check_now: false,
            }
        } else {
            Effects::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(ifname: &str, ip: &str, srv: Option<&str>) -> Tunnel {
        Tunnel {
            ifname: ifname.into(),
            local_ip: ip.parse().unwrap(),
            server_ip: srv.map(|s| s.parse().unwrap()),
        }
    }
    fn tr(ip: &str, loc: &str) -> Trace {
        Trace {
            ip: ip.parse().unwrap(),
            loc: loc.into(),
        }
    }
    const SRV: Option<&str> = Some("198.51.100.37");

    fn full(ifn: &str, ip: &str) -> Input {
        Input::Tunnel(TunnelDetect::Full(t(ifn, ip, SRV)))
    }

    fn cur() -> Tunnel {
        t("utun5", "172.31.77.36", SRV)
    }
    fn ok(ip: &str, loc: &str) -> Input {
        Input::CheckOk {
            tunnel: cur(),
            trace: tr(ip, loc),
        }
    }
    fn fail(e: &str) -> Input {
        Input::CheckFailed {
            tunnel: cur(),
            error: e.into(),
        }
    }

    fn allowed_machine() -> Machine {
        let mut m = Machine::new(true, vec!["GB".into()]);
        m.step(full("utun5", "172.31.77.36"));
        m.step(ok("203.0.113.10", "GB"));
        assert!(matches!(m.guard(), Guard::Allowed { .. }));
        m
    }

    #[test]
    fn verified_tunnel_allows() {
        let mut m = Machine::new(true, vec!["GB".into()]);
        let e = m.step(full("utun5", "172.31.77.36"));
        assert_eq!(
            e,
            Effects {
                rules: Some(RuleSet::Blocked),
                kill_states: true,
                check_now: true
            }
        );
        let e = m.step(ok("203.0.113.10", "GB"));
        assert_eq!(
            e.rules,
            Some(RuleSet::Allowed {
                ifname: "utun5".into()
            })
        );
        assert!(matches!(m.guard(), Guard::Allowed { .. }));
    }

    #[test]
    fn disallowed_country_blocks() {
        let mut m = allowed_machine();
        m.step(full("utun5", "172.31.77.37"));
        let e = m.step(Input::CheckOk {
            tunnel: t("utun5", "172.31.77.37", SRV),
            trace: tr("203.0.113.11", "DE"),
        });
        // Blocked -> Blocked: reason only, nothing to load or kill.
        assert_eq!(e, Effects::default());
        assert_eq!(
            m.guard(),
            &Guard::Blocked {
                reason: "Exit country DE is not allowed".into()
            }
        );
        // From a fresh machine too.
        let mut m = Machine::new(true, vec!["GB".into()]);
        m.step(full("utun5", "172.31.77.36"));
        m.step(ok("203.0.113.11", "DE"));
        assert!(matches!(m.guard(), Guard::Blocked { .. }));
    }

    #[test]
    fn allowed_then_disallowed_country_blocks_and_kills() {
        let mut m = allowed_machine();
        let e = m.step(ok("203.0.113.11", "DE"));
        assert_eq!(
            e,
            Effects {
                rules: Some(RuleSet::Blocked),
                kill_states: true,
                check_now: false
            }
        );
        assert!(matches!(m.guard(), Guard::Blocked { .. }));
    }

    #[test]
    fn same_name_new_local_ip_is_a_change() {
        let mut m = allowed_machine();
        let e = m.step(full("utun5", "172.31.77.99"));
        assert_eq!(
            e,
            Effects {
                rules: Some(RuleSet::Blocked),
                kill_states: true,
                check_now: true
            }
        );
        assert!(matches!(m.guard(), Guard::Blocked { .. }));
    }

    #[test]
    fn same_tunnel_repeated_is_noop() {
        let mut m = allowed_machine();
        let e = m.step(full("utun5", "172.31.77.36"));
        assert_eq!(e, Effects::default());
        assert!(matches!(m.guard(), Guard::Allowed { .. }));
    }

    #[test]
    fn exit_ip_change_same_country_kills_but_stays_allowed() {
        let mut m = allowed_machine();
        let e = m.step(ok("203.0.113.20", "GB"));
        assert_eq!(
            e,
            Effects {
                rules: None,
                kill_states: true,
                check_now: false
            }
        );
        match m.guard() {
            Guard::Allowed { ip, .. } => assert_eq!(*ip, "203.0.113.20".parse::<IpAddr>().unwrap()),
            g => panic!("{g:?}"),
        }
        // Same IP again: no-op.
        assert_eq!(m.step(ok("203.0.113.20", "GB")), Effects::default());
    }

    #[test]
    fn two_failures_block() {
        let mut m = allowed_machine();
        let e = m.step(fail("timeout"));
        assert_eq!(
            e,
            Effects {
                rules: None,
                kill_states: false,
                check_now: true
            }
        );
        assert!(matches!(m.guard(), Guard::Allowed { .. }));
        let e = m.step(fail("timeout"));
        assert_eq!(
            e,
            Effects {
                rules: Some(RuleSet::Blocked),
                kill_states: true,
                check_now: false
            }
        );
        assert_eq!(
            m.guard(),
            &Guard::Blocked {
                reason: "Country check failed: timeout".into()
            }
        );
    }

    #[test]
    fn success_resets_failure_count() {
        let mut m = allowed_machine();
        m.step(fail("x"));
        m.step(ok("203.0.113.10", "GB"));
        let e = m.step(fail("x"));
        assert!(e.check_now);
        assert!(matches!(m.guard(), Guard::Allowed { .. }));
    }

    #[test]
    fn checks_without_full_tunnel_are_ignored() {
        let mut m = Machine::new(true, vec!["GB".into()]);
        assert_eq!(m.step(ok("203.0.113.10", "GB")), Effects::default());
        assert_eq!(m.step(fail("x")), Effects::default());
        m.step(Input::Tunnel(TunnelDetect::SplitOnly("utun4".into())));
        assert_eq!(m.step(ok("203.0.113.10", "GB")), Effects::default());
        assert!(matches!(m.guard(), Guard::Blocked { .. }));
    }

    #[test]
    fn removing_country_blocks_now() {
        let mut m = allowed_machine();
        let e = m.step(Input::Countries(vec![]));
        assert_eq!(
            e,
            Effects {
                rules: Some(RuleSet::Blocked),
                kill_states: true,
                check_now: false
            }
        );
        let e = m.step(Input::Countries(vec!["GB".into()]));
        assert_eq!(
            e,
            Effects {
                rules: None,
                kill_states: false,
                check_now: true
            }
        );
    }

    #[test]
    fn countries_change_while_allowed_and_still_allowed_is_noop() {
        let mut m = allowed_machine();
        let e = m.step(Input::Countries(vec!["GB".into(), "DE".into()]));
        assert_eq!(e, Effects::default());
        assert!(matches!(m.guard(), Guard::Allowed { .. }));
    }

    #[test]
    fn split_tunnel_stays_blocked() {
        let mut m = Machine::new(true, vec!["GB".into()]);
        m.step(Input::Tunnel(TunnelDetect::SplitOnly("utun4".into())));
        match m.guard() {
            Guard::Blocked { reason } => assert!(reason.contains("does not route all traffic")),
            g => panic!("{g:?}"),
        }
    }

    #[test]
    fn no_vpn_blocks() {
        let mut m = allowed_machine();
        let e = m.step(Input::Tunnel(TunnelDetect::None));
        assert_eq!(
            e,
            Effects {
                rules: Some(RuleSet::Blocked),
                kill_states: true,
                check_now: false
            }
        );
        assert_eq!(
            m.guard(),
            &Guard::Blocked {
                reason: "No VPN connected".into()
            }
        );
    }

    #[test]
    fn disable_and_enable() {
        let mut m = allowed_machine();
        let e = m.step(Input::SetEnabled(false));
        assert_eq!(
            e,
            Effects {
                rules: Some(RuleSet::Empty),
                kill_states: false,
                check_now: false
            }
        );
        assert_eq!(m.guard(), &Guard::Disabled);
        let e = m.step(Input::SetEnabled(true));
        assert_eq!(e.rules, Some(RuleSet::Blocked));
        assert!(e.check_now);
        assert!(e.kill_states);
        assert!(matches!(m.guard(), Guard::Blocked { .. }));
    }

    #[test]
    fn enable_kills_states() {
        let mut m = Machine::new(false, vec!["GB".into()]);
        let e = m.step(Input::SetEnabled(true));
        assert_eq!(
            e,
            Effects {
                rules: Some(RuleSet::Blocked),
                kill_states: true,
                check_now: true
            }
        );
    }

    #[test]
    fn stale_check_after_tunnel_change_is_ignored() {
        let mut m = allowed_machine();
        m.step(full("utun5", "172.31.77.99"));
        let e = m.step(ok("203.0.113.10", "GB"));
        assert_eq!(e, Effects::default());
        assert!(matches!(m.guard(), Guard::Blocked { .. }));
        let e = m.step(fail("late"));
        assert_eq!(e, Effects::default());
    }

    #[test]
    fn stale_check_after_reenable_is_ignored() {
        let mut m = allowed_machine();
        m.step(Input::SetEnabled(false));
        m.step(full("utun5", "172.31.77.99"));
        m.step(Input::SetEnabled(true));
        let e = m.step(ok("203.0.113.10", "GB"));
        assert_eq!(e, Effects::default());
        assert!(matches!(m.guard(), Guard::Blocked { .. }));
    }

    #[test]
    fn server_ip_only_change_is_a_change() {
        let mut m = allowed_machine();
        let e = m.step(Input::Tunnel(TunnelDetect::Full(t(
            "utun5",
            "172.31.77.36",
            Some("198.51.100.38"),
        ))));
        assert_eq!(
            e,
            Effects {
                rules: Some(RuleSet::Blocked),
                kill_states: true,
                check_now: true
            }
        );
        assert_eq!(m.step(ok("203.0.113.10", "GB")), Effects::default());
    }

    #[test]
    fn late_check_after_vpn_drop_is_ignored() {
        let mut m = allowed_machine();
        m.step(Input::Tunnel(TunnelDetect::None));
        assert_eq!(m.step(ok("203.0.113.10", "GB")), Effects::default());
        assert_eq!(
            m.guard(),
            &Guard::Blocked {
                reason: "No VPN connected".into()
            }
        );
    }

    #[test]
    fn disabled_ignores_inputs() {
        let mut m = Machine::new(false, vec!["GB".into()]);
        assert_eq!(m.step(full("utun5", "172.31.77.36")), Effects::default());
        assert_eq!(m.step(ok("203.0.113.10", "GB")), Effects::default());
        assert_eq!(m.step(fail("x")), Effects::default());
        assert_eq!(m.guard(), &Guard::Disabled);
    }

    #[test]
    fn new_and_startup_effects() {
        let m = Machine::new(false, vec![]);
        assert_eq!(m.guard(), &Guard::Disabled);
        assert_eq!(m.startup_effects().rules, Some(RuleSet::Empty));
        let m = Machine::new(true, vec![]);
        assert_eq!(
            m.guard(),
            &Guard::Blocked {
                reason: "starting".into()
            }
        );
        assert_eq!(m.startup_effects().rules, Some(RuleSet::Blocked));
        let m = allowed_machine();
        assert_eq!(
            m.startup_effects().rules,
            Some(RuleSet::Allowed {
                ifname: "utun5".into()
            })
        );
        assert!(m.tunnel().is_some());
    }
}
