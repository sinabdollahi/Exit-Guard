# Exit Guard: per-service, per-country VPN kill switch for macOS

Working name "Exit Guard". Date: 2026-12-13. Status: design, awaiting approval.

## Intent

The user runs OpenVPN (OpenVPN Connect) on macOS to reach services such as ChatGPT
and Claude from an allowed country (today: UK). If the VPN drops, reconnects
elsewhere, or its exit moves to another country (e.g. UK to Germany), requests to
those services must stop at once: in-flight connections cut, new ones refused.
Nothing else on the Mac should be affected; normal browsing keeps working on the
real connection.

It replaces the current prototype (a menu bar wrapper around the third-party
`killswitch` CLI) with a self-contained app the user can later release publicly.

## Goals

1. **Per-service protection.** User ticks services (presets: ChatGPT/OpenAI,
   Claude/Anthropic, Gemini, Copilot, Perplexity, Grok, plus custom domains/IPs).
   Traffic to ticked services may only leave through a *verified* VPN tunnel.
2. **Allowed countries.** User picks one or more exit countries. A tunnel is
   verified only while its exit country (as Cloudflare sees it) is in that set.
3. **Instant cut on tunnel change.** Tunnel down, new tunnel, or new VPN server:
   protected traffic blocked and its open connections killed within ~1 s, before
   any recheck.
4. **Fast cut on silent exit change.** Exit IP/country changes without a
   reconnect: caught by periodic check, gap at most the check interval (5 s).
5. **Fail closed.** Unknown state, failed check, timeout, daemon just started,
   no VPN: protected services blocked.
6. **Fast failure for apps.** Blocked connections get rejected (TCP RST / ICMP
   unreachable), not silently dropped, so clients error out immediately instead of
   hanging.
7. **No dependency on `vpn-kill-switch/killswitch`.** Generate and load our own
   pf rules.
8. **Releasable.** No hardcoded IPs, paths or countries; works with any VPN that
   creates a `utun` interface (OpenVPN, WireGuard, IKEv2 clients).

## Non-goals (v1)

- Whole-machine kill switch (old "mode B"). Only selected services are guarded.
- Per-application rules (e.g. "Safari only"). pf cannot see apps; that needs the
  Network Extension framework, a different product.
- Letting protected services use the real connection when the real IP is already
  in an allowed country. v1 requires a VPN tunnel.
- Mac App Store, Apple Developer ID signing and notarization (user decision:
  not needed). Distribution is a `.dmg` only. Auto-update and Homebrew cask
  later.
- Windows/Linux.

## Anti-goals (failure even if it "works")

- Any window, however short, where a protected request leaves via the real
  interface after a tunnel change.
- Breaking the rest of the user's networking, or leaving pf in a broken state
  after quit, crash or uninstall.
- Editing `/etc/pf.conf` on disk.
- Sending the user's data anywhere except the Cloudflare trace endpoint.

## Constraints and facts

- pf matches IPs, ports, protocols, interfaces; not hostnames or apps. Services
  are mapped to IPs by DNS resolution.
- ChatGPT and Claude are behind Cloudflare: IPs rotate and are shared with other
  sites. Consequence (accepted, documented to users): while a service is
  blocked, other sites sharing those Cloudflare IPs are blocked on the real
  interface too.
- Changing pf rules needs root, and the block on tunnel change must happen with
  no user present. So a root daemon is required; a GUI alone cannot do it.
- Cloudflare trace (`https://1.1.1.1/cdn-cgi/trace`, fallback
  `https://1.0.0.1/cdn-cgi/trace`) returns `ip=` and `loc=` (ISO country). It
  geolocates the client IP, so its answer equals what ChatGPT/Claude (also
  Cloudflare) see for the same exit IP.
- macOS's stock `/etc/pf.conf` loads Apple anchors; other tools may also use pf.
- Machine today: macOS (Apple Silicon), Homebrew, Rust 1.100, OpenVPN Connect,
  tunnel on `utun5`, server 198.51.100.37. These are test facts, not config.

## Approaches considered

**Country detection**
1. *Cloudflare trace through the tunnel* — chosen. No DB, no account, cheap to
   poll every 5 s, matches what Cloudflare-fronted services see.
2. Offline GeoIP DB (DB-IP Lite / GeoLite2) — still needs an online exit-IP
   lookup, ~10 MB, monthly updates, sometimes wrong. Rejected.
3. Third-party IP APIs (ip-api, ipinfo) — rate limits, keys, commercial-use
   terms. Rejected.

Note (my call, changed from discussion): the check always uses `1.1.1.1`, not
`chatgpt.com/cdn-cgi/trace`. Service hosts are in the blocked table, so checking
them would need a pf exemption for the daemon; `1.1.1.1` gives the same `loc`
for the same exit IP with no exemption.

**Scope of blocking**
- A (chosen by user): only selected services blocked, rest of internet free.
- B: block everything outside tunnel. Rejected for v1 (non-goal).

**GUI toolkit** (user chose Tauri)
1. *Tauri v2* — chosen: Rust backend, HTML/CSS front end, easiest to make
   beautiful, built-in `.app`/`.dmg` bundling.
2. SwiftUI front end — most native, but second language + Xcode.
3. egui/iced — pure Rust but least native-looking.

**Privilege model**
1. *Root LaunchDaemon + unprivileged menu bar GUI over a Unix socket* — chosen.
   Daemon keeps guarding with GUI closed and at boot before login.
2. GUI with admin prompt per action (current prototype). Cannot react to tunnel
   changes unattended. Rejected.

## Design

### Components (one Cargo workspace)

- `exitguard-core` (lib): config types, preset service list, country list,
  pf rule generation, trace parsing, state machine. Pure, unit-tested.
- `exitguardd` (bin, root daemon): owns pf anchor, monitors tunnel, runs checks,
  resolves domains, serves the socket API.
- `exitguard-app` (Tauri v2 app, current user): menu bar popover UI and
  onboarding, talks to daemon only. No root.

### State machine (daemon)

```
         tunnel appears/changes            trace loc ∈ allowed
DISABLED ───────────────▶ BLOCKED(checking) ─────────────────▶ ALLOWED(utunN, exit ip, loc)
   ▲  user enables: ───▶ BLOCKED                  ▲                    │
   │                                              │ loc ok on recheck   │ tunnel change, server change,
   └── user disables                              └────────────────────┤ check fails/timeout ×2,
                                                                       │ ip/loc change to disallowed
                                                  BLOCKED ◀────────────┘  → kill states immediately
```

- DISABLED: anchor empty, nothing guarded (user switched protection off).
- BLOCKED: all protected traffic rejected on every interface (tunnel too).
- ALLOWED: protected traffic passes only on the verified `utunN`, rejected on
  all other interfaces.
- Tunnel identity = (utun name, tunnel local IP, VPN server IP). Any change →
  BLOCKED + kill states, then recheck.
- Exit IP changes but new `loc` still allowed → stay ALLOWED, but kill states
  (connections were moved to a new exit) — my call; safest.
- One failed check → retry at once; two consecutive failures → BLOCKED.

### Tunnel detection

- VPN tunnel = `utun*` interface carrying the VPN's default route (`0/1` +
  `128.0/1`, or `default`) in the IPv4 table. VPN server IP = host route via the
  physical interface for full-tunnel clients (e.g. `198.51.100.37 … en0`).
- Event source: `PF_ROUTE` routing socket for immediate route/interface events,
  plus a 1 s poll as backstop. Builder may start with the 1 s poll only if the
  routing socket proves troublesome; the ~1 s goal must hold.
- No tunnel → BLOCKED.
- **VPN coverage (my call):** v1 supports full-tunnel VPNs (default route via a
  utun). Split-tunnel VPNs are out of scope and will stay BLOCKED; the status
  line says "VPN does not route all traffic". When no host route to the VPN
  server is visible (Network Extension clients such as the WireGuard app),
  tunnel identity falls back to (utun name, tunnel local IP). Tested on OpenVPN
  Connect; WireGuard app tested before release.

### Country check

- HTTPS GET `https://www.cloudflare.com/cdn-cgi/trace` (fallbacks `1.1.1.1`, `1.0.0.1`; amended in 0.1.1 because some VPNs block TLS to the DoH IPs), socket bound to the verified utun
  (`IP_BOUND_IF`), 3 s timeout, every 5 s while a tunnel exists, and at once on
  any tunnel event. Parse `ip=` and `loc=`.
- `loc` compared to allowed ISO codes. Cloudflare's `T1` (Tor) and `XX`
  (unknown) are never allowed.

### Domain → IP resolution

- Each selected service = list of hostnames. Daemon resolves A and AAAA via the
  system resolver every 60 s and on enable. Union of all IPs seen is kept until
  daemon restart or service deselect (covers rotation; may over-block).
- Custom entries: hostname, IPv4/IPv6 address, or CIDR.
- Resolve also triggers on tunnel change (VPN DNS may answer differently).
- **Persistence (my call):** the IP union is saved to
  `/Library/Application Support/ExitGuard/ips.json` after every change and loaded
  at daemon start. Startup order: load saved IPs + preset seeds into tables,
  load BLOCKED rules, *then* start resolving and checking. Entries not seen for
  30 days are pruned.
- **Seeds (my call):** presets may ship seed IPs/CIDRs where the service
  publishes or reliably uses them; Cloudflare-fronted services ship their last
  known resolved IPs as seeds, refreshed each release.
- **Accepted limitation:** pf can only block IPs it knows. An app reaching a
  protected service on an IP the daemon has never resolved (browser
  DNS-over-HTTPS, a CDN edge the system resolver never returned) is not blocked
  on the real interface. Persistence + seeds + 60 s resolving keep this rare;
  it is documented to users. Mode B (block everything) is the answer for users
  who need zero exposure.

### pf integration

- Rules live in anchor `exitguard`. Daemon loads the main ruleset as the
  current `/etc/pf.conf` contents plus a line `anchor "exitguard"` via
  `pfctl -f -` (stdin); the file on disk is never touched. pf enabled with
  `pfctl -E`, token stored, released with `pfctl -X` on disable/uninstall.
- Tables `<eg_v4>`, `<eg_v6>` updated with `pfctl -a exitguard -t … -T replace`.
- ALLOWED rules (N = verified utun):
  ```
  block return out quick on ! utunN to { <eg_v4> <eg_v6> }
  pass out quick on utunN to { <eg_v4> <eg_v6> } keep state (if-bound)
  ```
- BLOCKED rules:
  ```
  block return out quick to { <eg_v4> <eg_v6> }
  ```
- Kill on transition to BLOCKED or exit change: kill every state whose
  destination is in the tables (`pfctl -k 0.0.0.0/0 -k <ip>` per IP, and the
  IPv6 equivalent). Builder may use the pf ioctl (`DIOCKILLSTATES`) or a state
  label instead if verified on current macOS.
- Rules and table updates are applied with the `pfctl` binary in v1 (simple,
  inspectable); direct ioctls are an optional later optimisation.
- Daemon exit / crash: rules stay loaded (fail closed).
- **Sharing pf with other tools (my calls):**
  - Main ruleset is always built from the on-disk `/etc/pf.conf` plus our anchor
    line; we do not try to snapshot a live ruleset (pfctl cannot dump one
    losslessly). Documented: tools that replace the main ruleset conflict.
  - Every 1 s (with the tunnel poll) the daemon checks `pfctl -sr` for the
    `exitguard` anchor reference. If missing, it re-applies main ruleset +
    anchor and reports "pf was reset by another program" in status.
  - "Protection: Off" (DISABLED) only empties the anchor; reference and pf
    token stay, so turning back on is instant.
  - Uninstall reloads plain `/etc/pf.conf`, releases the token (`pfctl -X`),
    removes the daemon, plist, socket and Application Support files.

### Config

- `/Library/Application Support/ExitGuard/config.json`, root-owned, changed only
  through the daemon API:
  `{ enabled, services: [ids], custom: [entries], countries: ["GB"], check_interval_s: 5 }`.
- Preset services ship in `exitguard-core` (hostname lists, versioned). Starting
  presets:
  - ChatGPT/OpenAI: chatgpt.com, chat.openai.com, openai.com, api.openai.com,
    auth.openai.com, cdn.oaistatic.com, oaistatic.com, oaiusercontent.com,
    files.oaiusercontent.com, ab.chatgpt.com, ios.chat.openai.com
  - Claude/Anthropic: claude.ai, anthropic.com, api.anthropic.com,
    statsig.anthropic.com (third-party analytics hosts deliberately excluded)
  - Gemini: gemini.google.com, generativelanguage.googleapis.com,
    aistudio.google.com (warning in UI: shared Google IPs)
  - Copilot: copilot.microsoft.com, api.githubcopilot.com, githubcopilot.com
  - Perplexity: perplexity.ai, www.perplexity.ai, api.perplexity.ai
  - Grok: grok.com, x.ai, api.x.ai
  Builder should verify each list against the live service before release.

### Daemon API

- Unix socket `/var/run/exitguard.sock`, mode 0660, group `admin`; peer checked
  with `getpeereid`. Newline-delimited JSON request/response.
- Requests: `status`, `set_enabled`, `set_services`, `set_custom`,
  `set_countries`, `uninstall`. `status` returns state, utun, exit ip, `loc`,
  last check time, last error, counts of IPs per service.
- GUI polls `status` every 1 s (simple; push events are a later option).
- **Threat model (my call):** v1 protects against accidents (VPN drops,
  reconnects, exit changes), not against tampering. Any admin-group process can
  change settings or switch protection off. Tamper resistance (authorization
  prompts for Off/uninstall) belongs to the release path.

### GUI (Tauri v2 app, user chose Tauri)

- `ExitGuard.app`: Tauri v2 (Rust backend, HTML/CSS/TypeScript front end,
  no heavy framework required; builder may use Svelte or plain TS). Menu bar
  only (`LSUIElement`), no Dock icon. Clicking the tray icon toggles a
  frameless, rounded, vibrancy-backed popover window (~360×560) anchored under
  the icon; closes on blur.
- Tray icon: template image (monochrome shield) that macOS tints; badge dot
  green (ALLOWED), red (BLOCKED), hollow (DISABLED). Title text none.
- Popover layout:
  ```
  ┌──────────────────────────────────┐
  │  🛡  Protected                 ⏻ │  big status card, colour by state
  │  Exit 🇬🇧 United Kingdom          │  exit ip, utun, last check "2 s ago"
  ├──────────────────────────────────┤
  │  SERVICES                         │
  │  [logo] ChatGPT        ●──  on    │  toggle rows, logos bundled (SVG)
  │  [logo] Claude         ●──  on    │
  │  [logo] Gemini         ──○  off   │  ⓘ "shares Google IPs"
  │  + Custom domains (3)        ›    │  in-panel editor, validated live
  ├──────────────────────────────────┤
  │  ALLOWED COUNTRIES                │
  │  🇬🇧 United Kingdom ✕   + Add     │  chips; Add = searchable list w/ flags
  ├──────────────────────────────────┤
  │  ⚙ Settings                 Quit  │  launch at login, uninstall, about
  └──────────────────────────────────┘
  ```
- Visual direction: native-feeling (SF Pro, system accent, light + dark mode
  following the system, macOS vibrancy material), smooth state transitions,
  no clutter. A clickable HTML mockup is the first build step and is shown to
  the user for approval before the real UI is wired up.
- Onboarding (first launch, 4 steps in the same window style):
  1. Welcome: what it does in one sentence.
  2. Pick services.
  3. Pick allowed countries (pre-selects the current exit country if a VPN is
     up, read from the trace).
  4. Install helper: one system prompt, then "You're protected" summary.
- Errors shown inline in the status card (helper not running, pf reset by
  another program, VPN does not route all traffic, check failing).
- Custom domains edited in the panel and sent with `set_custom`; the earlier
  text-file approach is dropped.
- Settings: launch at login (LaunchAgent via `tauri-plugin-autostart`), check
  interval, uninstall (one prompt; removes helper, rules, files).

### Setup and distribution

- Deliverable: `ExitGuard.dmg` containing `ExitGuard.app`; the daemon binary is
  bundled inside the app (`Contents/MacOS/exitguardd` plus
  `Contents/Library/LaunchDaemons/<id>.plist`).
- No Apple Developer account (user decision). The app is ad-hoc signed by the
  Tauri bundler (required for Apple Silicon to run it); it is not notarized.
  Consequence: on first open macOS says it "cannot verify" the app. Users open
  it once via System Settings → Privacy & Security → "Open Anyway" (right-click
  → Open no longer bypasses this on recent macOS). The DMG background and
  README show these steps with a screenshot.
- Helper install: one admin prompt (`osascript … with administrator
  privileges`) copies the bundled daemon to `/Library/PrivilegedHelperTools/`
  and the plist to `/Library/LaunchDaemons/`, then
  `launchctl bootstrap system`.
- App updates replace the bundled daemon; GUI detects a version mismatch and
  reinstalls the helper (same prompt) before continuing.
- Polish is a requirement, not a nice-to-have:
  - App icon: custom designed (shield + globe motif), full macOS `.icns` set
    (16–1024 px, @2x), following the macOS icon grid (rounded square, subtle
    depth), readable at 16 px.
  - Menu bar icons: template images per state, crisp @1x/@2x.
  - Service logos: simple monochrome marks drawn for the app.
  - DMG: custom background (app icon → Applications arrow, plus a short
    "first open" hint), fixed window size and icon positions, volume icon.
  - All of the above is shown to the user in the mockup step for approval.
- License choice is the user's; keep the BSD-3 notice if any
  `vpn-kill-switch/killswitch` text or code is reused.

## Testing

- Unit (core): rule generation per state, trace parsing (incl. `T1`, `XX`,
  garbage), state machine transitions, custom-entry parsing, config round-trip.
- Manual on this Mac with OpenVPN Connect (UK):
  1. Enable, tick ChatGPT, countries = GB → ALLOWED; `curl https://chatgpt.com`
     works; `curl https://example.com` works.
  2. Start a long `curl` to `api.openai.com`, quit VPN → curl fails within 1 s;
     new requests fail instantly with connection refused/reset; example.com
     still works.
  3. Countries = DE only while on UK VPN → BLOCKED within 5 s, in-flight curl cut.
  4. Reconnect VPN on a different utun → BLOCKED, then ALLOWED after check.
  5. Reboot → protected services blocked before login until tunnel verified.
  6. Disable and uninstall → `pfctl -sr` back to stock, token released.

## Left to the builder

- Crate choices (HTTP client with interface binding, e.g. `ureq`/`rustls` with a
  custom socket; DNS via `getaddrinfo` or `hickory`), logging, error types.
- Routing-socket vs poll implementation detail (within the ~1 s goal).
- pfctl vs ioctl for state killing, as long as behaviour matches.
- Country list source (static ISO 3166 table in core).
- Exact menu wording and icons.
