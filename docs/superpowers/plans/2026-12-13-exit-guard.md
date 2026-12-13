# Exit Guard Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A macOS menu bar app that lets selected services (ChatGPT, Claude, …) reach the internet only through a VPN tunnel whose exit country is on an allowed list, cutting their connections instantly when that stops being true.

**Architecture:** Rust workspace with three parts. `exitguard-core` is pure logic (config, presets, trace parsing, tunnel parsing, pf rule text, state machine, IP store), fully unit-tested. `exitguardd` is a root LaunchDaemon that owns a pf anchor, watches the tunnel, checks the exit country via Cloudflare trace, resolves service hostnames, and serves a JSON-over-Unix-socket API. `exitguard-app` is a Tauri v2 menu bar app (popover UI + onboarding) that talks only to the daemon and installs it.

**Tech Stack:** Rust (stable, 1.100 installed via Homebrew), serde/serde_json, ipnet, libc; Tauri v2 (`tauri`, `tauri-plugin-positioner`, `tauri-plugin-autostart`), `librsvg` (icon export), Vite + TypeScript (no UI framework), `/sbin/pfctl`, `/usr/bin/curl`, `launchctl`, `osascript`.

**Spec:** `docs/superpowers/specs/2026-12-13-exit-guard-design.md`

## Global Constraints

- Repo root: `<repo root>` (rename of folder is out of scope). Existing prototype `src/main.rs` + root `Cargo.toml` move to `prototype/` in Task 1 and are not built.
- Never write to `/etc/pf.conf`. Main ruleset = on-disk `/etc/pf.conf` + `anchor "exitguard"`, loaded via `pfctl -f -`.
- pf anchor name `exitguard`; tables `<eg_v4>`, `<eg_v6>`.
- Paths: config `/Library/Application Support/ExitGuard/config.json`, IP store `/Library/Application Support/ExitGuard/ips.json`, pf token `/Library/Application Support/ExitGuard/pf.token`, socket `/var/run/exitguard.sock` (mode 0660, group `admin` gid 80), daemon `/Library/PrivilegedHelperTools/com.exitguard.daemon`, plist `/Library/LaunchDaemons/com.exitguard.daemon.plist`, launchd label `com.exitguard.daemon`. Bundle id `com.exitguard.app`.
- Trace URLs: `https://1.1.1.1/cdn-cgi/trace`, fallback `https://1.0.0.1/cdn-cgi/trace`; 3 s timeout; bound to the verified utun.
- Timings: tunnel poll 1 s, country check every `check_interval_s` (default 5), DNS resolve every 60 s, anchor watchdog 1 s, IP entries pruned after 30 days unseen, two consecutive check failures → BLOCKED.
- `loc` values `T1` and `XX` are never allowed.
- Fail closed everywhere: any unknown/failed state ⇒ BLOCKED rules (never DISABLED) unless the user switched protection off.
- Only network destination other than the user's own traffic: the Cloudflare trace URLs.
- UI: light + dark mode following system, SF Pro (`-apple-system`), macOS vibrancy (`popover` effect), popover ~360×560, no Dock icon.
- Distribution: `.dmg` only, ad-hoc signed, not notarized; no App Store, no Developer ID, no `SMAppService`.
- Polish: custom app icon (`.icns`, 16–1024 px), template tray icons @1x/@2x, drawn service marks, designed DMG window. All approved by the user in Task 11.

## Review Focus

1. Same utun name comes back after a reconnect but with a new local IP or server IP → must be treated as a tunnel change (BLOCKED + kill), not ignored. Test in Task 6.
2. Trace endpoint returns a captive-portal HTML page, empty body, CRLF line endings, or a body missing `loc=` → CheckFailed, never Allowed. Test in Task 3.
3. Daemon restarts with `enabled: true` saved and no tunnel yet → BLOCKED rules and the saved IPs are loaded before any check/resolve runs. Test in Task 8.
4. User removes the last allowed country (or the current one) while ALLOWED → BLOCKED + kill states immediately. Test in Task 6.
5. Custom domain input like `*.openai.com`, `https://chatgpt.com/`, `300.1.1.1`, blank lines and `# comments` → wildcard/URL/invalid lines rejected with line numbers, comments/blanks skipped, never passed to pfctl. Test in Task 1.

---

## File Structure

```
Cargo.toml                         workspace: crates/core, crates/daemon, app/src-tauri
prototype/                         old tray prototype (not in workspace)
crates/core/src/
  lib.rs                           mod declarations + re-exports
  config.rs                        Config, CustomEntry, parse_custom_list
  api.rs                           Request, Response, Status (socket protocol)
  services.rs                      Service presets
  countries.rs                     ISO 3166 list + flag emoji
  trace.rs                         Trace parsing, loc_allowed
  tunnel.rs                        TunnelDetect from netstat/ifconfig text
  rules.rs                         RuleSet → pf text, main_ruleset
  state.rs                         Guard, Input, Effects, Machine
  ipstore.rs                       IpStore (persisted service IPs)
crates/core/tests/fixtures/        netstat/ifconfig/trace samples
crates/daemon/src/
  main.rs                          startup order, event loop
  paths.rs                         constants above
  pf.rs                            Pf trait, PfCtl, FakePf (cfg(test))
  engine.rs                        Engine<P: Pf>: Machine + IpStore + Config → pf calls
  watch.rs                         tunnel poll thread, anchor watchdog
  checker.rs                       curl trace check
  resolver.rs                      hostname → IPs thread
  server.rs                        Unix socket server
crates/daemon/launchd/com.exitguard.daemon.plist
scripts/dev-install.sh             build + install daemon locally (root)
app/                               Tauri v2 app (Vite + TS)
  mockup/index.html                static clickable mockup (approval checkpoint)
  src/main.ts, src/api.ts, src/views/*.ts, src/styles.css
  src-tauri/src/{main.rs, client.rs, tray.rs, installer.rs, commands.rs}
  src-tauri/icons/tray-{allowed,blocked,disabled}.png (template images)
README.md
```

---

### Task 1: Workspace, git, config + API types

**Files:**
- Move: `src/main.rs` → `prototype/src/main.rs`, `Cargo.toml` → `prototype/Cargo.toml`, `Cargo.lock` → `prototype/Cargo.lock`
- Create: `Cargo.toml` (workspace, `members = ["crates/core"]` for now), `crates/core/Cargo.toml`, `crates/core/src/{lib.rs,config.rs,api.rs}`, `.gitignore` (`target/`, `node_modules/`, `app/dist/`)

**Interfaces:**
- Produces (crate `exitguard_core`):
  - `#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)] pub struct Config { pub enabled: bool, pub services: Vec<String>, pub custom: Vec<CustomEntry>, pub countries: Vec<String>, pub check_interval_s: u64 }`; `Default` = `{false, [], [], [], 5}`.
  - `#[serde(tag="kind", content="value")] pub enum CustomEntry { Host(String), Ip(IpAddr), Net(ipnet::IpNet) }`
  - `pub fn parse_custom_list(text: &str) -> (Vec<CustomEntry>, Vec<(usize, String)>)` — line numbers 1-based, errors are human strings.
  - `#[serde(tag="type", rename_all="snake_case")] pub enum Request { Status, SetEnabled{enabled: bool}, SetServices{ids: Vec<String>}, SetCustom{lines: String}, SetCountries{codes: Vec<String>}, Uninstall }`
  - `#[serde(tag="type", rename_all="snake_case")] pub enum Response { Status(Status), Ok, Error{message: String} }`
  - `pub struct Status { pub version: String, pub state: String /* "disabled"|"blocked"|"allowed" */, pub reason: Option<String>, pub ifname: Option<String>, pub exit_ip: Option<String>, pub loc: Option<String>, pub last_check_unix: Option<u64>, pub last_error: Option<String>, pub ip_counts: BTreeMap<String, usize>, pub config: Config, pub custom_errors: Vec<(usize, String)> }`

- [ ] **Step 1: `git init`, move prototype, create workspace and empty core crate (deps: serde+derive, serde_json, ipnet with serde feature). Run `cargo build` → compiles.**

- [ ] **Step 2: Write failing tests in `config.rs` / `api.rs`**

```rust
#[test] fn custom_parses_hosts_ips_cidrs() {
    let (ok, err) = parse_custom_list("chatgpt.com\n1.2.3.4\n10.0.0.0/8\n2606:4700::/32\n");
    assert!(err.is_empty());
    assert_eq!(ok, vec![CustomEntry::Host("chatgpt.com".into()),
        CustomEntry::Ip("1.2.3.4".parse().unwrap()),
        CustomEntry::Net("10.0.0.0/8".parse().unwrap()),
        CustomEntry::Net("2606:4700::/32".parse().unwrap())]);
}
#[test] fn custom_rejects_bad_lines_with_line_numbers() {   // Review Focus 5
    let (ok, err) = parse_custom_list("# mine\n\n*.openai.com\nhttps://chatgpt.com/\n300.1.1.1\n Claude.AI \n");
    assert_eq!(ok, vec![CustomEntry::Host("claude.ai".into())]);   // trimmed + lowercased
    assert_eq!(err.iter().map(|e| e.0).collect::<Vec<_>>(), vec![3, 4, 5]);
}
#[test] fn request_json_shape() {
    let r: Request = serde_json::from_str(r#"{"type":"set_countries","codes":["GB"]}"#).unwrap();
    assert_eq!(r, Request::SetCountries{codes: vec!["GB".into()]});
}
#[test] fn config_default_roundtrip() {
    let c = Config::default();
    assert_eq!(c.check_interval_s, 5);
    assert_eq!(serde_json::from_str::<Config>(&serde_json::to_string(&c).unwrap()).unwrap(), c);
}
```

- [ ] **Step 3: Run `cargo test -p exitguard-core` → FAIL (items not defined).**
- [ ] **Step 4: Implement.** Host rule: lowercase, labels `[a-z0-9-]`, at least one dot, no `*`, `/`, `:`; strings that parse as `IpAddr` win over host; an all-digits-and-dots string that is not a valid IP is an error.
- [ ] **Step 5: Run tests → PASS.**
- [ ] **Step 6: Commit** `git add -A && git commit -m "feat(core): workspace, config and socket API types"`

---

### Task 2: Service presets and country list

**Files:** Create `crates/core/src/services.rs`, `crates/core/src/countries.rs`

**Interfaces:**
- Produces:
  - `pub struct Service { pub id: &'static str, pub name: &'static str, pub hosts: &'static [&'static str], pub seeds: &'static [&'static str], pub note: Option<&'static str> }` (`Serialize`)
  - `pub fn presets() -> &'static [Service]`; `pub fn preset(id: &str) -> Option<&'static Service>`
  - `pub fn countries() -> &'static [(&'static str, &'static str)]` (ISO alpha-2, English name, sorted by name); `pub fn country_name(code: &str) -> Option<&'static str>`; `pub fn flag(code: &str) -> String` (regional indicator pair)

- [ ] **Step 1: Failing tests**

```rust
#[test] fn preset_ids() {
    let ids: Vec<_> = presets().iter().map(|s| s.id).collect();
    assert_eq!(ids, ["chatgpt", "claude", "gemini", "copilot", "perplexity", "grok"]);
}
#[test] fn chatgpt_hosts_from_spec() {
    let s = preset("chatgpt").unwrap();
    for h in ["chatgpt.com","chat.openai.com","openai.com","api.openai.com","auth.openai.com",
              "cdn.oaistatic.com","oaistatic.com","oaiusercontent.com","files.oaiusercontent.com",
              "ab.chatgpt.com","ios.chat.openai.com"] { assert!(s.hosts.contains(&h), "{h}"); }
}
#[test] fn gemini_has_shared_ip_note() { assert!(preset("gemini").unwrap().note.is_some()); }
#[test] fn every_seed_parses() {
    for s in presets() { for seed in s.seeds { assert!(seed.parse::<ipnet::IpNet>().is_ok() || seed.parse::<std::net::IpAddr>().is_ok(), "{seed}"); } }
}
#[test] fn countries_and_flags() {
    assert_eq!(country_name("GB"), Some("United Kingdom"));
    assert_eq!(flag("GB"), "🇬🇧");
    assert!(countries().len() >= 249);
}
```

- [ ] **Step 2: Run → FAIL.**
- [ ] **Step 3: Implement.** Hosts exactly as the spec's Config section lists them (claude: claude.ai, anthropic.com, api.anthropic.com, statsig.anthropic.com; gemini: gemini.google.com, generativelanguage.googleapis.com, aistudio.google.com, note "Shares IPs with other Google services"; copilot: copilot.microsoft.com, api.githubcopilot.com, githubcopilot.com; perplexity: perplexity.ai, www.perplexity.ai, api.perplexity.ai; grok: grok.com, x.ai, api.x.ai). Seeds: for chatgpt and claude, run `dig +short A`/`AAAA` for each host against `1.1.1.1` and paste the results (one-time, from the builder's machine); others empty.
- [ ] **Step 4: Run → PASS.**
- [ ] **Step 5: Commit** `feat(core): service presets and country list`

---

### Task 3: Cloudflare trace parsing

**Files:** Create `crates/core/src/trace.rs`, fixtures `crates/core/tests/fixtures/trace_ok.txt` (real body from `curl https://1.1.1.1/cdn-cgi/trace`), `trace_portal.html`

**Interfaces:**
- Produces: `#[derive(Clone, Debug, PartialEq)] pub struct Trace { pub ip: IpAddr, pub loc: String }`; `pub fn parse_trace(body: &str) -> Result<Trace, String>`; `pub fn loc_allowed(loc: &str, allowed: &[String]) -> bool`

- [ ] **Step 1: Failing tests**

```rust
#[test] fn parses_real_body() {
    let t = parse_trace(include_str!("../tests/fixtures/trace_ok.txt")).unwrap();
    assert_eq!(t.loc.len(), 2);
}
#[test] fn crlf_ok() {
    let t = parse_trace("fl=1\r\nip=203.0.113.7\r\nloc=GB\r\n").unwrap();
    assert_eq!(t, Trace { ip: "203.0.113.7".parse().unwrap(), loc: "GB".into() });
}
#[test] fn bad_bodies_fail() {   // Review Focus 2
    assert!(parse_trace("").is_err());
    assert!(parse_trace("ip=1.2.3.4\n").is_err());
    assert!(parse_trace("loc=GB\n").is_err());
    assert!(parse_trace(include_str!("../tests/fixtures/trace_portal.html")).is_err());
    assert!(parse_trace("ip=1.2.3.4\nloc=gbr\n").is_err());
}
#[test] fn loc_rules() {
    let a = vec!["GB".to_string()];
    assert!(loc_allowed("GB", &a));
    assert!(!loc_allowed("DE", &a));
    assert!(!loc_allowed("T1", &vec!["T1".into()]));
    assert!(!loc_allowed("XX", &vec!["XX".into()]));
    assert!(!loc_allowed("GB", &vec![]));
}
```

- [ ] **Step 2: Run → FAIL. Step 3: Implement** (`loc` must be exactly two ASCII uppercase letters). **Step 4: Run → PASS. Step 5: Commit** `feat(core): cloudflare trace parsing`

---

### Task 4: Tunnel detection from command output

**Files:** Create `crates/core/src/tunnel.rs`; fixtures `netstat_openvpn.txt`, `ifconfig_openvpn.txt` (capture with `netstat -rn -f inet` and `ifconfig` on this Mac with OpenVPN Connect up), `netstat_novpn.txt`, `netstat_split.txt` (hand-edit: remove `0/1`/`128.0/1`, keep a `10/8 … utun5` route), `netstat_default_utun.txt` (`default … utun7` instead of `0/1`).

**Interfaces:**
- Produces: `#[derive(Clone, Debug, PartialEq, Eq)] pub struct Tunnel { pub ifname: String, pub local_ip: Ipv4Addr, pub server_ip: Option<Ipv4Addr> }`; `#[derive(Clone, Debug, PartialEq)] pub enum TunnelDetect { None, SplitOnly(String), Full(Tunnel) }`; `pub fn detect_tunnel(netstat: &str, ifconfig: &str) -> TunnelDetect`

- [ ] **Step 1: Failing tests**

```rust
#[test] fn openvpn_full_tunnel() {
    assert_eq!(detect_tunnel(include_str!("../tests/fixtures/netstat_openvpn.txt"), include_str!("../tests/fixtures/ifconfig_openvpn.txt")),
        TunnelDetect::Full(Tunnel { ifname: "utun5".into(), local_ip: "172.31.77.36".parse().unwrap(), server_ip: Some("198.51.100.37".parse().unwrap()) }));
}
#[test] fn no_vpn() { assert_eq!(detect_tunnel(include_str!("../tests/fixtures/netstat_novpn.txt"), ""), TunnelDetect::None); }
#[test] fn split_only() { assert_eq!(detect_tunnel(include_str!("../tests/fixtures/netstat_split.txt"), include_str!("../tests/fixtures/ifconfig_openvpn.txt")), TunnelDetect::SplitOnly("utun5".into())); }
#[test] fn default_via_utun_without_server_route() {
    match detect_tunnel(include_str!("../tests/fixtures/netstat_default_utun.txt"), include_str!("../tests/fixtures/ifconfig_openvpn.txt")) {
        TunnelDetect::Full(t) => { assert_eq!(t.ifname, "utun7"); assert_eq!(t.server_ip, None); }
        other => panic!("{other:?}"),
    }
}
```

- [ ] **Step 2: Run → FAIL.**
- [ ] **Step 3: Implement.** Full = a `utun*` interface carries `0/1` (and `128.0/1`) or `default`. Server IP = a host route (flags contain `H`, destination a plain IPv4) whose interface is not `utun*` and not `lo0`; if several, the one whose gateway equals the physical default gateway. SplitOnly = any non-link-local route via `utun*` that is not a full tunnel (ignore routes Apple's own utun0–3 carry: only count an interface that has an `inet` address in ifconfig). `local_ip` from the `inet A --> B` line of that interface; if missing → None.
- [ ] **Step 4: Run → PASS. Step 5: Commit** `feat(core): tunnel detection`

---

### Task 5: pf rule text

**Files:** Create `crates/core/src/rules.rs`

**Interfaces:**
- Produces: `#[derive(Clone, Debug, PartialEq)] pub enum RuleSet { Empty, Blocked, Allowed { ifname: String } }`; `pub fn render(rs: &RuleSet) -> String`; `pub fn main_ruleset(pf_conf: &str) -> String`; `pub const ANCHOR: &str = "exitguard";`

- [ ] **Step 1: Failing tests (exact text pinned)**

```rust
const HDR: &str = "table <eg_v4> persist\ntable <eg_v6> persist\n";
#[test] fn empty() { assert_eq!(render(&RuleSet::Empty), HDR); }
#[test] fn blocked() { assert_eq!(render(&RuleSet::Blocked), format!("{HDR}block return out quick inet to <eg_v4>\nblock return out quick inet6 to <eg_v6>\n")); }
#[test] fn allowed() {
    assert_eq!(render(&RuleSet::Allowed { ifname: "utun5".into() }), format!("{HDR}\
block return out quick on ! utun5 inet to <eg_v4>\n\
block return out quick on ! utun5 inet6 to <eg_v6>\n\
pass out quick on utun5 inet to <eg_v4> keep state (if-bound)\n\
pass out quick on utun5 inet6 to <eg_v6> keep state (if-bound)\n"));
}
#[test] fn main_ruleset_appends_anchor_once() {
    let m = main_ruleset("scrub-anchor \"com.apple/*\"\nanchor \"com.apple/*\"\n");
    assert!(m.ends_with("anchor \"exitguard\"\n"));
    assert_eq!(main_ruleset(&m), m);   // idempotent
}
#[test] fn rejects_weird_ifname() { assert!(std::panic::catch_unwind(|| render(&RuleSet::Allowed { ifname: "en0; pass all".into() })).is_err()); }
```

- [ ] **Step 2: Run → FAIL. Step 3: Implement** (`ifname` must match `^utun[0-9]+$`, else panic — it only comes from `detect_tunnel`). **Step 4: PASS. Step 5: Commit** `feat(core): pf rule rendering`

---

### Task 6: Guard state machine

**Files:** Create `crates/core/src/state.rs`

**Interfaces:**
- Consumes: `Tunnel`, `TunnelDetect` (Task 4), `Trace`, `loc_allowed` (Task 3), `RuleSet` (Task 5)
- Produces:
  - `#[derive(Clone, Debug, PartialEq)] pub enum Guard { Disabled, Blocked { reason: String }, Allowed { tunnel: Tunnel, ip: IpAddr, loc: String } }`
  - `pub enum Input { SetEnabled(bool), Tunnel(TunnelDetect), CheckOk(Trace), CheckFailed(String), Countries(Vec<String>) }`
  - `#[derive(Debug, Default, PartialEq)] pub struct Effects { pub rules: Option<RuleSet>, pub kill_states: bool, pub check_now: bool }`
  - `pub struct Machine` with `pub fn new(enabled: bool, countries: Vec<String>) -> Self` (starts `Blocked{"starting"}` if enabled, else `Disabled`; emits nothing), `pub fn startup_effects(&self) -> Effects` (rules for current guard), `pub fn step(&mut self, input: Input) -> Effects`, `pub fn guard(&self) -> &Guard`, `pub fn tunnel(&self) -> Option<&Tunnel>`

- [ ] **Step 1: Failing tests** (helpers `t(if, ip, srv)` builds a Tunnel, `tr(ip, loc)` builds a Trace)

```rust
#[test] fn verified_tunnel_allows() {
    let mut m = Machine::new(true, vec!["GB".into()]);
    let e = m.step(Input::Tunnel(TunnelDetect::Full(t("utun5","172.31.77.36",Some("198.51.100.37")))));
    assert_eq!(e, Effects { rules: Some(RuleSet::Blocked), kill_states: true, check_now: true });
    let e = m.step(Input::CheckOk(tr("203.0.113.7","GB")));
    assert_eq!(e.rules, Some(RuleSet::Allowed { ifname: "utun5".into() }));
    assert!(matches!(m.guard(), Guard::Allowed{..}));
}
#[test] fn disallowed_country_blocks() { /* tunnel + CheckOk(DE) with countries [GB] → guard Blocked, rules Blocked, kill_states true */ }
#[test] fn same_name_new_local_ip_is_a_change() {   // Review Focus 1
    // reach Allowed on utun5/172.31.77.36, then Tunnel(Full utun5/172.31.77.99)
    // → rules Some(Blocked), kill_states true, check_now true, guard Blocked
}
#[test] fn same_tunnel_repeated_is_noop() { /* Allowed, then identical Tunnel input → Effects::default() */ }
#[test] fn exit_ip_change_same_country_kills_but_stays_allowed() { /* Allowed ip A GB, CheckOk(ip B, GB) → rules None, kill_states true, guard Allowed with ip B */ }
#[test] fn two_failures_block() { /* Allowed; CheckFailed → check_now true, still Allowed; CheckFailed again → Blocked + kill */ }
#[test] fn removing_country_blocks_now() {   // Review Focus 4
    // Allowed GB; Countries(vec![]) → rules Some(Blocked), kill_states true; Countries(["GB"]) → check_now true
}
#[test] fn split_tunnel_stays_blocked() { /* Tunnel(SplitOnly) → guard Blocked{reason contains "does not route all traffic"} */ }
#[test] fn disable_and_enable() {
    // SetEnabled(false) from Allowed → rules Some(Empty), guard Disabled, kill_states false
    // SetEnabled(true) → rules Some(Blocked), check_now true
}
#[test] fn disabled_ignores_inputs() { /* Disabled + CheckOk → Effects::default() */ }
```

- [ ] **Step 2: Run → FAIL.**
- [ ] **Step 3: Implement.** Rules for transitions: entering Blocked from Allowed ⇒ `kill_states: true`; any tunnel identity change (whole `Tunnel` struct differs, or detect kind changes) ⇒ Blocked + kill + check_now; CheckOk only counts if a Full tunnel is known; reasons are user-facing strings: "No VPN connected", "VPN does not route all traffic", "Checking exit country…", "Exit country DE is not allowed", "Country check failed: …", "starting".
- [ ] **Step 4: PASS. Step 5: Commit** `feat(core): guard state machine`

---

### Task 7: IP store

**Files:** Create `crates/core/src/ipstore.rs`

**Interfaces:**
- Produces: `#[derive(Serialize, Deserialize, Default, Debug, PartialEq)] pub struct IpStore { entries: BTreeMap<String /*service id or "custom"*/, BTreeMap<IpNet /*host = /32 or /128*/, u64 /*last_seen_unix*/>> }` with:
  - `pub fn insert(&mut self, service: &str, ip: IpAddr, now: u64) -> bool` (true if new; always updates last_seen)
  - `pub fn prune(&mut self, now: u64)` (drops entries older than 30 days = 2_592_000 s; never prunes seeds or `"custom"`)
  - `pub fn seed(&mut self, now: u64)` (adds every preset's seeds, CIDRs kept as CIDRs)
  - `pub fn set_custom(&mut self, nets: Vec<IpNet>)` (replaces the `"custom"` literal entries; resolved custom hosts are inserted under `"custom"` too)
  - `pub fn tables(&self, services: &[String]) -> (Vec<String>, Vec<String>)` (v4, v6; sorted, deduped, `"custom"` always included, rendered `a.b.c.d/32`, `x::/128`, or the CIDR)
  - `pub fn counts(&self) -> BTreeMap<String, usize>`

- [ ] **Step 1: Failing tests**

```rust
#[test] fn insert_and_tables_filter_by_service() {
    let mut s = IpStore::default();
    s.insert("chatgpt", "104.18.32.47".parse().unwrap(), 100);
    s.insert("claude", "160.79.104.10".parse().unwrap(), 100);
    s.insert("chatgpt", "2606:4700::6812:202f".parse().unwrap(), 100);
    let (v4, v6) = s.tables(&["chatgpt".into()]);
    assert_eq!(v4, vec!["104.18.32.47/32"]);
    assert_eq!(v6, vec!["2606:4700::6812:202f/128"]);
}
#[test] fn insert_reports_new() { /* first insert true, same ip again false (but updates last_seen) */ }
#[test] fn prune_30_days() { /* insert at 0, prune(2_592_001) → empty; insert at 10, prune(2_592_001) → kept */ }
#[test] fn custom_always_included() { /* set_custom(["10.0.0.0/8"]) ; tables(&[]) → v4 == ["10.0.0.0/8"] */ }
#[test] fn json_roundtrip() { /* serde_json round trip equal */ }
```

- [ ] **Step 2: FAIL. Step 3: Implement. Step 4: PASS. Step 5: Commit** `feat(core): persisted ip store`

---

### Task 8: Daemon pf layer and engine

**Files:** Create `crates/daemon/Cargo.toml` (bin `exitguardd`, deps: exitguard-core, serde_json, libc), `crates/daemon/src/{main.rs (stub), paths.rs, pf.rs, engine.rs}`; add to workspace members.

**Interfaces:**
- Consumes: everything in core.
- Produces:
  - `pub trait Pf { fn load_main(&mut self, text: &str) -> Result<(), String>; fn enable(&mut self) -> Result<String, String>; fn release(&mut self, token: &str) -> Result<(), String>; fn load_anchor(&mut self, text: &str) -> Result<(), String>; fn replace_table(&mut self, table: &str, addrs: &[String]) -> Result<(), String>; fn kill_states_to(&mut self, addr: &str) -> Result<(), String>; fn anchor_referenced(&mut self) -> Result<bool, String>; }`
  - `pub struct PfCtl;` shells `/sbin/pfctl`: `-f -` (stdin), `-E` (parse `Token : N`), `-X N`, `-a exitguard -f -`, `-a exitguard -t T -T replace -f <tmpfile>` (empty list → `-T flush`), `-k 0.0.0.0/0 -k ADDR` or `-k ::/0 -k ADDR` (strip `/32`/`/128`; for a CIDR entry use the CIDR), `-sr` contains `anchor "exitguard"`.
  - `#[cfg(test)] pub struct FakePf { pub calls: Vec<String>, pub referenced: bool }`
  - `pub struct Engine<P: Pf> { pub machine: Machine, pub store: IpStore, pub config: Config, pf: P, current: RuleSet }` with `pub fn start(pf: P, config: Config, store: IpStore, now: u64) -> Result<Self, String>`, `pub fn input(&mut self, i: Input) -> Effects` (applies and returns effects so caller can trigger a check), `pub fn ips_changed(&mut self)` (re-push tables), `pub fn set_services(&mut self, ids: Vec<String>)`, `pub fn set_custom(&mut self, entries: Vec<CustomEntry>)`, `pub fn status(&self) -> Status`, `pub fn ensure_anchor(&mut self) -> bool /*re-applied?*/`, `pub fn uninstall(&mut self, token: Option<&str>)`.

- [ ] **Step 1: Failing tests (FakePf records e.g. `"load_main"`, `"load_anchor:blocked"`, `"table:eg_v4:104.18.32.47/32"`, `"kill:104.18.32.47/32"`)**

```rust
#[test] fn startup_order_tables_then_blocked_rules_before_anything_else() {   // Review Focus 3
    let mut store = IpStore::default(); store.insert("chatgpt", "104.18.32.47".parse().unwrap(), 1);
    let cfg = Config { enabled: true, services: vec!["chatgpt".into()], countries: vec!["GB".into()], ..Default::default() };
    let e = Engine::start(FakePf::default(), cfg, store, 1).unwrap();
    assert_eq!(&e.pf().calls[..4], ["load_main", "load_anchor:blocked", "table:eg_v4:104.18.32.47/32", "table:eg_v6:"]);
}
#[test] fn block_rules_load_before_kills() {
    // start enabled, Input::Tunnel(full) , CheckOk(GB) → Allowed; then Input::Tunnel(None)
    // assert the last calls are: load_anchor:blocked, table…, table…, then kill:104.18.32.47/32 (kills after rules)
}
#[test] fn disabled_start_loads_empty_anchor() { /* enabled false → load_anchor:empty */ }
#[test] fn deselecting_service_shrinks_table() { /* set_services([]) → table:eg_v4: (empty) */ }
#[test] fn anchor_watchdog_reapplies() { /* fake.referenced = false; ensure_anchor() == true; calls contain load_main again then current rules + tables */ }
#[test] fn status_reflects_guard() { /* after Allowed: state "allowed", ifname Some("utun5"), loc Some("GB") */ }
```

- [ ] **Step 2: FAIL. Step 3: Implement** (every `load_anchor` is followed by both `replace_table` calls, because reloading an anchor may reset its tables; kills only for entries in the tables of the selected services). **Step 4: PASS. Step 5: Commit** `feat(daemon): pf layer and engine`

---

### Task 9: Daemon I/O threads

**Files:** Create `crates/daemon/src/{watch.rs, checker.rs, resolver.rs}`

**Interfaces:**
- Produces (all feed one `std::sync::mpsc::Sender<Event>` defined in `main.rs` as `pub enum Event { Input(Input), Resolved { service: String, ips: Vec<IpAddr> }, AnchorTick, Request(Request, Sender<Response>), CheckNow }`):
  - `pub fn spawn_tunnel_watch(tx: Sender<Event>)` — every 1 s runs `netstat -rn -f inet` + `ifconfig`, calls `detect_tunnel`, sends `Input::Tunnel` only when the result differs from the last one; also sends `Event::AnchorTick` each second.
  - `pub fn check(ifname: &str) -> Result<Trace, String>` — `/usr/bin/curl --interface <ifname> -sS -m 3 https://1.1.1.1/cdn-cgi/trace`, on failure same with `1.0.0.1`; parse with `parse_trace`.
  - `pub fn spawn_checker(tx: Sender<Event>, rx: Receiver<CheckJob>)` where `pub struct CheckJob { pub ifname: String }`; the main loop sends a job on `check_now` and every `check_interval_s` while a Full tunnel exists; result returns as `Input::CheckOk`/`Input::CheckFailed`.
  - `pub fn resolve_host(host: &str) -> Vec<IpAddr>` via `(host, 443).to_socket_addrs()`; `pub fn spawn_resolver(tx: Sender<Event>, services: Arc<Mutex<Vec<(String, Vec<String>)>>>)` every 60 s plus on demand through a `Sender<()>` it returns.

- Resolver host list = hosts of selected presets plus `("custom", <Host entries from config.custom>)`; rebuilt by the main loop whenever services or custom change.

- [ ] **Step 1: Failing tests** (trace parsing is covered in core; these cover the I/O glue):

```rust
#[test] #[ignore] fn live_check_through_tunnel() {   // run with: cargo test -p exitguardd -- --ignored  (VPN up)
    let t = check(&std::env::var("EG_IF").unwrap_or("utun5".into())).unwrap();
    assert_eq!(t.loc.len(), 2);
}
#[test] fn resolve_localhost() { assert!(resolve_host("localhost").iter().any(|ip| ip.is_loopback())); }
```

- [ ] **Step 2: Run `cargo test -p exitguardd` → FAIL (missing fns). Step 3: Implement. Step 4: `cargo test -p exitguardd` PASS and `EG_IF=utun5 cargo test -p exitguardd -- --ignored` PASS with VPN up (prints GB). Step 5: Commit** `feat(daemon): tunnel watch, country check, resolver`

---

### Task 10: Socket server, main loop, launchd, dev install

**Files:** Create `crates/daemon/src/server.rs`; finish `crates/daemon/src/main.rs`; create `crates/daemon/launchd/com.exitguard.daemon.plist`, `scripts/dev-install.sh`

**Interfaces:**
- Produces: socket protocol from Task 1 (`Request`/`Response`, one JSON object per line, one request per connection is fine); `exitguardd` binary; plist with `Label=com.exitguard.daemon`, `Program=/Library/PrivilegedHelperTools/com.exitguard.daemon`, `RunAtLoad=true`, `KeepAlive=true`, stdout/stderr to `/var/log/exitguard.log`.
- `main` order (spec "Persistence"): create data dir (0755 root) → read config (default if missing) → read ips.json, `prune`, `seed` → `pfctl -X` old token from `pf.token` if present → `Engine::start` → `enable()` and write new token → bind socket (remove stale, chmod 0660, chown 0:80) → spawn watch/checker/resolver → event loop. Every config change and every new IP writes its file atomically (write tmp + rename). `Uninstall`: engine.uninstall (load `/etc/pf.conf`, release token), delete data dir, socket, plist, binary, then `launchctl bootout system/com.exitguard.daemon`.
- Peer check: accept only if peer uid is 0 or a member of group 80 (`libc::getpeereid` + `getgrouplist`).

- [ ] **Step 1: Write `scripts/dev-install.sh`**: `cargo build --release -p exitguardd`, then with sudo copy binary + plist to the paths above, `launchctl bootout` (ignore error) then `launchctl bootstrap system <plist>`.
- [ ] **Step 2: Run it (`sudo ./scripts/dev-install.sh`) → `sudo launchctl print system/com.exitguard.daemon` shows `state = running`.**
- [ ] **Step 3: Smoke test via socket**

Run: `echo '{"type":"status"}' | nc -U /var/run/exitguard.sock`
Expected: JSON with `"state":"disabled"`.
Run: `echo '{"type":"set_services","ids":["chatgpt"]}' | nc -U /var/run/exitguard.sock; echo '{"type":"set_countries","codes":["GB"]}' | nc -U …; echo '{"type":"set_enabled","enabled":true}' | nc -U …`, wait 6 s, status again.
Expected: `"state":"allowed"`, `"loc":"GB"`; `sudo pfctl -a exitguard -sr` shows the Allowed rules; `sudo pfctl -a exitguard -t eg_v4 -T show` lists IPs.
- [ ] **Step 4: Kill test** — `curl -m 60 -o /dev/null https://speed.cloudflare.com/__down?bytes=500000000 --resolve speed.cloudflare.com:443:<one chatgpt IP>`… simpler: `while true; do curl -s -o /dev/null -w '%{http_code}\n' https://chatgpt.com; done` then quit OpenVPN Connect. Expected: output switches to `000` (connection error) within ~1 s; `curl https://example.com` still works.
- [ ] **Step 5: Uninstall test** — `echo '{"type":"uninstall"}' | nc -U …` → `sudo pfctl -sr` has no `exitguard`; files gone.
- [ ] **Step 6: Commit** `feat(daemon): socket server, launchd plist, dev install`

---

### Task 11: UI mockup — user approval checkpoint

**Files:** Create `app/mockup/index.html` (single self-contained file, no build).

- [ ] **Step 1: Build a clickable static mockup** of: popover in four states (Protected/GB, Blocked "Exit country DE is not allowed", Blocked "No VPN connected", Off), services list with toggles + Gemini note, custom domains editor with one invalid line highlighted, country chips + searchable add list with flags, settings sheet, and the 4 onboarding steps. Use spec layout; light/dark via `prefers-color-scheme`; 360×560 frame on a blurred desktop background to imitate vibrancy. Service logos as simple monochrome SVG marks (no third-party trademark files copied in).
- [ ] **Step 1b: Add to the same mockup page:** the app icon (SVG, shown at 1024, 128, 32, 16 px on light and dark), the three tray icons at real menu bar size on light/dark bars, and the DMG window (background art, app icon, Applications arrow, "First open: System Settings → Privacy & Security → Open Anyway" hint).
- [ ] **Step 2: Open it for the user** (`open app/mockup/index.html`) and **stop until the user approves or requests changes**. Apply changes to the mockup only. The approved mockup is the visual source of truth for Tasks 13–14.
- [ ] **Step 3: Commit** `docs(app): approved UI mockup`

---

### Task 12: Tauri app shell — tray, popover, daemon client

**Files:** Create `app/` via `npm create tauri-app@latest app -- --template vanilla-ts --manager npm` (Tauri v2); install CLI with `cargo install tauri-cli --version "^2"`; add `app/src-tauri` to workspace members. Create `app/src-tauri/src/{client.rs, tray.rs, commands.rs}`; icons `app/src-tauri/icons/tray-{allowed,blocked,disabled}.png` (+@2x).

**Interfaces:**
- Consumes: `exitguard_core::{Request, Response, Status, presets, countries, flag, parse_custom_list}`.
- Produces:
  - `client::request(req: &Request) -> Result<Response, String>` (connect `/var/run/exitguard.sock`, 2 s timeout; `Err("helper_not_running")` when the socket is missing or refuses).
  - Tauri commands (all `async`, return `Result<T, String>`): `status() -> Status`, `presets() -> Vec<Service>`, `countries() -> Vec<(String, String, String /*flag*/)>`, `set_enabled(enabled: bool)`, `set_services(ids: Vec<String>)`, `set_custom(lines: String) -> Vec<(usize, String)>` (validates locally first; sends only if no errors), `set_countries(codes: Vec<String>)`.
  - Event `status` emitted to the window every 1 s with the latest `Status` (or `{ "helper": "missing" }`), and tray icon swapped by `state` (template images: shield-check = allowed, shield-exclamation = blocked, shield-outline = disabled; my call: template icons cannot carry colour, so state is shown by shape).
- Window config (`tauri.conf.json`): label `main`, 360×560, `decorations: false`, `transparent: true`, `resizable: false`, `visible: false`, `alwaysOnTop: true`, `skipTaskbar: true`, `windowEffects: { effects: ["popover"], state: "active", radius: 12 }`, `macOSPrivateApi: true`; app `ActivationPolicy::Accessory`. Tray left-click toggles window positioned with `tauri-plugin-positioner` `Position::TrayBottomCenter`; window hides on `Focused(false)`.

- [ ] **Step 1: Failing unit test in `client.rs`**

```rust
#[test] fn missing_socket_is_helper_not_running() {
    assert_eq!(request_at("/tmp/definitely-missing.sock", &Request::Status).unwrap_err(), "helper_not_running");
}
```
(`request` calls `request_at(SOCKET_PATH, req)`.)
- [ ] **Step 2: FAIL. Step 3: Implement client, commands, tray, window config. Step 4: test PASS; `cd app && cargo tauri dev` → shield in menu bar, click opens an empty vibrancy popover under it, clicking elsewhere hides it, no Dock icon.**
- [ ] **Step 5: Commit** `feat(app): tauri shell with tray popover and daemon client`

---

### Task 13: Main popover UI

**Files:** Create `app/src/api.ts` (typed wrappers for the commands + `onStatus(cb)`), `app/src/views/{status.ts, services.ts, custom.ts, countries.ts, settings.ts}`, `app/src/styles.css`; modify `app/src/main.ts`, `app/index.html`.

**Interfaces:**
- Consumes: Task 12 commands/event; approved mockup (Task 11).
- Produces: `export function render(root: HTMLElement, status: Status, data: { presets: Service[]; countries: Country[] }): void` per view; `main.ts` re-renders on each `status` event without losing focus/scroll (update in place, keyed by element ids).

- [ ] **Step 1: Implement views to match the mockup.** Behaviour pinned by spec: power button toggles `set_enabled`; service toggle calls `set_services` with the full new list; custom editor validates on input via `set_custom` and shows returned line errors inline, Save disabled while errors exist; country chips remove with ✕, Add opens search (name or ISO code) with flags, current exit country shown first with "current" badge; status card shows state, reason, exit flag+country, IP, utun, "checked Ns ago"; helper missing ⇒ whole panel replaced by "Helper not running — Reinstall" (Task 14 wires the button).
- [ ] **Step 2: Manual check with daemon installed (Task 10) and `cargo tauri dev`:** toggle ChatGPT off/on and see `ip_counts` change; set countries to DE only → card turns red within 5 s with "Exit country GB is not allowed"; back to GB → green; dark mode switch in System Settings → panel follows.
- [ ] **Step 3: Commit** `feat(app): popover UI`

---

### Task 14: Onboarding, helper install/uninstall, launch at login

**Files:** Create `app/src-tauri/src/installer.rs`, `app/src/views/onboarding.ts`; modify `commands.rs`, `tauri.conf.json` (bundle `macOS.files`: `"MacOS/exitguardd": "../../target/release/exitguardd"`, `"Library/LaunchDaemons/com.exitguard.daemon.plist": "../../crates/daemon/launchd/com.exitguard.daemon.plist"`; `build.beforeBuildCommand` also runs `cargo build --release -p exitguardd`).

**Interfaces:**
- Produces:
  - `pub enum HelperState { Missing, Running { version: String }, Outdated { version: String } }`
  - `pub trait HelperInstaller { fn state(&self) -> HelperState; fn install(&self) -> Result<(), String>; fn uninstall(&self) -> Result<(), String>; }`
  - `pub struct ScriptInstaller { pub bundle_daemon: PathBuf, pub bundle_plist: PathBuf }` — one `osascript … with administrator privileges` running: `launchctl bootout system/com.exitguard.daemon 2>/dev/null; mkdir -p /Library/PrivilegedHelperTools && cp <daemon> /Library/PrivilegedHelperTools/com.exitguard.daemon && chmod 755 … && chown root:wheel … && cp <plist> /Library/LaunchDaemons/ && chown root:wheel … && chmod 644 … && launchctl bootstrap system /Library/LaunchDaemons/com.exitguard.daemon.plist`. Paths are shell-quoted. Uninstall = socket `Uninstall` request, falling back to an admin script that boots out and deletes files and runs `pfctl -f /etc/pf.conf`.
  - Commands: `helper_state() -> HelperState`, `install_helper()`, `uninstall_helper()`, `set_autostart(on: bool)`, `autostart() -> bool` (`tauri-plugin-autostart`, `MacosLauncher::LaunchAgent` — my call instead of `SMAppService.mainApp`: works unsigned and identical for users).
  - Version rule: `Outdated` when `Status.version != env!("CARGO_PKG_VERSION")`; app then shows "Update helper" (same install flow) before anything else.

- [ ] **Step 1: Failing test**

```rust
#[test] fn install_script_quotes_paths() {
    let s = ScriptInstaller { bundle_daemon: "/Applications/Exit Guard.app/Contents/MacOS/exitguardd".into(), bundle_plist: "/x/y.plist".into() }.install_script();
    assert!(s.contains("'/Applications/Exit Guard.app/Contents/MacOS/exitguardd'"));
    assert!(s.contains("launchctl bootstrap system /Library/LaunchDaemons/com.exitguard.daemon.plist"));
}
#[test] fn outdated_when_version_differs() { assert!(matches!(helper_state_from(Ok(status_with_version("0.0.1")), "0.1.0"), HelperState::Outdated{..})); }
```
- [ ] **Step 2: FAIL. Step 3: Implement installer + onboarding view** (shown when helper is Missing or config has no countries): Welcome → Services → Countries (pre-select `loc` from a one-off unbound trace made by the app with `curl -m 3 https://1.1.1.1/cdn-cgi/trace` if VPN detected) → Install helper ("You'll be asked for your Mac password once") → "You're protected" summary with current state. Settings view gets Launch at login toggle, Check interval (3/5/10 s), Uninstall (confirm dialog in-panel).
- [ ] **Step 4: PASS; manual: uninstall dev helper (`sudo launchctl bootout system/com.exitguard.daemon`), `cargo tauri build --bundles app`, open the built `.app` from `target/release/bundle/macos/` → onboarding appears, install succeeds with one prompt, panel goes green.**
- [ ] **Step 5: Commit** `feat(app): onboarding, helper installer, launch at login`

---

### Task 15: Icons, DMG and README

**Files:** Create `app/design/app-icon.svg`, `app/design/tray-*.svg`, `app/design/dmg-background.svg` (from the approved mockup); generated `app/src-tauri/icons/*` (via `cargo tauri icon app/design/app-icon-1024.png`), `app/src-tauri/icons/tray-{allowed,blocked,disabled}{,@2x}.png`, `app/dmg/background.png` (+@2x, 660×400); modify `tauri.conf.json` (`bundle.icon`, `bundle.macOS.dmg.background`, `windowSize {660,400}`, `appPosition {180,220}`, `applicationFolderPosition {480,220}`, `bundle.macOS.signingIdentity: "-"` for ad-hoc); create `README.md`.

- [ ] **Step 1: Export icons** (`rsvg-convert` or `qlmanage`/`sips` from Homebrew `librsvg`) and run `cargo tauri icon`. Check: `iconutil`-generated `icon.icns` contains 16…1024 sizes (`iconutil -c iconset icons/icon.icns -o /tmp/x.iconset && ls /tmp/x.iconset` lists 10 files).
- [ ] **Step 2: `cargo tauri build --bundles dmg`** → `ExitGuard_<ver>_aarch64.dmg`. Open it: window 660×400, custom background, app icon left, Applications right, volume icon is the app icon. `codesign -dv ExitGuard.app` shows `Signature=adhoc`.
- [ ] **Step 3: Fresh-user install test:** copy the DMG via AirDrop or download it (so it gets the quarantine flag; or `xattr -w com.apple.quarantine "0081;$(printf %x $(date +%s));Safari;" file.dmg`), drag to Applications, open → macOS blocks it → System Settings → Privacy & Security → Open Anyway → onboarding appears; install helper with one password prompt; panel goes green.
- [ ] **Step 4: README:** what it does (one paragraph + screenshot), install from DMG with the Open Anyway steps (screenshot), how it works (pf anchor, Cloudflare trace, fail closed), known limitations verbatim from spec (unseen IPs incl. browser Secure DNS — set it to system DNS; Cloudflare shared IPs; full-tunnel VPNs only; not tamper-proof), uninstall, build from source, credit line for vpn-kill-switch/killswitch only if its text/code was reused. `LICENSE` left as a TODO for the user's choice.
- [ ] **Step 5: Commit** `feat: app icons, designed dmg, readme`

---

### Task 16: End-to-end acceptance on this Mac

- [ ] **Step 1: Run the spec's manual test list (Testing §1–6) with the DMG-installed app and OpenVPN Connect (UK).** Record pass/fail per item in `docs/superpowers/plans/2026-12-13-exit-guard-results.md`, including measured cut-off time for §2 (`while true; do date +%T.%N; curl -s -o /dev/null -w '%{http_code}\n' -m 2 https://api.openai.com/v1/models; done` while quitting the VPN).
- [ ] **Step 2: Extra checks:** browser with Secure DNS on vs off (document observed behaviour); Wi-Fi off/on while VPN reconnects; sleep/wake; another pf user (`sudo pfctl -f /etc/pf.conf`) → status shows "pf was reset by another program" and rules are back within 1 s.
- [ ] **Step 3: Commit results** `test: end-to-end acceptance results`
