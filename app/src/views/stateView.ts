// Pure mapping from a status event to what the status card shows.
// No DOM access, so it can be checked with plain node (see scripts/stateView.check.ts).
import type { StatusEvent } from "../api.ts";

export type Kind = "protected" | "blocked" | "off" | "checking";
export type Tone = "green" | "red" | "orange" | "gray";
export type Action = { type: "enable"; label: string } | { type: "allow"; code: string; label: string };

/** Secondary line for the daemon's last_error. */
export interface ErrorLine {
  text: string;
  tone: "red" | "orange";
}

export interface StateView {
  kind: Kind;
  tone: Tone;
  title: string;
  sub: string;
  help: string | null;
  action: Action | null;
  /** Show the Exit IP / Tunnel / Last check row. */
  meta: boolean;
  error: ErrorLine | null;
}

export interface Names {
  service: (id: string) => string;
  country: (code: string) => string;
  flag: (code: string) => string;
}

const NOT_ALLOWED = /^Exit country ([A-Z]{2}) is not allowed$/;

export function listNames(names: string[]): string {
  if (names.length <= 1) return names[0] ?? "Nothing";
  if (names.length === 2) return names.join(" and ");
  return names.slice(0, -1).join(", ") + " and " + names[names.length - 1];
}

/** Country code the VPN currently exits from, if the daemon told us. */
export function currentExit(ev: StatusEvent | null): string | null {
  if (!ev || "helper" in ev) return null;
  if (ev.state === "allowed") return ev.loc;
  return ev.reason?.match(NOT_ALLOWED)?.[1] ?? null;
}

export function agoText(lastCheckUnix: number | null, nowUnix: number): string {
  if (lastCheckUnix === null) return "—";
  const d = Math.max(0, Math.floor(nowUnix - lastCheckUnix));
  if (d < 1) return "just now";
  if (d < 60) return `${d} s ago`;
  if (d < 3600) return `${Math.floor(d / 60)} min ago`;
  return `${Math.floor(d / 3600)} h ago`;
}

/** Split "Prefix: detail" reasons into the prefix and the detail. */
function splitReason(reason: string, prefix: string): string | null {
  return reason.startsWith(prefix) ? reason.slice(prefix.length).trim() : null;
}

/** pf problems: the card's state may not match what pf enforces. */
const PF_ERRORS = ["Firewall update failed", "pf was reset by another program"];

/** The daemon's last_error as a line of its own, unless the reason already says it. */
export function errorLine(ev: StatusEvent): ErrorLine | null {
  if ("helper" in ev || !ev.last_error) return null;
  const text = ev.last_error;
  if (ev.reason?.endsWith(text)) return null;
  return { text, tone: PF_ERRORS.some((p) => text.startsWith(p)) ? "red" : "orange" };
}

export function stateView(ev: StatusEvent, names: Names): StateView {
  return { ...baseView(ev, names), error: errorLine(ev) };
}

function baseView(ev: StatusEvent, names: Names): Omit<StateView, "error"> {
  if ("helper" in ev) {
    return {
      kind: "blocked", tone: "red", title: "Helper error", sub: "The helper isn't answering",
      help: "The current state can't be read, so settings are locked. Retrying every second.",
      action: null, meta: false,
    };
  }
  const cfg = ev.config;
  if (!cfg.enabled) {
    return {
      kind: "off", tone: "gray", title: "Off", sub: "Protection is paused",
      help: "Selected services use your normal connection.",
      action: { type: "enable", label: "Turn on" }, meta: false,
    };
  }
  if (ev.state === "disabled") {
    // Just switched on; the helper hasn't reported the new state yet.
    return { kind: "checking", tone: "orange", title: "Blocked", sub: "Turning on…", help: null, action: null, meta: false };
  }
  if (ev.state === "allowed") {
    const loc = ev.loc ?? "";
    return {
      kind: "protected", tone: "green", title: "Protected",
      sub: loc ? `Exit ${names.flag(loc)} ${names.country(loc)}` : "Exit country allowed",
      help: null, action: null, meta: true,
    };
  }

  const reason = ev.reason ?? "Blocked";
  const base = { kind: "blocked" as Kind, tone: "orange" as Tone, title: "Blocked", sub: reason, help: null, action: null, meta: false };

  const bad = reason.match(NOT_ALLOWED);
  if (bad) {
    const code = bad[1];
    const n = names.country(code);
    return {
      ...base, tone: "red", meta: true,
      help: `Switch your VPN to an allowed country, or allow ${n}.`,
      action: { type: "allow", code, label: `Allow ${n}` },
    };
  }
  if (reason === "No VPN connected") {
    const on = cfg.services.map(names.service);
    return {
      ...base,
      help: on.length ? `${listNames(on)} ${on.length === 1 ? "is" : "are"} cut off until a VPN connects.` : "No services selected.",
    };
  }
  if (reason === "VPN does not route all traffic") {
    return { ...base, help: "Turn on your VPN's option to send all traffic through the VPN. Services stay blocked until then." };
  }
  if (reason === "starting") {
    return { ...base, kind: "checking", sub: "Starting…", help: "Services stay blocked until the first check passes." };
  }
  if (reason.startsWith("Checking exit country")) {
    return { ...base, kind: "checking", help: "Services stay blocked until the check passes." };
  }
  const failed = splitReason(reason, "Country check failed:");
  if (failed !== null) {
    return { ...base, sub: "Country check failed", help: failed };
  }
  return base;
}
