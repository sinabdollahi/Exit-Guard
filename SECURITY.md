# Security policy

Exit Guard installs a helper that runs as root and changes the macOS packet filter (pf), so
security reports are taken seriously.

## Reporting a vulnerability

**Please do not open a public issue.** Report it privately through GitHub:
[Report a vulnerability](https://github.com/sinabdollahi/Exit-Guard/security/advisories/new)
(the **Security** tab → **Report a vulnerability**).

Include:
- the Exit Guard version (Settings shows it) and the macOS version;
- what an attacker can do, and what access they need first (local user, admin, network);
- steps to reproduce, or a proof of concept.

You should get a reply within 7 days. Once a fix is released you will be credited in the
release notes, unless you prefer not to be.

## Supported versions

Only the latest release gets security fixes.

## In scope

- Privilege escalation through the root helper (`exitguardd`), its socket
  `/var/run/exitguard.sock`, its files, or the installer.
- Ways for a guarded service to reach the internet while Exit Guard shows it as blocked
  (fail-open bugs).
- Injection into pf rules, shell commands or AppleScript.
- The app or helper sending data anywhere other than the Cloudflare trace endpoints.

## Out of scope

These limitations are documented in the README:
- An administrator disabling or uninstalling Exit Guard. It is not tamper-proof.
- Traffic to addresses Exit Guard has not learned yet, such as browser Secure DNS or
  brand-new server IPs.
- Split-tunnel VPNs.
- The app being ad-hoc signed and not notarized.
