// Settings sheet: Launch at login, check interval, about, Uninstall (with an
// in-panel confirm). The helper has no API to change the check interval, so
// it is shown read-only.
import { getVersion } from "@tauri-apps/api/app";
import * as api from "../api.ts";
import type { Data, Status } from "../api.ts";
import { $, toast } from "../dom.ts";
import { installError } from "./onboarding.ts";

export function init(root: HTMLElement, close: () => void, onUninstalled: () => void): void {
  root.innerHTML = `
    <div class="sheet-head"><div class="title">Settings</div><button class="btn-push" id="sheetDone">Done</button></div>
    <div class="group settings">
      <div class="row plain"><span class="name">Launch at login</span><button class="switch" id="autostart" role="switch" aria-checked="false" aria-label="Launch at login"></button></div>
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
      <button class="row-btn" id="uninstallBtn">Uninstall Exit Guard…</button>
      <div class="confirm" id="uninstallConfirm" hidden>
        <p><strong>Uninstall Exit Guard?</strong>This removes the helper, its firewall rules and your settings. Selected services will use your normal connection. You may be asked for your Mac password.</p>
        <div class="btns"><button class="btn-plain" id="uninstallCancel">Cancel</button><button class="btn-push danger" id="uninstallGo">Uninstall</button></div>
      </div>
    </div>`;
  $("#sheetDone", root).addEventListener("click", close);
  getVersion()
    .then((v) => ($("#appVer", root).textContent = `Version ${v}`))
    .catch(() => {});

  const sw = $<HTMLButtonElement>("#autostart", root);
  sw.addEventListener("click", async () => {
    const on = sw.getAttribute("aria-checked") !== "true";
    sw.setAttribute("aria-checked", String(on));
    try {
      await api.setAutostart(on);
    } catch (e) {
      sw.setAttribute("aria-checked", String(!on));
      toast(`Couldn't change: ${installError(e)}`);
    }
  });

  $("#uninstallBtn", root).addEventListener("click", () => {
    $("#uninstallBtn", root).hidden = true;
    $("#uninstallConfirm", root).hidden = false;
    $("#uninstallCancel", root).focus();
  });
  $("#uninstallCancel", root).addEventListener("click", () => {
    reset(root);
    $("#uninstallBtn", root).focus();
  });
  $("#uninstallGo", root).addEventListener("click", async () => {
    const go = $<HTMLButtonElement>("#uninstallGo", root);
    const cancel = $<HTMLButtonElement>("#uninstallCancel", root);
    go.disabled = cancel.disabled = true;
    go.textContent = "Uninstalling…";
    try {
      await api.uninstallHelper();
      reset(root);
      onUninstalled();
    } catch (e) {
      toast(installError(e, "Uninstall"));
    } finally {
      go.disabled = cancel.disabled = false;
      go.textContent = "Uninstall";
    }
  });
}

/** Called each time the sheet opens: collapse the confirm, refresh Launch at login. */
export function reset(root: HTMLElement): void {
  $("#uninstallBtn", root).hidden = false;
  $("#uninstallConfirm", root).hidden = true;
  api
    .autostart()
    .then((on) => $("#autostart", root).setAttribute("aria-checked", String(on)))
    .catch(() => {});
}

export function render(root: HTMLElement, status: Status, _data: Data): void {
  $("#interval", root).textContent = `Every ${status.config.check_interval_s} s`;
  const dot = $("#helperDot", root);
  dot.title = `Helper version ${status.version}`;
}
