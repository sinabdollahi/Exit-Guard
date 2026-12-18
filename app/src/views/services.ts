import { setServices, type Data, type Service, type Status } from "../api.ts";
import { esc, icon } from "../dom.ts";
import * as store from "../store.ts";

function row(s: Service): HTMLElement {
  const el = document.createElement("div");
  el.className = "row";
  el.id = `svc-${s.id}`;
  el.setAttribute("role", "listitem");
  const tip =
    s.id === "gemini"
      ? "While you are not protected, blocking Gemini can also block other Google services."
      : s.id === "figma" || s.id === "spotify"
        ? `While you are not protected, blocking ${s.name} can also block other sites served from the same CDN.`
        : s.note ?? "";
  el.innerHTML = `<span class="tile">${icon(`mk-${s.id}`)}</span>
    <div class="name"><div>${esc(s.name)}</div>${s.note ? `<div class="note" title="${esc(tip)}">${icon("i-info")}${esc(s.note)}</div>` : ""}</div>
    <span class="ips"></span>
    <button class="switch" role="switch" aria-checked="false" aria-label="${esc(s.name)}"></button>`;
  el.querySelector(".switch")!.addEventListener("click", () => {
    const cfg = store.config();
    if (!cfg) return;
    const on = new Set(cfg.services);
    if (on.has(s.id)) on.delete(s.id);
    else on.add(s.id);
    // Keep preset order so the list sent is stable.
    const ids = store.data.presets.map((p) => p.id).filter((id) => on.has(id));
    void store.apply("services", ids, () => setServices(ids));
  });
  return el;
}

function customRow(onOpen: () => void): HTMLElement {
  const el = document.createElement("button");
  el.className = "row link";
  el.id = "customRow";
  el.innerHTML = `<span class="tile">${icon("mk-globe")}</span><span class="name">Custom domains <span class="count" id="customCount"></span></span><svg class="chev" aria-hidden="true"><use href="#i-chev"/></svg>`;
  el.addEventListener("click", onOpen);
  return el;
}

const ipsText = (n: number | undefined) => (n ? `${n} IP${n === 1 ? "" : "s"}` : "");

/** Services group: one keyed row per preset plus the Custom domains link. */
export function render(root: HTMLElement, status: Status, data: Data, openCustom: () => void): void {
  if (!root.firstElementChild) {
    for (const s of data.presets) root.appendChild(row(s));
    root.appendChild(customRow(openCustom));
  }
  const on = new Set(status.config.services);
  for (const s of data.presets) {
    const el = root.querySelector<HTMLElement>(`#svc-${s.id}`);
    if (!el) continue;
    el.querySelector(".switch")!.setAttribute("aria-checked", String(on.has(s.id)));
    el.querySelector(".ips")!.textContent = on.has(s.id) ? ipsText(status.ip_counts[s.id]) : "";
  }
  root.querySelector("#customCount")!.textContent = `(${status.config.custom.length})`;
}
