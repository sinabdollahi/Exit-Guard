import * as api from "./api.ts";
import type { Data, Status, StatusEvent } from "./api.ts";
import { $ } from "./dom.ts";
import * as store from "./store.ts";
import * as countriesView from "./views/countries.ts";
import * as customView from "./views/custom.ts";
import * as servicesView from "./views/services.ts";
import * as settingsView from "./views/settings.ts";
import * as statusView from "./views/status.ts";

type ViewName = "main" | "domains" | "add";

let data: Data;
let view: ViewName = "main";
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

/* ---------- rendering ---------- */

/** Update everything in place from the latest status (+ pending local changes). */
function renderAll(): void {
  const ev = store.current();
  if (!ev) return;
  const missing = "helper" in ev && ev.helper === "missing";
  $("#missing").hidden = !missing;
  $("#views").hidden = missing;
  if (missing) {
    closeSheet();
    return;
  }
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
  renderAll();
}

/* ---------- startup ---------- */

async function main(): Promise<void> {
  const [presets, countries] = await Promise.all([api.presets(), api.countries()]);
  data = { presets, countries, byCode: new Map(countries.map((c) => [c.code, c])) };
  store.init(data, renderAll);

  customView.init($("#domainsRoot"), () => showView("main"));
  settingsView.init($("#sheet"), closeSheet);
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

  await api.onStatus(onEvent);
  try {
    onEvent(await api.status());
  } catch (e) {
    onEvent({ helper: e === "helper_not_running" ? "missing" : "error" });
  }
}

void main();
