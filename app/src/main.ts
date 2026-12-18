import { getVersion } from "@tauri-apps/api/app";
import * as api from "./api.ts";
import type { Data, Status, StatusEvent } from "./api.ts";
import { $ } from "./dom.ts";
import * as store from "./store.ts";
import * as countriesView from "./views/countries.ts";
import * as customView from "./views/custom.ts";
import * as onboarding from "./views/onboarding.ts";
import * as servicesView from "./views/services.ts";
import * as settingsView from "./views/settings.ts";
import * as statusView from "./views/status.ts";

type ViewName = "main" | "domains" | "add";
/** What fills the panel: setup, the helper panel (missing/outdated/removed), or the normal views. */
type Mode = "loading" | "onboarding" | "helper" | "main";
type HelperPanel = "missing" | "update" | "removed";

let data: Data;
let view: ViewName = "main";
let mode: Mode = "loading";
let panel: HelperPanel = "missing";
let appVersion = "";
/** An install is running from the helper panel; ignore status events meanwhile. */
let installing = false;
/** Last real status, so the lists stay visible (locked) during a helper error. */
let lastGood: Status | null = null;

/* ---------- navigation (mirrors the mockup) ---------- */

function showView(name: ViewName): void {
  closeSheet();
  view = name;
  $("#vMain").classList.toggle("away", name !== "main");
  $("#vMain").toggleAttribute("inert", name !== "main");
  for (const [id, v] of [["#vDomains", "domains"], ["#vAdd", "add"]] as const) {
    $(id).classList.toggle("on", name === v);
    $(id).toggleAttribute("inert", name !== v);
  }
  const s = lastGood;
  if (name === "domains" && s) {
    customView.render($("#domainsRoot"), s);
    setTimeout(() => $("#dnew").focus({ preventScroll: true }), 280);
  }
  if (name === "add" && s) {
    const q = $<HTMLInputElement>("#csearch");
    q.value = "";
    countriesView.renderAddList($("#clistWrap"), "", s, data);
    $("#vAdd .sub-body").scrollTop = 0;
    setTimeout(() => q.focus({ preventScroll: true }), 280);
  }
}

function openSheet(): void {
  showView("main");
  settingsView.reset($("#sheet"));
  const sheet = $("#sheet");
  sheet.classList.add("on");
  sheet.removeAttribute("inert");
  sheet.setAttribute("aria-hidden", "false");
  $("#dim").classList.add("on");
}

function closeSheet(): void {
  const sheet = $("#sheet");
  sheet.classList.remove("on");
  sheet.setAttribute("inert", "");
  sheet.setAttribute("aria-hidden", "true");
  $("#dim").classList.remove("on");
}

/* ---------- modes ---------- */

function setMode(m: Mode): void {
  mode = m;
  $("#onboarding").hidden = m !== "onboarding";
  $("#missing").hidden = m !== "helper";
  $("#views").hidden = m !== "main";
  if (m !== "main") closeSheet();
}

const PANELS: Record<HelperPanel, { title: string; body: string; button: string }> = {
  missing: {
    title: "Helper not running",
    body: "The background helper that applies the firewall rules isn't running, so your settings can't be shown or changed.",
    button: "Reinstall",
  },
  update: {
    title: "Update the helper",
    body: "This version of Exit Guard needs a newer background helper. You'll be asked for your Mac password once.",
    button: "Update helper",
  },
  removed: {
    title: "Exit Guard uninstalled",
    body: "The helper, its firewall rules and your settings were removed. Selected services use your normal connection. You can quit now.",
    button: "Reinstall",
  },
};

function showHelperPanel(kind: HelperPanel): void {
  panel = kind;
  const p = PANELS[kind];
  $("#mTitle").textContent = p.title;
  $("#mBody").textContent = p.body;
  $("#reinstall").textContent = p.button;
  $("#reinstall").hidden = false;
  $("#mQuit").hidden = kind !== "removed";
  $("#mProgress").hidden = true;
  $("#mNote").textContent = "";
  setMode("helper");
}

/** Pick what to show from the helper's state. `firstRun`: a missing helper means setup. */
async function decide(firstRun: boolean): Promise<void> {
  let h: api.HelperState;
  try {
    h = await api.helperState();
  } catch {
    h = { state: "missing" };
  }
  if (h.state === "outdated") return showHelperPanel("update");
  if (h.state === "unresponsive") {
    // Installed but busy or hung: show the main view, where the poll
    // reports the helper error, instead of restarting setup.
    setMode("main");
    renderAll();
    return;
  }
  if (h.state === "missing") {
    if (!firstRun) return showHelperPanel("missing");
    return startOnboarding(false);
  }
  try {
    const s = await api.status();
    store.setLatest(s);
    if (!s.config.countries.length) return startOnboarding(true);
  } catch {
    // Falls through: the poll reports the error state.
  }
  setMode("main");
  renderAll();
}

function startOnboarding(installed: boolean): void {
  onboarding.start(installed);
  setMode("onboarding");
  void api.showWindow();
}

/** Reinstall / Update button on the helper panel. */
async function reinstall(): Promise<void> {
  installing = true;
  $("#reinstall").hidden = true;
  $("#mQuit").hidden = true;
  $("#mNote").textContent = "";
  $("#mProgress").hidden = false;
  try {
    await onboarding.installAndWait((t) => ($("#mProgressText").textContent = t));
    await decide(false);
  } catch (e) {
    $("#mProgress").hidden = true;
    $("#reinstall").hidden = false;
    $("#mNote").textContent = onboarding.installError(e);
  } finally {
    installing = false;
  }
}

/* ---------- rendering ---------- */

/** Update the main views in place from the latest status (+ pending local changes). */
function renderAll(): void {
  if (mode !== "main") return;
  const ev = store.current();
  if (!ev) return;
  if (!("helper" in ev)) lastGood = ev;

  statusView.render($("#statusRoot"), ev, data);
  const locked = "helper" in ev;
  $("#mainScroll").classList.toggle("stale", locked);
  $("#mainScroll").toggleAttribute("inert", locked);
  if (lastGood) {
    servicesView.render($("#svcList"), lastGood, data, () => showView("domains"));
    countriesView.renderChips($("#chips"), lastGood, data, () => showView("add"));
    settingsView.render($("#sheet"), lastGood, data);
  }
}

function onEvent(ev: StatusEvent): void {
  store.setLatest(ev);
  if (mode === "onboarding") return onboarding.onStatus(ev);
  if (mode === "main") {
    if ("helper" in ev && ev.helper === "missing") return showHelperPanel("missing");
    if (!("helper" in ev) && appVersion && ev.version !== appVersion) return showHelperPanel("update");
    return renderAll();
  }
  // The helper came back (e.g. installed from a terminal) while its panel is up.
  if (mode === "helper" && panel === "missing" && !installing && !("helper" in ev)) {
    installing = true;
    void decide(false).finally(() => (installing = false));
  }
}

/* ---------- startup ---------- */

async function main(): Promise<void> {
  const [presets, countries] = await Promise.all([api.presets(), api.countries()]);
  data = { presets, countries, byCode: new Map(countries.map((c) => [c.code, c])) };
  store.init(data, renderAll);

  customView.init($("#domainsRoot"), () => showView("main"));
  settingsView.init($("#sheet"), closeSheet, () => showHelperPanel("removed"));
  onboarding.init($("#onboarding"), data, () => {
    setMode("main");
    renderAll();
  });
  $("#reinstall").addEventListener("click", () => void reinstall());
  countriesView.wireAddView(() => showView("main"));

  $("#openSettings").addEventListener("click", openSheet);
  $("#dim").addEventListener("click", closeSheet);
  document.querySelectorAll("[data-back]").forEach((b) => b.addEventListener("click", () => showView("main")));
  document.querySelectorAll("[data-quit]").forEach((b) => b.addEventListener("click", () => void api.quit()));
  $("#csearch").addEventListener("input", (e) => {
    if (lastGood) countriesView.renderAddList($("#clistWrap"), (e.target as HTMLInputElement).value, lastGood, data);
  });
  document.addEventListener("keydown", (e) => {
    if (e.metaKey && e.key.toLowerCase() === "q") {
      e.preventDefault();
      void api.quit();
    } else if (e.key === "Escape") {
      if ($("#sheet").classList.contains("on")) closeSheet();
      else if (view !== "main") showView("main");
    }
  });

  appVersion = await getVersion().catch(() => "");
  await api.onStatus(onEvent);
  await decide(true);
}

void main();
