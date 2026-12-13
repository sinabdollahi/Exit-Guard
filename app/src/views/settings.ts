// Settings sheet. Launch at login and Uninstall are wired in Task 14; until
// then they are shown disabled. The helper has no API to change the check
// interval yet, so it is shown read-only.
import { getVersion } from "@tauri-apps/api/app";
import type { Data, Status } from "../api.ts";
import { $ } from "../dom.ts";

export function init(root: HTMLElement, close: () => void): void {
  root.innerHTML = `
    <div class="sheet-head"><div class="title">Settings</div><button class="btn-push" id="sheetDone">Done</button></div>
    <div class="group settings">
      <div class="row plain"><span class="name">Launch at login</span><button class="switch" role="switch" aria-checked="false" aria-label="Launch at login" disabled title="Not available yet"></button></div>
      <div class="row plain"><span class="name">Check interval</span><span class="val" id="interval"></span></div>
    </div>
    <div class="foot-cap">How often Exit Guard re-checks your VPN's exit country.</div>
    <div class="group settings mt">
      <div class="about"><svg aria-hidden="true"><use href="#appicon"/></svg>
        <div class="grow"><div class="nm">Exit Guard</div><div class="ver" id="appVer">Version</div></div>
        <span class="status-dot" id="helperDot">Helper running</span>
      </div>
    </div>
    <div class="group settings mt">
      <button class="row-btn" disabled title="Not available yet">Uninstall Exit Guard…</button>
    </div>`;
  $("#sheetDone", root).addEventListener("click", close);
  getVersion()
    .then((v) => ($("#appVer", root).textContent = `Version ${v}`))
    .catch(() => {});
}

export function render(root: HTMLElement, status: Status, _data: Data): void {
  $("#interval", root).textContent = `Every ${status.config.check_interval_s} s`;
  const dot = $("#helperDot", root);
  dot.title = `Helper version ${status.version}`;
}
