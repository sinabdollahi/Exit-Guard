import { setCountries, type Country, type Data, type Status } from "../api.ts";
import { $, esc, icon, toast } from "../dom.ts";
import * as store from "../store.ts";
import { currentExit } from "./stateView.ts";

/** Chip codes waiting to play the "pop" animation once rendered. */
const popping = new Set<string>();

function chip(c: Country): HTMLElement {
  const el = document.createElement("span");
  el.className = "chip";
  el.dataset.code = c.code;
  el.innerHTML = `<span class="flag">${c.flag}</span>${esc(c.name)}<button class="x" aria-label="Remove ${esc(c.name)}">${icon("i-x")}</button>`;
  el.querySelector(".x")!.addEventListener("click", () => {
    el.classList.add("leaving");
    setTimeout(() => {
      const cfg = store.config();
      if (!cfg) return;
      const codes = cfg.countries.filter((x) => x !== c.code);
      void store.apply("countries", codes, () => setCountries(codes));
    }, 160);
  });
  return el;
}

/** Allowed-country chips, keyed by ISO code, in config order. */
export function renderChips(root: HTMLElement, status: Status, data: Data, openAdd: () => void): void {
  let add = root.querySelector<HTMLElement>(".chip.add");
  if (!add) {
    add = document.createElement("button");
    add.className = "chip add";
    add.textContent = "+ Add";
    add.addEventListener("click", openAdd);
    root.appendChild(add);
  }
  const codes = status.config.countries;
  const want = new Set(codes);
  for (const el of root.querySelectorAll<HTMLElement>(".chip[data-code]")) {
    if (!want.has(el.dataset.code!)) el.remove();
  }
  const exit = currentExit(status);
  codes.forEach((code, i) => {
    let el = root.querySelector<HTMLElement>(`.chip[data-code="${code}"]`);
    if (!el) {
      el = chip(data.byCode.get(code) ?? { code, name: code, flag: "" });
      if (popping.delete(code)) el.classList.add("pop");
    }
    el.classList.remove("leaving");
    el.classList.toggle("current", code === exit);
    el.title = code === exit ? "Your current exit country" : "";
    // Only move nodes that are out of place, so a focused ✕ keeps focus.
    const at = root.querySelectorAll(".chip[data-code]")[i];
    if (at !== el) root.insertBefore(el, at ?? add);
  });
  let note = root.querySelector<HTMLElement>(".empty-note");
  if (!codes.length && !note) {
    note = document.createElement("div");
    note.className = "empty-note";
    note.textContent = "No countries allowed yet. Services stay blocked until you add one.";
    root.prepend(note);
  } else if (codes.length && note) {
    note.remove();
  }
}

/* ---------- Add country view ---------- */

function filter(all: Country[], q: string): Country[] {
  q = q.trim().toLowerCase();
  if (!q) return all;
  return all.filter((c) => c.name.toLowerCase().includes(q) || c.code.toLowerCase() === q || (q.length <= 2 && c.code.toLowerCase().startsWith(q)));
}

function rows(list: Country[], allowed: Set<string>, current: string | null): string {
  return list
    .map((c) => {
      const on = allowed.has(c.code);
      return `<button class="crow" data-code="${c.code}" ${on ? "disabled" : ""}>
        <span class="flag">${c.flag}</span><span class="nm">${esc(c.name)}</span>
        ${c.code === current ? '<span class="badge">current</span>' : ""}
        ${on ? '<span class="badge muted">Allowed</span>' : `<span class="code">${c.code}</span>`}</button>`;
    })
    .join("");
}

/** Searchable list; the current exit country is pinned first. */
export function renderAddList(wrap: HTMLElement, q: string, status: Status, data: Data): void {
  let list = filter(data.countries, q);
  if (!list.length) {
    wrap.innerHTML = `<p class="cap nomatch">No country matches “${esc(q.trim())}”.</p>`;
    return;
  }
  const allowed = new Set(status.config.countries);
  const current = currentExit(status);
  let html = "";
  const cur = current ? list.find((c) => c.code === current) : undefined;
  if (cur) {
    html += `<div class="clist">${rows([cur], allowed, current)}</div>`;
    list = list.filter((c) => c !== cur);
    if (list.length) html += '<div class="list-divider">All countries</div>';
  }
  if (list.length) html += `<div class="clist">${rows(list, allowed, current)}</div>`;
  wrap.innerHTML = html;
}

/** Allow `code`, then let the caller return to the main view. */
export function addCountry(code: string): void {
  const cfg = store.config();
  if (!cfg || cfg.countries.includes(code)) return;
  const codes = [...cfg.countries, code];
  popping.add(code);
  void store.apply("countries", codes, () => setCountries(codes)).then((ok) => {
    if (ok) toast(`${store.data.byCode.get(code)?.name ?? code} allowed`);
  });
}

export function wireAddView(onPick: () => void): void {
  const wrap = $("#clistWrap");
  wrap.addEventListener("click", (e) => {
    const b = (e.target as HTMLElement).closest<HTMLButtonElement>(".crow");
    if (b && !b.disabled) {
      addCountry(b.dataset.code!);
      onPick();
    }
  });
  $("#csearch").addEventListener("keydown", (e) => {
    if (e.key !== "Enter") return;
    const b = wrap.querySelector<HTMLButtonElement>(".crow:not(:disabled)");
    if (b) {
      addCountry(b.dataset.code!);
      onPick();
    }
  });
}
