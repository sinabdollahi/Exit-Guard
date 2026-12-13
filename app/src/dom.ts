/** Small DOM helpers shared by the views. */
export const $ = <T extends HTMLElement = HTMLElement>(sel: string, root: ParentNode = document): T => {
  const el = root.querySelector<T>(sel);
  if (!el) throw new Error(`missing element ${sel}`);
  return el;
};

export const esc = (s: string): string =>
  s.replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]!);

export const icon = (id: string): string => `<svg aria-hidden="true"><use href="#${id}"/></svg>`;

/** Set text with the mockup's short fade, only when it actually changes. */
export function swapText(el: HTMLElement, txt: string): void {
  if (el.dataset.txt === txt) return;
  const first = el.dataset.txt === undefined;
  el.dataset.txt = txt;
  if (first) {
    el.textContent = txt;
    return;
  }
  el.classList.add("swap");
  setTimeout(() => {
    if (el.dataset.txt === txt) el.textContent = txt;
    el.classList.remove("swap");
  }, 140);
}

let toastTimer: number | undefined;
export function toast(msg: string): void {
  const t = $("#toast");
  t.textContent = msg;
  t.classList.add("on");
  clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => t.classList.remove("on"), 1600);
}

export const errText = (e: unknown): string => (typeof e === "string" ? e : e instanceof Error ? e.message : String(e));
