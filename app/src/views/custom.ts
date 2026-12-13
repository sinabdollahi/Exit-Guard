// Custom domains editor. Local while open: status events never touch it.
import { setCustom, validateCustom, type Status } from "../api.ts";
import { $, errText, esc, icon, toast } from "../dom.ts";

let lines: string[] = [];
let saved = "";
let errors = new Map<number, string>(); // 0-based line index -> message
let seq = 0;
let validating = false;
let onDone: () => void = () => {};

const text = () => lines.join("\n");
const isEntry = (l: string) => l.trim() !== "" && !l.trim().startsWith("#");

function lineEl(i: number): HTMLElement {
  const line = document.createElement("div");
  line.className = "dline";
  line.innerHTML = `<input value="${esc(lines[i])}" aria-label="Entry ${i + 1}" spellcheck="false" autocomplete="off" autocapitalize="off"><button class="x" aria-label="Remove ${esc(lines[i])}">${icon("i-x")}</button>`;
  const inp = line.querySelector("input")!;
  inp.addEventListener("input", () => {
    lines[i] = inp.value;
    void validate();
  });
  inp.addEventListener("keydown", (e) => {
    if (e.key === "Enter") {
      e.preventDefault();
      $("#dnew").focus();
    }
  });
  line.querySelector(".x")!.addEventListener("click", () => {
    lines.splice(i, 1);
    renderLines();
    void validate();
  });
  return line;
}

function renderLines(): void {
  const box = $("#dlist");
  box.replaceChildren(...lines.map((_, i) => lineEl(i)));
  showErrors();
}

/** Mark bad lines in place (keeps caret and focus). */
function showErrors(): void {
  const box = $("#dlist");
  box.querySelectorAll(".derr").forEach((m) => m.remove());
  box.querySelectorAll<HTMLElement>(".dline").forEach((line, i) => {
    const err = errors.get(i);
    line.classList.toggle("bad", !!err);
    line.querySelector("input")!.toggleAttribute("aria-invalid", !!err);
    if (err) {
      const m = document.createElement("div");
      m.className = "derr";
      m.innerHTML = `${icon("i-warn")}<span>${esc(err)}</span>`;
      line.after(m);
    }
  });
  const bad = errors.size;
  const ok = lines.filter(isEntry).length - bad;
  $("#dsum").classList.toggle("has-bad", bad > 0);
  $("#dsumText").textContent =
    `${ok} ${ok === 1 ? "entry" : "entries"}` + (bad ? `, ${bad} ${bad === 1 ? "line needs" : "lines need"} fixing before you can save` : "");
  $<HTMLButtonElement>("#dsave").disabled = bad > 0 || validating || text() === saved;
}

async function validate(): Promise<void> {
  const mine = ++seq;
  validating = true;
  showErrors();
  try {
    const errs = await validateCustom(text());
    if (mine !== seq) return;
    errors = new Map(errs.map(([n, m]) => [n - 1, m]));
  } catch (e) {
    if (mine !== seq) return;
    toast(errText(e));
  }
  validating = false;
  showErrors();
}

async function save(): Promise<void> {
  const btn = $<HTMLButtonElement>("#dsave");
  btn.disabled = true;
  try {
    const errs = await setCustom(text());
    if (errs.length) {
      errors = new Map(errs.map(([n, m]) => [n - 1, m]));
      showErrors();
      return;
    }
    saved = text();
    toast("Custom domains saved");
    onDone();
  } catch (e) {
    toast(`Couldn't save: ${errText(e)}`);
    showErrors();
  }
}

/** Build the editor once. `done` returns to the main view after saving. */
export function init(root: HTMLElement, done: () => void): void {
  onDone = done;
  root.innerHTML = `
    <p class="cap">Sites listed here get the same protection as the services. One per line: a domain, an IP address or an IP range.</p>
    <div class="dlist" id="dlist"></div>
    <form class="dadd" id="daddForm">
      <input class="field" id="dnew" placeholder="example.com" aria-label="New entry" autocomplete="off" autocapitalize="off" spellcheck="false">
      <button class="btn-plain" type="submit">Add</button>
    </form>
    <div class="dsum" id="dsum"><span class="dot"></span><span id="dsumText"></span></div>`;
  $("#daddForm", root).addEventListener("submit", (e) => {
    e.preventDefault();
    const inp = $<HTMLInputElement>("#dnew", root);
    const v = inp.value.trim();
    if (!v) return;
    lines.push(v);
    inp.value = "";
    renderLines();
    void validate();
    inp.focus();
  });
  $("#dsave").addEventListener("click", () => void save());
}

/** Load the saved list into the editor (called each time the view opens). */
export function render(_root: HTMLElement, status: Status): void {
  lines = status.config.custom.map((e) => e.value);
  saved = text();
  errors = new Map();
  $<HTMLInputElement>("#dnew").value = "";
  renderLines();
  void validate();
}
