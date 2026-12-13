import { setCountries, setEnabled, type Data, type StatusEvent } from "../api.ts";
import { $, icon, swapText } from "../dom.ts";
import * as store from "../store.ts";
import { agoText, stateView, type Action, type Names } from "./stateView.ts";

const SKELETON = `
<div class="status" id="status" aria-live="polite">
  <div class="st-row">
    <div class="st-glyph" id="stGlyph">
      <svg class="sg-protected"><use href="#tray-protected"/></svg>
      <svg class="sg-blocked"><use href="#tray-blocked"/></svg>
      <svg class="sg-off"><use href="#tray-off"/></svg>
      <span class="spinner"></span>
    </div>
    <div class="st-text">
      <div class="st-title swapable" id="stTitle"></div>
      <div class="st-sub swapable" id="stSub"></div>
      <div class="st-err" id="stErr" role="alert" hidden></div>
    </div>
    <button class="power" id="power">${icon("i-power")}</button>
  </div>
  <div class="collapse" id="metaWrap"><div>
    <div class="st-meta">
      <div><span class="k">Exit IP</span><span class="v swapable" id="mIp"></span></div>
      <div><span class="k">Tunnel</span><span class="v swapable" id="mIf"></span></div>
      <div><span class="k">Last check</span><span class="v" id="mAgo"></span></div>
    </div>
  </div></div>
  <div class="collapse" id="helpWrap"><div>
    <div class="st-help"><p class="swapable" id="stHelp"></p><button class="btn-push" id="stAction" hidden></button></div>
  </div></div>
</div>`;

let action: Action | null = null;

export function names(data: Data): Names {
  return {
    service: (id) => data.presets.find((s) => s.id === id)?.name ?? id,
    country: (code) => data.byCode.get(code)?.name ?? code,
    flag: (code) => data.byCode.get(code)?.flag ?? "",
  };
}

function build(root: HTMLElement): void {
  root.innerHTML = SKELETON;
  $("#power", root).addEventListener("click", () => {
    const cfg = store.config();
    if (!cfg) return;
    const on = !cfg.enabled;
    void store.apply("enabled", on, () => setEnabled(on));
  });
  $("#stAction", root).addEventListener("click", () => {
    const cfg = store.config();
    if (!action || !cfg) return;
    if (action.type === "enable") {
      void store.apply("enabled", true, () => setEnabled(true));
    } else if (!cfg.countries.includes(action.code)) {
      const codes = [...cfg.countries, action.code];
      void store.apply("countries", codes, () => setCountries(codes));
    }
  });
}

/** Status card. Takes the raw event so a helper error renders as its own state. */
export function render(root: HTMLElement, ev: StatusEvent, data: Data): void {
  if (!root.firstElementChild) build(root);
  const v = stateView(ev, names(data));
  $("#status", root).dataset.tone = v.tone;
  $("#stGlyph", root).dataset.kind = v.kind;
  swapText($("#stTitle", root), v.title);
  swapText($("#stSub", root), v.sub);
  const err = $("#stErr", root);
  err.hidden = v.error === null;
  err.textContent = v.error?.text ?? "";
  err.dataset.tone = v.error?.tone ?? "";

  $("#metaWrap", root).classList.toggle("show", v.meta);
  if (!("helper" in ev)) {
    swapText($("#mIp", root), ev.exit_ip ?? "—");
    swapText($("#mIf", root), ev.ifname ?? "—");
    $("#mAgo", root).textContent = agoText(ev.last_check_unix, Date.now() / 1000);
  }

  $("#helpWrap", root).classList.toggle("show", v.help !== null);
  if (v.help !== null) swapText($("#stHelp", root), v.help);
  action = v.action;
  const a = $<HTMLButtonElement>("#stAction", root);
  a.hidden = !v.action;
  if (v.action) a.textContent = v.action.label;

  const p = $<HTMLButtonElement>("#power", root);
  const enabled = !("helper" in ev) && ev.config.enabled;
  p.disabled = "helper" in ev;
  p.setAttribute("aria-pressed", String(enabled));
  const label = enabled ? "Turn protection off" : "Turn protection on";
  p.setAttribute("aria-label", label);
  p.title = label;
}
