use crate::checker::CheckJob;
use crate::engine::{custom_hosts, Engine};
use crate::event::Event;
use crate::paths::Paths;
use crate::pf::Pf;
use exitguard_core::{
    custom_host_key, parse_custom_list, preset, Config, Input, IpStore, Request, Response,
};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::net::IpAddr;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

pub type HostList = Arc<Mutex<Vec<(String, Vec<String>)>>>;

pub struct Daemon<P: Pf> {
    pub engine: Engine<P>,
    pub paths: Paths,
    pub hosts: HostList,
    check_tx: Sender<CheckJob>,
    kick: Sender<()>,
    clock: Box<dyn Fn() -> u64>,
    uninstall_hook: Box<dyn FnMut(&Paths)>,
    token: Option<String>,
    last_dispatch: Option<u64>,
    /// Set once uninstalled: every later event is dropped so nothing re-installs pf rules.
    uninstalled: bool,
}

/// Writes `data` to a temp file next to `path` (same directory, created with
/// `create_new` at 0600), sets `mode`, fsyncs and renames over `path`.
pub fn write_atomic(path: &Path, data: &[u8], mode: u32) -> std::io::Result<()> {
    let name = path
        .file_name()
        .ok_or_else(|| std::io::Error::other("no file name"))?;
    let mut tmp_name = std::ffi::OsString::from(".");
    tmp_name.push(name);
    tmp_name.push(".tmp");
    let tmp = path.with_file_name(tmp_name);
    let _ = fs::remove_file(&tmp); // stale leftover from a crash
    let result = (|| {
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)?;
        f.write_all(data)?;
        f.set_permissions(fs::Permissions::from_mode(mode))?;
        f.sync_all()?;
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

fn valid_country(c: &str) -> bool {
    c.len() == 2 && c.bytes().all(|b| b.is_ascii_uppercase())
}

impl<P: Pf> Daemon<P> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        engine: Engine<P>,
        paths: Paths,
        check_tx: Sender<CheckJob>,
        hosts: HostList,
        kick: Sender<()>,
        clock: Box<dyn Fn() -> u64>,
        uninstall_hook: Box<dyn FnMut(&Paths)>,
        token: Option<String>,
    ) -> Self {
        let d = Daemon {
            engine,
            paths,
            hosts,
            check_tx,
            kick,
            clock,
            uninstall_hook,
            token,
            last_dispatch: None,
            uninstalled: false,
        };
        d.rebuild_hosts();
        d
    }

    pub fn handle(&mut self, ev: Event) {
        if self.uninstalled {
            if let Event::Request(_, reply) = ev {
                let _ = reply.send(Response::Error {
                    message: "uninstalled".into(),
                });
            }
            return;
        }
        match ev {
            Event::Input(i) => self.apply(i),
            Event::Resolved { service, ips } => self.resolved(&service, ips),
            Event::AnchorTick => self.tick(),
            Event::CheckNow => self.dispatch_check(),
            Event::Request(req, reply) => {
                let _ = reply.send(self.handle_request(req));
            }
        }
    }

    fn apply(&mut self, i: Input) {
        // Re-resolve on a tunnel change (VPN DNS may answer differently) and
        // when protection is turned on.
        if matches!(i, Input::Tunnel(_) | Input::SetEnabled(true)) {
            let _ = self.kick.send(());
        }
        if self.engine.input(i).check_now {
            self.dispatch_check();
        }
    }

    /// Sends a check job with a snapshot of the current Full tunnel, if any.
    fn dispatch_check(&mut self) {
        let Some(tunnel) = self.engine.machine.tunnel().cloned() else {
            return;
        };
        self.last_dispatch = Some((self.clock)());
        let _ = self.check_tx.send(CheckJob { tunnel });
    }

    fn tick(&mut self) {
        self.engine.ensure_anchor();
        if let Some(t) = self.engine.take_new_token() {
            let old = self.token.replace(t.clone());
            self.engine
                .swap_token(&t, old.as_deref(), &self.paths.token);
        }
        if self.engine.machine.tunnel().is_none() {
            return;
        }
        let now = (self.clock)();
        let due = self
            .last_dispatch
            .is_none_or(|t| now.saturating_sub(t) >= self.engine.config.check_interval_s);
        if due {
            self.dispatch_check();
        }
    }

    fn resolved(&mut self, service: &str, ips: Vec<IpAddr>) {
        // The resolver works from a snapshot of the host list; drop results
        // for a custom host removed since, or its IPs would come back.
        if service.starts_with("custom:")
            && !custom_hosts(&self.engine.config.custom)
                .iter()
                .any(|h| custom_host_key(h) == service)
        {
            return;
        }
        let now = (self.clock)();
        let mut any_new = false;
        for ip in ips {
            any_new |= self.engine.store.insert(service, ip, now);
        }
        if any_new {
            self.engine.ips_changed();
            if let Err(e) = self.save_ips() {
                eprintln!("exitguardd: persist ips: {e}");
            }
        }
    }

    fn save_ips(&self) -> Result<(), String> {
        let json = serde_json::to_vec(&self.engine.store).map_err(|e| e.to_string())?;
        write_atomic(&self.paths.ips, &json, 0o644).map_err(|e| e.to_string())
    }

    fn save_config(&self) -> Result<(), String> {
        let json = serde_json::to_vec_pretty(&self.engine.config).map_err(|e| e.to_string())?;
        write_atomic(&self.paths.config, &json, 0o644).map_err(|e| e.to_string())
    }

    /// Resolver host list: preset hosts for selected services, plus one
    /// entry per custom host (its own store bucket, so removing the host
    /// removes its IPs).
    fn rebuild_hosts(&self) {
        let mut list: Vec<(String, Vec<String>)> = self
            .engine
            .config
            .services
            .iter()
            .filter_map(|id| preset(id))
            .map(|p| {
                (
                    p.id.to_string(),
                    p.hosts.iter().map(|h| h.to_string()).collect(),
                )
            })
            .collect();
        for h in custom_hosts(&self.engine.config.custom) {
            list.push((custom_host_key(&h), vec![h]));
        }
        if let Ok(mut g) = self.hosts.lock() {
            *g = list;
        }
        let _ = self.kick.send(());
    }

    fn persisted(&mut self) -> Response {
        match self.save_config() {
            Ok(()) => {
                self.engine.config_error = None;
                Response::Ok
            }
            Err(e) => {
                eprintln!("exitguardd: persist config: {e}");
                Response::Error {
                    message: format!("could not save config: {e}"),
                }
            }
        }
    }

    pub fn handle_request(&mut self, req: Request) -> Response {
        if self.uninstalled {
            return Response::Error {
                message: "uninstalled".into(),
            };
        }
        match req {
            Request::Status => Response::Status(Box::new(self.engine.status())),
            Request::SetEnabled { enabled } => {
                self.apply(Input::SetEnabled(enabled));
                self.persisted()
            }
            Request::SetCountries { codes } => {
                if let Some(bad) = codes.iter().find(|c| !valid_country(c)) {
                    return Response::Error {
                        message: format!("invalid country code: {bad:?}"),
                    };
                }
                self.apply(Input::Countries(codes));
                self.persisted()
            }
            Request::SetServices { ids } => {
                if let Some(bad) = ids.iter().find(|i| preset(i).is_none()) {
                    return Response::Error {
                        message: format!("unknown service: {bad:?}"),
                    };
                }
                self.engine.set_services(ids);
                self.rebuild_hosts();
                self.persisted()
            }
            Request::SetCustom { lines } => {
                let (entries, errors) = parse_custom_list(&lines);
                self.engine.custom_errors = errors;
                self.engine.set_custom(entries);
                if let Err(e) = self.save_ips() {
                    eprintln!("exitguardd: persist ips: {e}");
                }
                self.rebuild_hosts();
                self.persisted()
            }
            Request::Uninstall => {
                self.engine.uninstall(self.token.as_deref());
                self.token = None;
                self.uninstalled = true;
                (self.uninstall_hook)(&self.paths);
                Response::Ok
            }
        }
    }
}

/// Startup token sequence: load rules, enable pf (new token), persist the new
/// token, and only then release the previous run's token (if different). A
/// failure before enable() leaves the old token held.
pub fn start_engine<P: Pf>(
    pf: P,
    config: Config,
    store: IpStore,
    now: u64,
    pf_conf: &str,
    old_token: Option<&str>,
    token_path: &Path,
) -> Result<(Engine<P>, String), String> {
    let mut engine = Engine::start(pf, config, store, now, pf_conf)?;
    let token = engine.pf_mut().enable()?;
    engine.swap_token(&token, old_token, token_path);
    Ok((engine, token))
}

const CONFIG_UNREADABLE: &str = "Settings were unreadable and were reset: \
protection is on with the default services. Pick your countries again.";

/// Loads config.json. A missing file is a fresh install (defaults, Off).
/// An unreadable or corrupt file must not turn protection off: it is kept
/// as `config.json.corrupt`, and the fail-closed config (on, default
/// services, no countries) is saved in its place and returned with a
/// message for status.
pub fn load_config(path: &Path) -> (Config, Option<String>) {
    let err = match fs::read(path) {
        Ok(b) => match serde_json::from_slice::<Config>(&b) {
            Ok(mut c) => {
                // Retire the old preset without opting existing users into Spotify.
                c.services.retain(|id| id != "perplexity");
                return (c, None);
            }
            Err(e) => {
                let mut bak = path.as_os_str().to_owned();
                bak.push(".corrupt");
                if let Err(e) = fs::rename(path, &bak) {
                    eprintln!("exitguardd: back up corrupt config: {e}");
                }
                format!("config.json corrupt, kept as config.json.corrupt: {e}")
            }
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (Config::default(), None),
        Err(e) => format!("config.json unreadable: {e}"),
    };
    eprintln!("exitguardd: {err}; starting with protection on");
    let config = Config::fail_closed();
    match serde_json::to_vec_pretty(&config) {
        Ok(json) => {
            if let Err(e) = write_atomic(path, &json, 0o644) {
                eprintln!("exitguardd: save fail-closed config: {e}");
            }
        }
        Err(e) => eprintln!("exitguardd: encode config: {e}"),
    }
    (config, Some(CONFIG_UNREADABLE.to_string()))
}

/// Reads a JSON file; `None` (logged) if missing or corrupt.
pub fn load_json<T: serde::de::DeserializeOwned>(path: &Path, what: &str) -> Option<T> {
    match fs::read(path) {
        Ok(b) => match serde_json::from_slice(&b) {
            Ok(v) => Some(v),
            Err(e) => {
                eprintln!("exitguardd: {what} corrupt, using default: {e}");
                None
            }
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => {
            eprintln!("exitguardd: {what} unreadable, using default: {e}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pf::FakePf;
    use exitguard_core::{Trace, Tunnel, TunnelDetect};
    use std::cell::Cell;
    use std::path::PathBuf;
    use std::rc::Rc;
    use std::sync::mpsc::{channel, Receiver};

    struct H {
        d: Daemon<FakePf>,
        jobs: Receiver<CheckJob>,
        now: Rc<Cell<u64>>,
        dir: PathBuf,
        removed: Rc<Cell<bool>>,
        kicks: Receiver<()>,
    }

    impl Drop for H {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    fn tunnel() -> Tunnel {
        Tunnel {
            ifname: "utun5".into(),
            local_ip: "10.0.0.2".parse().unwrap(),
            server_ip: None,
        }
    }

    fn harness(enabled: bool) -> H {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "eg-test-{}-{}",
            std::process::id(),
            N.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
        ));
        fs::create_dir_all(&dir).unwrap();
        let paths = Paths {
            dir: dir.clone(),
            config: dir.join("config.json"),
            ips: dir.join("ips.json"),
            token: dir.join("pf.token"),
            socket: dir.join("sock"),
            daemon: dir.join("bin"),
            plist: dir.join("plist"),
            log: dir.join("log"),
        };
        let config = Config {
            enabled,
            services: vec!["chatgpt".into()],
            countries: vec!["GB".into()],
            ..Default::default()
        };
        let engine = Engine::start(FakePf::default(), config, IpStore::default(), 1, "").unwrap();
        let (jtx, jobs) = channel();
        let (ktx, kicks) = channel();
        let now = Rc::new(Cell::new(100));
        let n2 = now.clone();
        let removed = Rc::new(Cell::new(false));
        let r2 = removed.clone();
        let d = Daemon::new(
            engine,
            paths,
            jtx,
            Arc::new(Mutex::new(vec![])),
            ktx,
            Box::new(move || n2.get()),
            Box::new(move |_| r2.set(true)),
            Some("42".into()),
        );
        H {
            d,
            jobs,
            now,
            dir,
            removed,
            kicks,
        }
    }

    fn full(h: &mut H) {
        h.d.handle(Event::Input(Input::Tunnel(TunnelDetect::Full(tunnel()))));
    }

    #[test]
    fn status_round_trip() {
        let mut h = harness(false);
        match h.d.handle_request(Request::Status) {
            Response::Status(s) => {
                assert_eq!(s.state, "disabled");
                assert_eq!(s.config.services, vec!["chatgpt".to_string()]);
            }
            r => panic!("{r:?}"),
        }
    }

    #[test]
    fn unknown_service_is_error_and_changes_nothing() {
        let mut h = harness(false);
        let r = h.d.handle_request(Request::SetServices {
            ids: vec!["chatgpt".into(), "nope".into()],
        });
        assert!(matches!(r, Response::Error { .. }));
        assert_eq!(h.d.engine.config.services, vec!["chatgpt".to_string()]);
        assert_eq!(
            h.d.handle_request(Request::SetServices { ids: vec![] }),
            Response::Ok
        );
        assert!(h.d.engine.config.services.is_empty());
        assert!(h.dir.join("config.json").exists());
    }

    #[test]
    fn set_services_rebuilds_resolver_hosts() {
        let mut h = harness(false);
        h.d.handle_request(Request::SetServices {
            ids: vec!["chatgpt".into()],
        });
        let hosts = h.d.hosts.lock().unwrap().clone();
        assert_eq!(hosts[0].0, "chatgpt");
        assert!(hosts[0].1.contains(&"chatgpt.com".to_string()));
        assert_eq!(hosts.len(), 1);
    }

    #[test]
    fn countries_are_validated() {
        let mut h = harness(false);
        for bad in ["gb", "GBR", "G", "G1", ""] {
            let r = h.d.handle_request(Request::SetCountries {
                codes: vec![bad.into()],
            });
            assert!(matches!(r, Response::Error { .. }), "{bad}");
        }
        assert_eq!(h.d.engine.config.countries, vec!["GB".to_string()]);
        let r = h.d.handle_request(Request::SetCountries {
            codes: vec!["US".into(), "DE".into()],
        });
        assert_eq!(r, Response::Ok);
        assert_eq!(h.d.engine.config.countries, vec!["US", "DE"]);
    }

    #[test]
    fn custom_entries_and_line_errors() {
        let mut h = harness(false);
        let r = h.d.handle_request(Request::SetCustom {
            lines: "example.com\n1.2.3.4\n*.bad\n".into(),
        });
        assert_eq!(r, Response::Ok);
        let Response::Status(s) = h.d.handle_request(Request::Status) else {
            panic!()
        };
        assert_eq!(s.config.custom.len(), 2);
        assert_eq!(s.custom_errors.len(), 1);
        assert_eq!(s.custom_errors[0].0, 3);
        let hosts = h.d.hosts.lock().unwrap().clone();
        assert_eq!(
            hosts.last().unwrap(),
            &(
                "custom:example.com".to_string(),
                vec!["example.com".to_string()]
            )
        );
        let saved: Config =
            serde_json::from_slice(&fs::read(h.dir.join("config.json")).unwrap()).unwrap();
        assert_eq!(saved.custom.len(), 2);
    }

    fn last_v4_table(h: &H) -> String {
        h.d.engine
            .pf()
            .calls
            .iter()
            .rev()
            .find(|c| c.starts_with("table:eg_v4:"))
            .cloned()
            .unwrap()
    }

    #[test]
    fn removing_custom_host_unblocks_its_ips() {
        let mut h = harness(false);
        h.d.handle_request(Request::SetCustom {
            lines: "a.example\nb.example\n".into(),
        });
        for (svc, ip) in [
            ("custom:a.example", "192.0.2.1"),
            ("custom:b.example", "198.51.100.1"),
        ] {
            h.d.handle(Event::Resolved {
                service: svc.into(),
                ips: vec![ip.parse().unwrap()],
            });
        }
        assert_eq!(
            last_v4_table(&h),
            "table:eg_v4:192.0.2.1/32,198.51.100.1/32"
        );
        h.d.handle_request(Request::SetCustom {
            lines: "b.example\n".into(),
        });
        assert_eq!(last_v4_table(&h), "table:eg_v4:198.51.100.1/32");
        // A late result for the removed host (resolver snapshot) is ignored.
        h.d.engine.pf_mut().calls.clear();
        h.d.handle(Event::Resolved {
            service: "custom:a.example".into(),
            ips: vec!["192.0.2.1".parse().unwrap()],
        });
        assert!(h.d.engine.pf().calls.is_empty());
        let saved: IpStore =
            serde_json::from_slice(&fs::read(h.dir.join("ips.json")).unwrap()).unwrap();
        assert_eq!(saved.tables(&[]).0, vec!["198.51.100.1/32"]);
    }

    #[test]
    fn resolved_inserts_and_persists_only_when_new() {
        let mut h = harness(false);
        let ip: IpAddr = "104.18.32.47".parse().unwrap();
        h.d.handle(Event::Resolved {
            service: "chatgpt".into(),
            ips: vec![],
        });
        assert!(!h.dir.join("ips.json").exists());
        h.d.engine.pf_mut().calls.clear();
        h.d.handle(Event::Resolved {
            service: "chatgpt".into(),
            ips: vec![ip],
        });
        let saved: IpStore =
            serde_json::from_slice(&fs::read(h.dir.join("ips.json")).unwrap()).unwrap();
        assert_eq!(saved.counts().get("chatgpt"), Some(&1));
        assert!(h
            .d
            .engine
            .pf()
            .calls
            .contains(&"table:eg_v4:104.18.32.47/32".to_string()));
        // Same IP again: no table push.
        h.d.engine.pf_mut().calls.clear();
        h.d.handle(Event::Resolved {
            service: "chatgpt".into(),
            ips: vec![ip],
        });
        assert!(h.d.engine.pf().calls.is_empty());
    }

    #[test]
    fn resolved_ip_while_blocked_kills_its_states() {
        let mut h = harness(true);
        h.d.engine.pf_mut().calls.clear();
        h.d.handle(Event::Resolved {
            service: "chatgpt".into(),
            ips: vec!["192.0.2.33".parse().unwrap()],
        });
        assert!(h
            .d
            .engine
            .pf()
            .calls
            .contains(&"kill:192.0.2.33/32".to_string()));
    }

    #[test]
    fn anchor_tick_without_full_tunnel_schedules_nothing() {
        let mut h = harness(true);
        h.now.set(1000);
        h.d.handle(Event::AnchorTick);
        assert!(h.jobs.try_recv().is_err());
    }

    #[test]
    fn anchor_tick_schedules_check_after_interval() {
        let mut h = harness(true);
        full(&mut h); // check_now effect dispatches immediately at t=100
        assert_eq!(h.jobs.try_recv().unwrap().tunnel, tunnel());
        h.now.set(104);
        h.d.handle(Event::AnchorTick);
        assert!(h.jobs.try_recv().is_err());
        h.now.set(105);
        h.d.handle(Event::AnchorTick);
        assert_eq!(h.jobs.try_recv().unwrap().tunnel, tunnel());
        h.d.handle(Event::AnchorTick);
        assert!(h.jobs.try_recv().is_err());
    }

    #[test]
    fn anchor_tick_runs_watchdog() {
        let mut h = harness(true);
        h.d.engine.pf_mut().referenced = false;
        h.d.engine.pf_mut().calls.clear();
        h.d.handle(Event::AnchorTick);
        assert_eq!(h.d.engine.pf().calls[0], "load_main");
    }

    #[test]
    fn watchdog_reenable_persists_new_token_and_releases_old() {
        let mut h = harness(true);
        h.d.engine.pf_mut().referenced = true;
        h.d.engine.pf_mut().disabled = true;
        h.d.engine.pf_mut().calls.clear();
        for _ in 0..crate::engine::WATCH_CYCLE {
            h.d.handle(Event::AnchorTick);
        }
        assert_eq!(fs::read_to_string(h.dir.join("pf.token")).unwrap(), "1");
        let c = &h.d.engine.pf().calls;
        let en = c.iter().position(|x| x == "enable").unwrap();
        let rel = c.iter().position(|x| x == "release:42").unwrap();
        assert!(en < rel);
        // Uninstall now releases the new token.
        h.d.engine.pf_mut().calls.clear();
        h.d.handle_request(Request::Uninstall);
        assert!(h.d.engine.pf().calls.contains(&"release:1".to_string()));
    }

    #[test]
    fn token_write_failure_keeps_old_token_held() {
        let h = harness(false);
        let (mut e, tok) = start_engine(
            FakePf::default(),
            cfg(),
            IpStore::default(),
            1,
            "",
            Some("7"),
            &h.dir.join("missing-dir").join("pf.token"),
        )
        .unwrap();
        assert_eq!(tok, "1");
        assert!(!e.pf_mut().calls.contains(&"release:7".to_string()));
    }

    #[test]
    fn check_now_effect_carries_current_tunnel_and_result_flows_back() {
        let mut h = harness(true);
        full(&mut h);
        let job = h.jobs.try_recv().unwrap();
        assert_eq!(job.tunnel, tunnel());
        assert!(h.jobs.try_recv().is_err());
        h.d.handle(Event::Input(Input::CheckOk {
            tunnel: job.tunnel,
            trace: Trace {
                ip: "203.0.113.9".parse().unwrap(),
                loc: "GB".into(),
            },
        }));
        assert_eq!(h.d.engine.status().state, "allowed");
    }

    #[test]
    fn tunnel_change_and_enable_kick_the_resolver() {
        let mut h = harness(false);
        while h.kicks.try_recv().is_ok() {}
        full(&mut h);
        assert!(h.kicks.try_recv().is_ok());
        h.d.handle(Event::Input(Input::Tunnel(TunnelDetect::None)));
        assert!(h.kicks.try_recv().is_ok());
        h.d.handle_request(Request::SetEnabled { enabled: true });
        assert!(h.kicks.try_recv().is_ok());
        // Check results and turning off do not.
        h.d.handle_request(Request::SetEnabled { enabled: false });
        h.d.handle(Event::Input(Input::CheckFailed {
            tunnel: tunnel(),
            error: "timeout".into(),
        }));
        assert!(h.kicks.try_recv().is_err());
    }

    #[test]
    fn enabling_with_tunnel_dispatches_check() {
        let mut h = harness(false);
        full(&mut h);
        assert!(h.jobs.try_recv().is_err());
        h.d.handle_request(Request::SetEnabled { enabled: true });
        assert_eq!(h.jobs.try_recv().unwrap().tunnel, tunnel());
    }

    #[test]
    fn config_written_atomically_no_leftover_tmp() {
        let mut h = harness(false);
        h.d.handle_request(Request::SetEnabled { enabled: true });
        let saved: Config =
            serde_json::from_slice(&fs::read(h.dir.join("config.json")).unwrap()).unwrap();
        assert!(saved.enabled);
        let names: Vec<_> = fs::read_dir(&h.dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert!(names.iter().all(|n| !n.contains("tmp")), "{names:?}");
    }

    #[test]
    fn write_atomic_replaces_existing_and_sets_mode() {
        let h = harness(false);
        let p = h.dir.join("x.json");
        write_atomic(&p, b"one", 0o644).unwrap();
        write_atomic(&p, b"two", 0o644).unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"two");
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&p).unwrap().permissions().mode() & 0o777,
            0o644
        );
    }

    #[test]
    fn uninstall_releases_token_and_runs_hook() {
        let mut h = harness(true);
        h.d.engine.pf_mut().calls.clear();
        assert_eq!(h.d.handle_request(Request::Uninstall), Response::Ok);
        assert!(h.d.engine.pf().calls.contains(&"release:42".to_string()));
        assert!(h.removed.get());
    }

    #[test]
    fn no_pf_calls_after_uninstall() {
        let mut h = harness(true);
        h.d.handle_request(Request::Uninstall);
        h.d.engine.pf_mut().referenced = false;
        h.d.engine.pf_mut().calls.clear();
        h.d.handle(Event::AnchorTick);
        h.d.handle(Event::Input(Input::Tunnel(TunnelDetect::None)));
        h.d.handle(Event::Resolved {
            service: "chatgpt".into(),
            ips: vec!["1.2.3.4".parse().unwrap()],
        });
        let r = h.d.handle_request(Request::SetEnabled { enabled: true });
        assert!(matches!(r, Response::Error { .. }));
        let (tx, rx) = channel();
        h.d.handle(Event::Request(Request::Status, tx));
        assert!(matches!(rx.recv().unwrap(), Response::Error { .. }));
        assert!(h.d.engine.pf().calls.is_empty());
    }

    fn cfg() -> Config {
        Config {
            enabled: true,
            ..Default::default()
        }
    }

    #[test]
    fn missing_config_is_a_fresh_install() {
        let h = harness(false);
        let p = h.dir.join("config.json");
        let _ = fs::remove_file(&p);
        assert_eq!(load_config(&p), (Config::default(), None));
    }

    #[test]
    fn upgrade_drops_perplexity_without_enabling_spotify() {
        let h = harness(false);
        let p = h.dir.join("config.json");
        fs::write(&p, r#"{"services":["claude","perplexity","figma"]}"#).unwrap();
        let (c, err) = load_config(&p);
        assert_eq!(err, None);
        assert_eq!(c.services, ["claude", "figma"]);
    }

    #[test]
    fn partial_config_loads_with_defaults() {
        let h = harness(false);
        let p = h.dir.join("config.json");
        fs::write(&p, r#"{"enabled":false,"countries":["GB"]}"#).unwrap();
        let (c, err) = load_config(&p);
        assert_eq!(err, None);
        assert!(!c.enabled);
        assert_eq!(c.countries, ["GB"]);
    }

    #[test]
    fn corrupt_config_fails_closed_and_keeps_a_backup() {
        let h = harness(false);
        let p = h.dir.join("config.json");
        fs::write(&p, b"{\"enabled\": fal").unwrap();
        let (c, err) = load_config(&p);
        assert_eq!(c, Config::fail_closed());
        assert!(err.unwrap().contains("unreadable"));
        assert_eq!(
            fs::read(h.dir.join("config.json.corrupt")).unwrap(),
            b"{\"enabled\": fal"
        );
        // The fail-closed config is saved, so a restart stays on.
        let saved: Config = serde_json::from_slice(&fs::read(&p).unwrap()).unwrap();
        assert_eq!(saved, Config::fail_closed());
        assert_eq!(load_config(&p), (Config::fail_closed(), None));
    }

    #[test]
    fn config_error_shows_until_the_user_saves() {
        let mut h = harness(true);
        h.d.engine.config_error = Some("Settings were unreadable".into());
        let Response::Status(s) = h.d.handle_request(Request::Status) else {
            panic!()
        };
        assert_eq!(s.last_error.as_deref(), Some("Settings were unreadable"));
        h.d.handle_request(Request::SetCountries {
            codes: vec!["GB".into()],
        });
        let Response::Status(s) = h.d.handle_request(Request::Status) else {
            panic!()
        };
        assert_eq!(s.last_error, None);
    }

    #[test]
    fn old_token_released_only_after_new_enable() {
        let h = harness(false);
        let (mut e, tok) = start_engine(
            FakePf::default(),
            cfg(),
            IpStore::default(),
            1,
            "",
            Some("7"),
            &h.dir.join("pf.token"),
        )
        .unwrap();
        assert_eq!(tok, "1");
        let c = &e.pf_mut().calls;
        let en = c.iter().position(|x| x == "enable").unwrap();
        let rel = c.iter().position(|x| x == "release:7").unwrap();
        assert!(en < rel);
        assert_eq!(fs::read_to_string(h.dir.join("pf.token")).unwrap(), "1");
    }

    #[test]
    fn start_failure_keeps_old_token() {
        let h = harness(false);
        let pf = FakePf {
            fail_on: vec!["load_main".into()],
            ..Default::default()
        };
        let r = start_engine(
            pf,
            cfg(),
            IpStore::default(),
            1,
            "",
            Some("7"),
            &h.dir.join("pf.token"),
        );
        assert!(r.is_err());
        assert!(!h.dir.join("pf.token").exists());
    }
}
