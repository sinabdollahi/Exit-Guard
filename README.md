<div align="center">

<img src="docs/images/icon.png" width="128" height="128" alt="Exit Guard app icon">

# Exit Guard

**A per-service, per-country VPN kill switch for the macOS menu bar.**

Your selected services reach the internet only through a VPN that exits in a country you allow.<br>
The moment that stops being true, their connections are cut. Everything else keeps working.

[![Latest release](https://img.shields.io/github/v/release/sinabdollahi/Exit-Guard)](https://github.com/sinabdollahi/Exit-Guard/releases/latest)
![Platform: macOS 13+ Apple Silicon](https://img.shields.io/badge/platform-macOS%2013%2B%20%C2%B7%20Apple%20Silicon-lightgrey?logo=apple)
![Built with Rust and Tauri](https://img.shields.io/badge/built%20with-Rust%20%2B%20Tauri-orange?logo=rust)

<a href="https://github.com/sinabdollahi/Exit-Guard/releases/latest"><img src="https://img.shields.io/badge/Download-.dmg%20for%20macOS-2f6fe0?style=for-the-badge&logo=apple&logoColor=white" alt="Download the .dmg for macOS"></a>

</div>

---

## Contents

- [Download](#download)
- [What it does and why](#what-it-does-and-why)
- [Features](#features)
- [Screenshots](#screenshots)
- [Install](#install)
- [First run](#first-run)
- [Usage](#usage)
- [How it works](#how-it-works)
- [Privacy](#privacy)
- [Security model](#security-model)
- [Known limitations](#known-limitations)
- [Uninstall](#uninstall)
- [Troubleshooting](#troubleshooting)
- [Build from source](#build-from-source)
- [Project structure](#project-structure)
- [Contributing](#contributing)
- [Security](#security)
- [License](#license)

## Download

**[Download the latest release](https://github.com/sinabdollahi/Exit-Guard/releases/latest)** and pick the `.dmg` asset
(named like `ExitGuard_<version>_aarch64.dmg`).

Requirements: macOS 13 Ventura or later on Apple Silicon (M1 or newer), an admin account, and a
full-tunnel VPN client that creates a `utun` interface (OpenVPN, WireGuard, IKEv2 and most
commercial VPN apps do).

The app is free and unsigned by Apple (ad-hoc signed, not notarized), so the first open needs one
extra click. See [Install](#install).

## What it does and why

Some services only work, or only should be used, from certain countries. If you reach them through
a VPN, three things can quietly go wrong: the VPN drops and your apps fall back to your real
connection, the VPN reconnects to a server in another country, or the exit IP moves to a different
country without any reconnect at all. Each of those can expose your real location or put you
outside the country you meant to use, often without you noticing.

Exit Guard watches for all three. You choose which services to guard (ChatGPT, Claude, Gemini,
Copilot, Spotify, Grok, Figma, or your own domains and IPs) and which exit countries are allowed. Those
services may leave your Mac **only** through a VPN tunnel whose exit country, as Cloudflare sees
it, is on your list. When that is no longer true, Exit Guard blocks them at the firewall and kills
their open connections at once. Your browser, mail, updates and everything else keep using the
network as usual.

It is not a whole-machine kill switch, and it does not replace your VPN. It sits next to it and
makes sure the services you care about never take the wrong road.

## Features

- **Per-service protection.** Presets for ChatGPT/OpenAI, Claude/Anthropic, Gemini, Copilot,
  Spotify, Grok and Figma, plus custom domains, IP addresses and IP ranges.
- **Allowed exit countries.** Pick one or more countries. The tunnel is trusted only while
  Cloudflare places its exit IP in one of them.
- **Instant cut on tunnel change.** VPN down, new tunnel or new VPN server: guarded traffic is
  blocked and its open connections are killed within about a second, before any recheck.
- **Fast cut on silent exit change.** The exit country is re-checked every 5 seconds through the
  tunnel, so an exit that moves without a reconnect is caught within one interval.
- **Fail closed.** Unknown state, failed or timed-out check, helper just started, no VPN: guarded
  services are blocked until the tunnel is verified again.
- **Fast failure for apps.** Blocked connections are rejected (TCP reset / ICMP unreachable)
  rather than silently dropped, so apps show an error right away instead of hanging.
- **Nothing else is touched.** Only traffic to the guarded services is filtered. `/etc/pf.conf`
  is never edited on disk.
- **Keeps guarding when the app is closed.** A small root helper enforces the rules at boot,
  before login, and while the menu bar app is not running.
- **Native look.** Menu bar popover with vibrancy, light and dark mode, template tray icons that
  show the state by shape.
- **No account, no telemetry.** The only request it makes is the Cloudflare trace through your
  tunnel.

## Screenshots

| Protected | Blocked | Off |
| :---: | :---: | :---: |
| <img src="docs/images/panel-protected.png" width="250" alt="Popover in the Protected state: exit United Kingdom, green status card"> | <img src="docs/images/panel-blocked.png" width="250" alt="Popover in the Blocked state: exit country DE is not allowed, red status card with an Allow Germany button"> | <img src="docs/images/panel-off.png" width="250" alt="Popover with protection switched off, grey status card"> |

| First launch | Helper install | Disk image |
| :---: | :---: | :---: |
| <img src="docs/images/onboarding-welcome.png" width="250" alt="Onboarding welcome screen"> | <img src="docs/images/onboarding.png" width="250" alt="Onboarding step that installs the helper with one password prompt"> | <img src="docs/images/dmg.png" width="250" alt="Disk image window: drag Exit Guard to Applications"> |

<sub>Screenshots are rendered from the approved UI design. Addresses shown come from the
documentation range 203.0.113.0/24.</sub>

## Install

1. Download the `.dmg` from the [latest release](https://github.com/sinabdollahi/Exit-Guard/releases/latest)
   and open it.
2. Drag **Exit Guard** onto **Applications**, then eject the disk image.
3. Open **Exit Guard** from Applications. macOS will refuse the first time and say it cannot verify
   the developer. That is expected; see below.

### First open: "Open Anyway"

Exit Guard is ad-hoc signed (required for Apple Silicon) but **not notarized**, because it is not
distributed through a paid Apple Developer account. Gatekeeper therefore blocks the first launch.
Right-click → Open no longer bypasses this on recent macOS. Instead:

1. Try to open **Exit Guard** once and click **Done** (or **OK**) on the warning.
2. Open **System Settings → Privacy & Security**.
3. Scroll down to the **Security** section. You will see
   *"Exit Guard" was blocked to protect your Mac.* Click **Open Anyway**.
4. Confirm with your password or Touch ID, then click **Open Anyway** in the dialog that follows.

You only need to do this once. Later launches, including launch at login, open normally.

### Alternative: remove the quarantine flag

If you prefer the Terminal, this does the same thing:

```sh
xattr -dr com.apple.quarantine "/Applications/Exit Guard.app"
```

macOS adds a `com.apple.quarantine` attribute to files downloaded from the internet, and
Gatekeeper only checks apps that carry it. The command removes that attribute from the app
(`-r` for every file inside the bundle), so macOS treats it like an app you built yourself. Only
do this for software you trust: you are skipping Apple's check, not adding your own.

## First run

The first launch opens a short setup in four steps:

1. **Welcome.** One sentence on what Exit Guard does.
2. **Services.** Tick the services to guard. You can change this any time.
3. **Countries.** Pick the allowed exit countries. If a VPN is up, the country it exits from right
   now is already selected.
4. **Install helper.** macOS asks for your Mac password **once**. Exit Guard never sees or stores
   it; the prompt is the standard system dialog. Then you get a "You're protected" summary.

### Why a root helper?

Exit Guard filters traffic with **pf**, the packet filter built into macOS. Changing pf rules
requires root, and the block on a tunnel change must happen within a second with nobody at the
keyboard, including at boot before you log in. A menu bar app running as you cannot do that, and
asking for a password on every VPN reconnect would defeat the purpose.

So the setup installs a small LaunchDaemon, `exitguardd`, shipped inside the app bundle:

- binary: `/Library/PrivilegedHelperTools/com.exitguard.daemon`
- launchd job: `/Library/LaunchDaemons/com.exitguard.daemon.plist`

The menu bar app itself never runs as root. It only talks to the helper over a local socket.
When you update the app, it notices that the helper version differs and offers to reinstall it,
with the same single password prompt.

## Usage

Click the shield in the menu bar to open the panel.

### States

| State | Card colour | Menu bar icon | Meaning |
| --- | --- | --- | --- |
| **Protected** | Green | Shield with a check | A full-tunnel VPN is up and its exit country is allowed. Guarded services pass, but only through that tunnel. |
| **Blocked** (country) | Red | Shield with an exclamation mark | The VPN exits in a country that is not on your list. The card offers a one-click **Allow** for that country. |
| **Blocked** (no VPN, checking, check failed) | Orange | Shield with an exclamation mark | No VPN, a VPN that does not route all traffic, a check in progress, or a failed check. Guarded services are rejected on every interface until the tunnel is verified. |
| **Off** | Grey | Shield outline | You switched protection off with the power button. Guarded services use your normal connection. |
| **Helper error** | Red | Shield with an exclamation mark | The helper is not answering, so the panel cannot show the real state. The last loaded firewall rules stay in place: Blocked rules keep blocking, Protected rules keep letting guarded traffic out only through that tunnel, and nothing is guarded if protection was Off. |

The tray icons are template images: macOS tints them to match the menu bar, so the state is shown
by shape, not colour. While the helper is not installed, the icon shows the Off outline.

The status card also shows the exit IP, the tunnel interface (for example `utun4`) and when the
last check ran. Problems get a line of their own on the card: firewall problems in red ("Firewall
update failed, retrying", "pf was reset by another program"), others in orange.

### Choosing services

Toggle services in the **Services** list. Gemini carries a note: it shares IP addresses with other
Google services, so guarding it may also block other Google sites while you are blocked. Figma
carries a similar note: it is served from Amazon CloudFront, so guarding it may also block other
sites on the same CDN addresses while you are blocked. Spotify also shares CDN addresses.
Its preset covers common login, web player and audio hosts. Regional playback servers may use
other addresses. All three are off by default (see
[Known limitations](#known-limitations)).

### Choosing countries

Allowed countries are the chips under **Allowed countries**. Click **✕** to remove one, or
**+ Add** to search by name or ISO code (`GB`, `DE`, …). Removing the country you are exiting from
right now blocks immediately; allowing it again restores protection after the next check.

### Custom domains and IPs

**Custom domains** opens an editor. Each line is one entry:

| Entry | Example | Notes |
| --- | --- | --- |
| Hostname | `chat.example.com` | Resolved like the presets (A and AAAA). Lowercase letters, digits, `-` and dots. No scheme, path or port. |
| IPv4 or IPv6 address | `198.51.100.7`, `2001:db8::7` | Added as-is. |
| IP range (CIDR) | `192.0.2.0/24`, `2001:db8::/32` | Added as-is. |

Wildcards (`*.example.com`) and URLs (`https://example.com/`) are rejected with the line number.
List each hostname you need explicitly. Blank lines and lines starting with `#` are ignored.
Ranges wider than `/8` (IPv4) or `/16` (IPv6), and loopback, link-local, multicast or unspecified
addresses, are rejected too: blocking them would cut off the VPN or the Mac itself.

Removing a hostname also drops the addresses learned for it.

### Settings

- **Launch at login** starts the menu bar app when you log in. The helper runs regardless.
- **Check interval** shows how often the exit country is re-checked (every 5 s).
- **Uninstall Exit Guard…** removes everything (see [Uninstall](#uninstall)).

## How it works

```
 ┌───────────────────────────┐   newline JSON over    ┌──────────────────────────────────┐
 │ Exit Guard.app (you)      │   /var/run/exitguard   │ exitguardd (root LaunchDaemon)   │
 │ menu bar popover, Tauri   │ ─────── .sock ───────▶ │ state machine, resolver, checker │
 └───────────────────────────┘                        └────────────────┬─────────────────┘
                                                                       │ pfctl
                                                                       ▼
                                                      ┌──────────────────────────────────┐
                                                      │ pf anchor "exitguard"            │
                                                      │ tables <eg_v4> <eg_v6>           │
                                                      └──────────────────────────────────┘
```

### pf anchor and tables

The helper loads the main ruleset as the current contents of `/etc/pf.conf` plus one extra line,
`anchor "exitguard"`, through `pfctl -f -` (stdin). The file on disk is never modified. It enables
pf with `pfctl -E` and keeps the reference token, so it can release its hold with `pfctl -X` on
uninstall without switching pf off for anyone else.

All rules live in the `exitguard` anchor and match two tables: `<eg_v4>` and `<eg_v6>`, the IP
addresses of the guarded services. Depending on the state, the anchor contains:

```pf
# Protected: guarded traffic may leave only through the verified tunnel (here utun4)
block return out quick on ! utun4 inet  to <eg_v4>
block return out quick on ! utun4 inet6 to <eg_v6>
pass  out quick on utun4 inet  to <eg_v4> keep state (if-bound)
pass  out quick on utun4 inet6 to <eg_v6> keep state (if-bound)

# Blocked: guarded traffic is rejected on every interface, the tunnel included
block return out quick inet  to <eg_v4>
block return out quick inet6 to <eg_v6>

# Off: tables only, no rules
```

`block return` sends a TCP reset or ICMP unreachable, so apps fail fast instead of timing out.
Whenever the state drops to Blocked, or the exit IP changes, the helper also kills every existing
pf state to the guarded addresses (`pfctl -k`), which cuts connections that are already open.

Once a second the helper checks that the anchor reference is still in the live ruleset. While
protection is on, every two seconds it also checks that pf is enabled, and every six seconds that the anchor still holds its
rules and its tables are not empty. If another program reloaded pf without the anchor, switched pf
off (`pfctl -d`) or flushed the anchor, the helper turns pf back on, loads the main ruleset, the
anchor and the tables again, kills open connections to the guarded addresses, and the panel shows
"pf was reset by another program".

### Fail-closed state machine

```mermaid
stateDiagram-v2
    direction LR
    [*] --> Off: first install
    Off --> Blocked: you turn protection on
    Blocked --> Off: you turn protection off
    Protected --> Off: you turn protection off
    Blocked --> Protected: full tunnel up and exit country allowed
    Protected --> Blocked: tunnel down / new tunnel / new VPN server
    Protected --> Blocked: exit country not allowed
    Protected --> Blocked: two failed checks in a row
    Protected --> Protected: exit IP changed, country still allowed (connections killed)
```

- A tunnel is identified by its `utun` name, its local IP and, where visible, the VPN server's IP.
  Any change in that identity means Blocked first, then a fresh check. Some WireGuard and Network
  Extension clients switch servers without a visible change; that is caught by the 5 s check
  instead.
- One failed check is retried at once; two in a row block.
- When the helper starts (including at boot) with protection on, it starts in Blocked: it loads the
  saved IP list and the Blocked rules **before** it starts resolving or checking. If the helper
  crashes or is stopped, the loaded rules stay in place.
- If the saved settings cannot be read, the helper keeps the file as `config.json.corrupt` and
  starts with protection on, the default services and no allowed countries (so Blocked), and the
  panel says so. It never falls back to Off.

### Finding the tunnel

The helper polls the routing table every second. A VPN tunnel is a `utun*` interface that carries
the IPv4 default route (`default`, or the `0/1` + `128.0/1` pair that most VPN clients use). A VPN
that only routes some networks is reported as "VPN does not route all traffic" and stays Blocked.

### Checking the exit country through the tunnel

Every 5 seconds while a tunnel exists, and immediately on any tunnel change, the helper fetches
`https://www.cloudflare.com/cdn-cgi/trace` (fallbacks `https://1.1.1.1/cdn-cgi/trace` and
`https://1.0.0.1/cdn-cgi/trace`) with `curl`, bound to the tunnel interface and with a 3 s timeout.
Some VPNs block encrypted connections to `1.1.1.1`/`1.0.0.1` because they are DNS-over-HTTPS
servers, which is why the regular Cloudflare host goes first. The answer contains `ip=` (your exit IP) and `loc=`
(its country code). Because ChatGPT, Claude and many others also sit behind Cloudflare, `loc` is
the same country they see for that exit IP. Cloudflare's `XX` (unknown) and `T1` (Tor) codes are
never treated as allowed.

The check deliberately uses Cloudflare's own endpoints rather than a guarded host: the guarded
hosts are in the blocked tables, and checking them would need a hole in the rules. If
`www.cloudflare.com` ever shares an address with a guarded service, the `1.1.1.1` fallbacks still
answer while blocked.

### Learning IP addresses from DNS

pf matches IP addresses, not hostnames. The helper resolves every hostname of the selected
services and your custom entries (A and AAAA, through the system resolver) when you change the
selection, when you turn protection on, when the tunnel changes, and every 60 seconds. It keeps the union of all addresses it
has seen, because services such as ChatGPT and Claude rotate IPs. The list is saved to
`/Library/Application Support/ExitGuard/ips.json` so it survives restarts, and entries not seen for
30 days are pruned.

## Privacy

- **No telemetry, no analytics, no accounts, no update pings.**
- The only network request Exit Guard makes is the Cloudflare trace above, sent **through your VPN
  tunnel**. Cloudflare sees your VPN exit IP, not your real one.
- Besides that, the helper asks your Mac's normal DNS resolver for the addresses of the guarded
  hostnames, which your apps would look up anyway.
- Settings and the learned IP list stay on your Mac in `/Library/Application Support/ExitGuard/`
  (root-owned). Logs go to `/var/log/exitguard.log`.

## Security model

- **Local socket only.** The app talks to the helper over the Unix socket
  `/var/run/exitguard.sock` (mode `0660`, group `admin`). For every connection the helper reads
  the peer's user with `getpeereid` and accepts only root or members of the `admin` group. There is
  no network listener.
- **What runs as root.** Only `exitguardd`. It reads and writes its config and IP list, runs
  `pfctl` to load the anchor, replace the tables, kill states and take or release the pf token,
  runs `curl` for the trace, and removes its own files on uninstall. Inputs from the socket are
  validated (country codes, service IDs, custom entries, `utunN` interface names) before they get
  anywhere near a pf rule.
- **What does not run as root.** The menu bar app and its web view. Installing and uninstalling the
  helper use one standard macOS administrator prompt (`osascript … with administrator
  privileges`); the app never handles your password.
- **Threat model.** Exit Guard protects against accidents: VPN drops, reconnects, exit changes. It
  does not protect against someone, or something, with admin rights on your Mac deliberately
  turning it off. See [Known limitations](#known-limitations).

## Known limitations

These are taken word for word from the design spec.

- **Addresses it has never seen.** "pf can only block IPs it knows. An app reaching a protected
  service on an IP the daemon has never resolved (browser DNS-over-HTTPS, a CDN edge the system
  resolver never returned) is not blocked on the real interface. Persistence + seeds + 60 s
  resolving keep this rare; it is documented to users."

  **What to do:** turn off your browser's own secure DNS so it uses the system resolver. In Chrome
  and Edge: Settings → Privacy and security → Security → *Use secure DNS* off. In Firefox:
  Settings → Privacy & Security → *DNS over HTTPS* off. In Brave: Settings → Privacy and security
  → *Use secure DNS* off. Safari uses the system resolver already.
- **Cloudflare shares IPs.** "ChatGPT and Claude are behind Cloudflare: IPs rotate and are shared
  with other sites. Consequence (accepted, documented to users): while a service is blocked, other
  sites sharing those Cloudflare IPs are blocked on the real interface too." The same applies to
  Gemini and other Google services, and to Figma and other sites on Amazon CloudFront.
- **Full-tunnel VPNs only.** "v1 supports full-tunnel VPNs (default route via a utun).
  Split-tunnel VPNs are out of scope and will stay BLOCKED; the status line says "VPN does not
  route all traffic"."
- **Not tamper-proof.** "v1 protects against accidents (VPN drops, reconnects, exit changes), not
  against tampering. Any admin-group process can change settings or switch protection off."
- **Other pf tools.** The main ruleset is always rebuilt from the on-disk `/etc/pf.conf` plus the
  anchor line; "tools that replace the main ruleset conflict." Exit Guard re-adds its anchor within
  a second if that happens, and, while protection is on, turns pf back on within two seconds if
  another tool switches it off. The anchor is evaluated last, so a `quick` pass rule earlier in the main ruleset, added by
  another tool, would win over it; the stock `/etc/pf.conf` has none.
- **Not per-app.** "pf cannot see apps": rules apply to the guarded services' addresses, whichever
  app connects to them.

## Uninstall

### From the app (recommended)

Open the panel → **Settings** → **Uninstall Exit Guard…** → **Uninstall**. The helper removes its
firewall rules, releases its pf token, deletes its files and unloads itself; launch at login is
switched off. If the helper is not running, you are asked for your password once and the app
removes it instead. Then drag **Exit Guard** from Applications to the Trash.

### By hand

If the app is already gone, run these in Terminal:

```sh
# 1. Stop the helper
sudo launchctl bootout system/com.exitguard.daemon

# 2. Release Exit Guard's pf reference (if the token file exists) and reload the stock rules
sudo sh -c 't="/Library/Application Support/ExitGuard/pf.token"; [ -f "$t" ] && pfctl -X "$(cat "$t")"'
sudo pfctl -f /etc/pf.conf   # also drops other pf tools' changes to the main ruleset

# 3. Remove the files
sudo rm -f /Library/PrivilegedHelperTools/com.exitguard.daemon \
           /Library/LaunchDaemons/com.exitguard.daemon.plist \
           /var/run/exitguard.sock /var/log/exitguard.log
sudo rm -rf "/Library/Application Support/ExitGuard"

# 4. Launch at login entry, if you enabled it
rm -f ~/Library/LaunchAgents/"Exit Guard.plist"
```

Check that nothing is left: `sudo pfctl -sr | grep exitguard` prints nothing.

## Troubleshooting

**macOS says the app "cannot be verified" or "is damaged".**
Use **Open Anyway** in System Settings → Privacy & Security, or remove the quarantine flag as
shown in [Install](#alternative-remove-the-quarantine-flag).

**The panel says "Helper error" / "The helper isn't answering".**
Check the helper: `sudo launchctl print system/com.exitguard.daemon | grep state` should print
`state = running`. Read `/var/log/exitguard.log` for the reason. Reinstalling the helper from the
panel usually fixes it. Meanwhile the last loaded firewall rules stay in place (see
[States](#states)).

**Always "Blocked: No VPN connected" although the VPN is on.**
Exit Guard needs a VPN that creates a `utun` interface and routes all traffic. Check with
`netstat -rn -f inet | grep utun`: you should see `default`, or `0/1` and `128.0/1`, via a `utun`.

**"VPN does not route all traffic".**
Your VPN is in split-tunnel mode. Turn on "route all traffic" / "full tunnel" / disable split
tunnelling in your VPN client.

**"Bootstrap failed: 5" when installing the helper.**
Versions before 0.1.2 copied the download quarantine flag onto the helper, and macOS refuses to
start a quarantined background service. Update to 0.1.2, or fix it in Terminal:
`sudo xattr -d com.apple.quarantine /Library/PrivilegedHelperTools/com.exitguard.daemon /Library/LaunchDaemons/com.exitguard.daemon.plist`
then `sudo launchctl bootstrap system /Library/LaunchDaemons/com.exitguard.daemon.plist`.

**"Country check failed".**
The trace request through the tunnel failed twice on every endpoint. The tunnel may be up but not
passing traffic, or your VPN blocks Cloudflare. Test it with
`curl --interface utun4 https://www.cloudflare.com/cdn-cgi/trace` (use your own `utun` name from
the panel).

**Blocked with my country, but the VPN app says I'm in another one.**
Exit Guard trusts what Cloudflare sees, because that is what the services see. VPN providers
sometimes label servers by a location that geolocation databases disagree with. Either pick a
different server or allow the country Cloudflare reports.

**A guarded service still loads while blocked.**
It is most likely using an address Exit Guard has not learned yet, usually because of browser
secure DNS. See [Known limitations](#known-limitations). Wait up to a minute for the next resolve,
or restart the browser after turning secure DNS off.

**Another site stopped working while blocked.**
It probably shares Cloudflare or Google addresses with a guarded service. It works again once you
are Protected, or untick the service.

**Another firewall or VPN tool uses pf too.**
If that tool reloads the main pf ruleset, switches pf off or flushes the `exitguard` anchor, Exit
Guard restores it within a few seconds and shows "pf was reset by another program". If they
keep reloading it in turn, they are fighting over the main ruleset; check
`sudo pfctl -sr | grep exitguard` and the log.

**Inspect the live rules.**
`sudo pfctl -a exitguard -sr` shows the current rules, `sudo pfctl -a exitguard -t eg_v4 -T show`
the guarded IPv4 addresses.

## Build from source

### Prerequisites

- macOS 13+ on Apple Silicon, Xcode Command Line Tools (`xcode-select --install`)
- [Rust](https://rustup.rs) (stable, recent)
- [Node.js](https://nodejs.org) 20+ and npm
- Tauri CLI: `cargo install tauri-cli --version "^2"`
- Optional, to regenerate icons: `brew install librsvg`

### Test and build

```sh
git clone https://github.com/sinabdollahi/Exit-Guard.git
cd Exit-Guard

# Unit tests (core rules, trace parsing, state machine, config, daemon logic)
cargo test --workspace

# Front-end dependencies
cd app && npm install

# Build the app and the designed, ad-hoc signed DMG
cargo tauri build --bundles dmg
# -> target/release/bundle/dmg/Exit Guard_<version>_aarch64.dmg
```

Tauri names the file after the product name, with a space. Release assets are uploaded as
`ExitGuard_<version>_aarch64.dmg`.

The Tauri build also builds `exitguardd` in release mode and bundles it into
`Exit Guard.app/Contents/MacOS/exitguardd`. Use `--bundles app` to get only the `.app`.

### Running the helper during development

```sh
./scripts/dev-install.sh
```

builds `exitguardd`, installs it as the `com.exitguard.daemon` LaunchDaemon (it uses `sudo`) and
starts it. `scripts/smoke.md` has a manual smoke test that drives the socket API with `nc -U`.
Then run the UI with `cd app && cargo tauri dev`.

`scripts/gen_icons.sh` regenerates the app icon set, tray icons and DMG background from the SVGs in
`app/design/`.

## Project structure

```
.
├── Cargo.toml              Cargo workspace
├── crates/
│   ├── core/               exitguard-core: config, presets, countries, pf rule rendering,
│   │                       trace parsing, tunnel detection, IP store, state machine (pure, tested)
│   └── daemon/             exitguardd: root helper; pf layer, tunnel watch, checker,
│       └── launchd/        resolver, socket server; LaunchDaemon plist
├── app/
│   ├── src/                popover and onboarding UI (TypeScript, Vite)
│   ├── src-tauri/          exitguard-app: Tauri shell, tray, daemon client, helper installer
│   ├── design/             source SVGs for the app icon, tray glyphs and DMG background
│   ├── dmg/                rendered DMG background
│   └── mockup/             the approved interactive UI mockup
├── docs/
│   ├── images/             README screenshots
│   └── superpowers/        design spec and implementation plan
└── scripts/                dev-install.sh, gen_icons.sh, smoke.md
```

## Contributing

Issues and pull requests are welcome.

- **Bugs:** include your macOS version, VPN client, the panel's state and message, and the relevant
  lines of `/var/log/exitguard.log`. Replace your real IPs before posting.
- **Service presets:** hostname lists live in `crates/core/src/services.rs`. Please explain where
  each hostname comes from.
- **Code:** keep `cargo test --workspace` green and `cargo build` free of warnings, and run
  `npm run build` in `app/` for front-end changes. Anything that changes pf rules needs a test in
  `crates/core` and a note on how you verified it on a real tunnel.
- Keep the fail-closed rule: when in doubt, block.

## Security

Found a vulnerability? Please report it privately. See [SECURITY.md](SECURITY.md).

## License

[MIT](LICENSE) © 2026 Sina.

Inspired by the command-line [`killswitch`](https://github.com/vpn-kill-switch/killswitch) tool; no
code from it is used.
