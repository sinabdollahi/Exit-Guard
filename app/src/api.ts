import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export interface CustomEntry {
  kind: "Host" | "Ip" | "Net";
  value: string;
}

export interface Config {
  enabled: boolean;
  services: string[];
  custom: CustomEntry[];
  countries: string[];
  check_interval_s: number;
}

export interface Status {
  version: string;
  state: "disabled" | "blocked" | "allowed";
  reason: string | null;
  ifname: string | null;
  exit_ip: string | null;
  loc: string | null;
  last_check_unix: number | null;
  last_error: string | null;
  ip_counts: Record<string, number>;
  config: Config;
  custom_errors: [number, string][];
}

export type HelperProblem = { helper: "missing" | "error" };
export type StatusEvent = Status | HelperProblem;

export interface Service {
  id: string;
  name: string;
  hosts: string[];
  seeds: string[];
  note: string | null;
}

export interface Country {
  code: string;
  name: string;
  flag: string;
}

export interface Data {
  presets: Service[];
  countries: Country[];
  byCode: Map<string, Country>;
}

export const isProblem = (e: StatusEvent): e is HelperProblem => "helper" in e;

export const status = () => invoke<Status>("status");
export const presets = () => invoke<Service[]>("presets");
export const countries = async (): Promise<Country[]> =>
  (await invoke<[string, string, string][]>("countries")).map(([code, name, flag]) => ({ code, name, flag }));
export const setEnabled = (enabled: boolean) => invoke<void>("set_enabled", { enabled });
export const setServices = (ids: string[]) => invoke<void>("set_services", { ids });
/** Saves when valid; otherwise returns the line errors and saves nothing. */
export const setCustom = (lines: string) => invoke<[number, string][]>("set_custom", { lines });
/** Parse-only: never talks to the helper. */
export const validateCustom = (lines: string) => invoke<[number, string][]>("validate_custom", { lines });
export const setCountries = (codes: string[]) => invoke<void>("set_countries", { codes });
export const quit = () => invoke<void>("quit");

export type HelperState =
  | { state: "missing" | "unresponsive" }
  | { state: "running" | "outdated"; version: string };
/** Error value when the user dismisses the admin password prompt. */
export const CANCELLED = "cancelled";
export const helperState = () => invoke<HelperState>("helper_state");
/** Installs or updates the helper; asks for the Mac password once. */
export const installHelper = () => invoke<void>("install_helper");
export const uninstallHelper = () => invoke<void>("uninstall_helper");
/** Current VPN exit country, only when a full tunnel is up (else null). */
export const exitCountry = () => invoke<string | null>("exit_country");
export const autostart = () => invoke<boolean>("autostart");
export const setAutostart = (on: boolean) => invoke<void>("set_autostart", { on });
export const showWindow = () => invoke<void>("show_window");

export const onStatus = (cb: (e: StatusEvent) => void): Promise<UnlistenFn> =>
  listen<StatusEvent>("status", (e) => cb(e.payload));
