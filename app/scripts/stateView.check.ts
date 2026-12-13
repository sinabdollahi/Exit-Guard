// Sanity checks for the pure status -> card mapping. Run: npm run check:state
import { agoText, currentExit, stateView } from "../src/views/stateView.ts";
import type { Status } from "../src/api.ts";

const names = {
  service: (id: string) => ({ chatgpt: "ChatGPT", claude: "Claude" } as Record<string, string>)[id] ?? id,
  country: (c: string) => ({ GB: "United Kingdom", DE: "Germany" } as Record<string, string>)[c] ?? c,
  flag: (c: string) => `[${c}]`,
};

function status(p: Partial<Status>, enabled = true): Status {
  return {
    version: "0.1.0", state: "blocked", reason: null, ifname: null, exit_ip: null, loc: null,
    last_check_unix: null, last_error: null, ip_counts: {},
    config: { enabled, services: ["chatgpt", "claude"], custom: [], countries: ["GB"], check_interval_s: 5 },
    custom_errors: [], ...p,
  };
}

let failed = 0;
function eq(name: string, got: unknown, want: unknown): void {
  const ok = JSON.stringify(got) === JSON.stringify(want);
  if (!ok) failed++;
  console.log(`${ok ? "ok  " : "FAIL"} ${name}${ok ? "" : `: got ${JSON.stringify(got)}, want ${JSON.stringify(want)}`}`);
}
const pick = (v: ReturnType<typeof stateView>) => [v.kind, v.tone, v.title, v.sub];

eq("allowed", pick(stateView(status({ state: "allowed", loc: "GB", exit_ip: "1.2.3.4", ifname: "utun4" }), names)),
  ["protected", "green", "Protected", "Exit [GB] United Kingdom"]);
eq("disabled", pick(stateView(status({ state: "disabled" }, false), names)), ["off", "gray", "Off", "Protection is paused"]);
eq("disabled has Turn on", stateView(status({ state: "disabled" }, false), names).action, { type: "enable", label: "Turn on" });
eq("turning on", pick(stateView(status({ state: "disabled" }, true), names)), ["checking", "orange", "Blocked", "Turning on…"]);
eq("no vpn", pick(stateView(status({ reason: "No VPN connected" }), names)), ["blocked", "orange", "Blocked", "No VPN connected"]);
eq("no vpn help", stateView(status({ reason: "No VPN connected" }), names).help, "ChatGPT and Claude are cut off until a VPN connects.");
eq("split tunnel", stateView(status({ reason: "VPN does not route all traffic" }), names).tone, "orange");
eq("checking", pick(stateView(status({ reason: "Checking exit country…" }), names)), ["checking", "orange", "Blocked", "Checking exit country…"]);
eq("check failed", pick(stateView(status({ reason: "Country check failed: timeout" }), names)), ["blocked", "orange", "Blocked", "Country check failed"]);
eq("check failed help", stateView(status({ reason: "Country check failed: timeout" }), names).help, "timeout");
eq("firewall retry", stateView(status({ reason: "Firewall update failed, retrying: pfctl exit 1" }), names).tone, "orange");
const bad = stateView(status({ reason: "Exit country DE is not allowed" }), names);
eq("not allowed", pick(bad), ["blocked", "red", "Blocked", "Exit country DE is not allowed"]);
eq("not allowed action", bad.action, { type: "allow", code: "DE", label: "Allow Germany" });
eq("helper error", pick(stateView({ helper: "error" }, names)), ["blocked", "red", "Helper error", "The helper isn't answering"]);
eq("current exit allowed", currentExit(status({ state: "allowed", loc: "GB" })), "GB");
eq("current exit not allowed", currentExit(status({ reason: "Exit country DE is not allowed" })), "DE");
eq("current exit none", currentExit(status({ reason: "No VPN connected" })), null);
eq("ago", [agoText(null, 10), agoText(10, 10.4), agoText(10, 17), agoText(0, 125)], ["—", "just now", "7 s ago", "2 min ago"]);

if (failed) throw new Error(`${failed} check(s) failed`);
console.log("all stateView checks passed");
