import { listen } from "@tauri-apps/api/event";

const out = document.getElementById("out")!;

listen<{ helper?: string; state?: string }>("status", (e) => {
  const p = e.payload;
  out.textContent = p.helper ? `helper: ${p.helper}` : `state: ${p.state}`;
});
