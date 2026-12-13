// Latest status from the helper plus short-lived optimistic config overrides,
// so a toggle doesn't flicker back while the 1 s poll catches up.
import type { Config, Data, Status, StatusEvent } from "./api.ts";
import { errText, toast } from "./dom.ts";

/** Keep an override this long after the helper acknowledged it. */
const SETTLE_MS = 1500;

let latest: StatusEvent | null = null;
const overrides = new Map<keyof Config, { value: unknown; until: number }>();
let rerender: () => void = () => {};
export let data: Data = { presets: [], countries: [], byCode: new Map() };

export function init(d: Data, onChange: () => void): void {
  data = d;
  rerender = onChange;
}

export function setLatest(ev: StatusEvent): void {
  latest = ev;
}

/** Status with pending local changes applied (null until the first status). */
export function current(): StatusEvent | null {
  if (!latest || "helper" in latest) return latest;
  const now = Date.now();
  const config = { ...latest.config } as Record<keyof Config, unknown>;
  for (const [k, o] of overrides) {
    if (o.until < now) overrides.delete(k);
    else config[k] = o.value;
  }
  return { ...latest, config: config as unknown as Config } satisfies Status;
}

export function config(): Config | null {
  const s = current();
  return s && !("helper" in s) ? s.config : null;
}

/** Show `value` immediately, send it, and roll back with a toast on failure. */
export async function apply<K extends keyof Config>(key: K, value: Config[K], send: () => Promise<unknown>): Promise<boolean> {
  const mine = { value: value as unknown, until: Infinity };
  overrides.set(key, mine);
  rerender();
  try {
    await send();
    mine.until = Date.now() + SETTLE_MS;
    return true;
  } catch (e) {
    // A newer change to the same key supersedes this one; leave it alone.
    if (overrides.get(key) === mine) overrides.delete(key);
    toast(`Couldn't save: ${errText(e)}`);
    rerender();
    return false;
  }
}
