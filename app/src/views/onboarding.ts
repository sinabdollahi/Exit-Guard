// First-run setup (mirrors the mockup): Welcome → Services → Countries →
// Install helper → "You're protected". Also exports the install flow used by
// the helper-missing / update panel.
import * as api from "../api.ts";
import type { Data, StatusEvent } from "../api.ts";
import { $, errText, esc, icon, toast } from "../dom.ts";
import { listNames } from "./stateView.ts";

const SKELETON = `
<div class="ob-steps" id="obSteps">
  <div class="ob-step" data-step="0">
    <div class="center">
      <svg class="hero-icon" aria-hidden="true"><use href="#appicon"/></svg>
      <h3>Welcome to Exit Guard</h3>
      <p class="body">Your selected services reach the internet only through a VPN in a country you allow, and are cut off the moment that stops being true.</p>
    </div>
    <div class="actions"><button class="btn-push btn-lg" data-next>Get started</button></div>
  </div>
  <div class="ob-step after" data-step="1">
    <div class="ob-top"><button class="back" data-prev>${icon("i-back")}Back</button></div>
    <h3>Choose services to guard</h3>
    <p class="body">These only connect through an allowed VPN. You can change this any time.</p>
    <div class="grow"><div class="group" id="obSvc" role="list"></div></div>
    <div class="actions"><span class="note" id="obSvcNote"></span><button class="btn-push btn-lg" data-next id="obSvcNext">Continue</button></div>
  </div>
  <div class="ob-step after" data-step="2">
    <div class="ob-top"><button class="back" data-prev>${icon("i-back")}Back</button></div>
    <h3>Pick allowed countries</h3>
    <p class="body" id="obCBody"></p>
    <div class="search">${icon("i-search")}<input class="field" id="obSearch" placeholder="Search by name or code" aria-label="Search countries" autocomplete="off" spellcheck="false"></div>
    <div class="grow" id="obCountries"></div>
    <div class="actions"><span class="note" id="obCNote"></span><button class="btn-push btn-lg" id="obCNext">Continue</button></div>
  </div>
  <div class="ob-step after" data-step="3">
    <div class="ob-top"><button class="back" data-prev id="obInstallBack">${icon("i-back")}Back</button></div>
    <div class="center">
      <svg class="helper-art" viewBox="0 0 96 96" aria-hidden="true">
        <circle cx="48" cy="48" r="44" fill="currentColor" opacity=".12"/>
        <g transform="translate(18 16) scale(2.5)"><use href="#tray-off" width="24" height="24"/></g>
        <g transform="translate(38 42)"><use href="#i-lock" width="20" height="20"/></g>
      </svg>
      <h3>Install the helper</h3>
      <p class="body">A small background helper applies the firewall rules, even when this window is closed.</p>
      <div class="pw-note">${icon("i-lock")}<span>You'll be asked for your Mac password once. Exit Guard never sees or stores it.</span></div>
    </div>
    <div class="actions">
      <span class="note err" id="obInstallNote"></span>
      <span class="progress" id="obProgress" hidden><span class="mini-spin"></span><span id="obProgressText"></span></span>
      <button class="btn-push btn-lg" id="obInstall">Install helper</button>
    </div>
  </div>
  <div class="ob-step after" data-step="4">
    <div class="center">
      <svg class="done-art" id="doneArt" aria-hidden="true"><use href="#tray-protected"/></svg>
      <h3>You're protected</h3>
      <p class="body">Exit Guard lives in the menu bar. Click the shield any time to check or change things.</p>
      <div class="group summary">
        <div class="row"><span class="k">Guarding</span><span class="v" id="sumSvc"></span></div>
        <div class="row"><span class="k">Allowed</span><span class="v" id="sumC"></span></div>
        <div class="row"><span class="k">Exit now</span><span class="v" id="sumExit"></span></div>
      </div>
    </div>
    <div class="actions"><button class="btn-link" data-restart>Start over</button><span style="flex:1"></span><button class="btn-push btn-lg" id="obDone">Done</button></div>
  </div>
</div>
<div class="ob-dots" id="obDots" aria-label="Setup progress"><span></span><span></span><span></span><span></span></div>`;

/** Services left off by default (Gemini can also block other Google services). */
const OFF_BY_DEFAULT = new Set(["gemini", "spotify", "grok", "figma"]);

let root: HTMLElement;
let data: Data;
let finish: () => void = () => {};
const OB = {
  step: 0,
  services: new Set<string>(),
  countries: [] as string[],
  /** Current exit country, if a full VPN tunnel was detected. */
  current: null as string | null,
  /** The helper is already running, so the install step is skipped. */
  installed: false,
  touchedCountries: false,
  latest: null as StatusEvent | null,
};

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

/** User-facing text for an install/uninstall failure. */
export function installError(e: unknown, what = "Install"): string {
  return e === api.CANCELLED ? `${what} cancelled` : errText(e);
}

/** Install (or update) the helper, then wait until it answers with this app's version. */
export async function installAndWait(progress: (text: string) => void): Promise<void> {
  progress("Waiting for your password…");
  await api.installHelper();
  progress("Starting helper…");
  for (let i = 0; i < 40; i++) {
    if ((await api.helperState()).state === "running") return;
    await sleep(250);
  }
  throw "The helper was installed but didn't start. Try again.";
}

const flagName = (code: string) => {
  const c = data.byCode.get(code);
  return c ? `${c.flag} ${c.name}` : code;
};

/* ---------- services ---------- */

function renderServices(): void {
  const box = $("#obSvc", root);
  box.innerHTML = data.presets
    .map(
      (s) => `<div class="row" role="listitem"><span class="tile">${icon(`mk-${s.id}`)}</span>
      <div class="name"><div>${esc(s.name)}</div>${s.note ? `<div class="note" title="${esc(s.note)}">${icon("i-info")}${esc(s.note)}</div>` : ""}</div>
      <button class="switch" role="switch" data-id="${s.id}" aria-checked="${OB.services.has(s.id)}" aria-label="${esc(s.name)}"></button></div>`,
    )
    .join("");
  svcNote();
}

function svcNote(): void {
  const n = OB.services.size;
  $("#obSvcNote", root).textContent = n ? `${n} selected` : "Pick at least one";
  $<HTMLButtonElement>("#obSvcNext", root).disabled = !n;
}

/* ---------- countries ---------- */

function filterCodes(q: string): string[] {
  q = q.trim().toLowerCase();
  return data.countries
    .filter((c) => !q || c.name.toLowerCase().includes(q) || c.code.toLowerCase() === q || (q.length <= 2 && c.code.toLowerCase().startsWith(q)))
    .map((c) => c.code);
}

function countryRows(codes: string[]): string {
  return codes
    .map((code) => {
      const c = data.byCode.get(code)!;
      return `<button class="crow" data-code="${code}" role="checkbox" aria-checked="${OB.countries.includes(code)}">
        <span class="flag">${c.flag}</span><span class="nm">${esc(c.name)}</span>
        ${code === OB.current ? '<span class="badge">current</span>' : ""}
        <span class="code">${code}</span>
        <span class="check">${icon("i-tick")}</span></button>`;
    })
    .join("");
}

function renderCountries(): void {
  const wrap = $("#obCountries", root);
  const q = $<HTMLInputElement>("#obSearch", root).value;
  let codes = filterCodes(q);
  if (!codes.length) {
    wrap.innerHTML = `<p class="cap nomatch">No country matches “${esc(q.trim())}”.</p>`;
  } else {
    let html = "";
    if (OB.current && codes.includes(OB.current)) {
      html += `<div class="clist">${countryRows([OB.current])}</div>`;
      codes = codes.filter((c) => c !== OB.current);
      if (codes.length) html += '<div class="list-divider">All countries</div>';
    }
    if (codes.length) html += `<div class="clist">${countryRows(codes)}</div>`;
    wrap.innerHTML = html;
  }
  $("#obCBody", root).textContent = OB.current
    ? `Your VPN exits in ${flagName(OB.current)} right now, so it's already selected.`
    : "Services only connect when your VPN exits in one of these countries.";
  const n = OB.countries.length;
  $("#obCNote", root).textContent = n ? OB.countries.map((c) => data.byCode.get(c)?.flag ?? c).join(" ") + `  ${n} allowed` : "Pick at least one";
  $<HTMLButtonElement>("#obCNext", root).disabled = !n;
}

/* ---------- steps ---------- */

function go(n: number): void {
  OB.step = n;
  root.querySelectorAll<HTMLElement>(".ob-step").forEach((el) => {
    const s = Number(el.dataset.step);
    el.classList.toggle("before", s < n);
    el.classList.toggle("after", s > n);
    el.toggleAttribute("inert", s !== n);
  });
  root.querySelectorAll("#obDots span").forEach((d, i) => {
    d.classList.toggle("on", i === Math.min(n, 3) && n < 4);
    d.classList.toggle("done", i < n);
  });
  $("#obDots", root).toggleAttribute("data-complete", n === 4);
  if (n === 3) resetInstall();
  if (n === 4) {
    const on = data.presets.filter((s) => OB.services.has(s.id)).map((s) => s.name);
    $("#sumSvc", root).textContent = on.length > 3 ? `${on.slice(0, 2).join(", ")} and ${on.length - 2} more` : listNames(on);
    $("#sumC", root).textContent = OB.countries.map(flagName).join(", ");
    renderExitNow();
    const a = $("#doneArt", root);
    a.classList.remove("play");
    void a.getBoundingClientRect();
    a.classList.add("play");
  }
}

function renderExitNow(): void {
  const ev = OB.latest;
  let text = "Checking…";
  if (ev && "helper" in ev) text = "Helper not answering";
  else if (ev && ev.config.enabled && ev.state === "allowed" && ev.loc) text = `${flagName(ev.loc)}${ev.exit_ip ? `, ${ev.exit_ip}` : ""}`;
  else if (ev && ev.config.enabled && ev.state === "blocked" && ev.reason) text = ev.reason;
  const el = $("#sumExit", root);
  el.textContent = text;
  el.title = text;
}

/** Send the onboarding choices to the (running) helper and turn protection on. */
async function apply(): Promise<void> {
  const ids = data.presets.map((p) => p.id).filter((id) => OB.services.has(id));
  await api.setServices(ids);
  await api.setCountries(OB.countries);
  await api.setEnabled(true);
}

function resetInstall(): void {
  $("#obInstall", root).hidden = false;
  $<HTMLButtonElement>("#obInstall", root).disabled = false;
  $<HTMLButtonElement>("#obInstallBack", root).disabled = false;
  $("#obProgress", root).hidden = true;
  $("#obInstallNote", root).textContent = "";
}

async function install(): Promise<void> {
  const note = $("#obInstallNote", root);
  note.textContent = "";
  $("#obInstall", root).hidden = true;
  $<HTMLButtonElement>("#obInstallBack", root).disabled = true;
  $("#obProgress", root).hidden = false;
  const progress = (t: string) => ($("#obProgressText", root).textContent = t);
  try {
    await installAndWait(progress);
    OB.installed = true;
    progress("Applying your choices…");
    await apply();
    go(4);
  } catch (e) {
    resetInstall();
    const msg = installError(e);
    note.textContent = msg;
    note.title = msg;
  }
}

/** Countries "Continue": install next, or apply straight away if the helper already runs. */
async function afterCountries(): Promise<void> {
  if (!OB.installed) return go(3);
  const btn = $<HTMLButtonElement>("#obCNext", root);
  btn.disabled = true;
  try {
    await apply();
    go(4);
  } catch (e) {
    toast(`Couldn't save: ${errText(e)}`);
  } finally {
    btn.disabled = !OB.countries.length;
  }
}

export function init(el: HTMLElement, d: Data, onDone: () => void): void {
  root = el;
  data = d;
  finish = onDone;
  root.innerHTML = SKELETON;
  root.querySelectorAll("[data-next]").forEach((b) => b.addEventListener("click", () => go(OB.step + 1)));
  root.querySelectorAll("[data-prev]").forEach((b) => b.addEventListener("click", () => go(OB.step - 1)));
  root.querySelectorAll("[data-restart]").forEach((b) => b.addEventListener("click", () => go(0)));
  $("#obDone", root).addEventListener("click", () => finish());
  $("#obSvc", root).addEventListener("click", (e) => {
    const sw = (e.target as HTMLElement).closest<HTMLElement>(".switch");
    if (!sw) return;
    const id = sw.dataset.id!;
    if (OB.services.has(id)) OB.services.delete(id);
    else OB.services.add(id);
    sw.setAttribute("aria-checked", String(OB.services.has(id)));
    svcNote();
  });
  $("#obSearch", root).addEventListener("input", renderCountries);
  $("#obCountries", root).addEventListener("click", (e) => {
    const b = (e.target as HTMLElement).closest<HTMLElement>(".crow");
    if (!b) return;
    const c = b.dataset.code!;
    OB.touchedCountries = true;
    OB.countries = OB.countries.includes(c) ? OB.countries.filter((x) => x !== c) : [...OB.countries, c];
    renderCountries();
  });
  $("#obCNext", root).addEventListener("click", () => void afterCountries());
  $("#obInstall", root).addEventListener("click", () => void install());
}

/** Start from the Welcome step. `installed`: the helper is already running. */
export function start(installed: boolean): void {
  OB.installed = installed;
  OB.services = new Set(data.presets.map((s) => s.id).filter((id) => !OFF_BY_DEFAULT.has(id)));
  OB.countries = [];
  OB.current = null;
  OB.touchedCountries = false;
  $<HTMLInputElement>("#obSearch", root).value = "";
  renderServices();
  renderCountries();
  go(0);
  api
    .exitCountry()
    .then((code) => {
      if (!code || !data.byCode.has(code)) return;
      OB.current = code;
      if (!OB.touchedCountries) OB.countries = [code];
      renderCountries();
    })
    .catch(() => {});
}

/** Live state for the summary on the last step. */
export function onStatus(ev: StatusEvent): void {
  OB.latest = ev;
  if (OB.step === 4) renderExitNow();
}
