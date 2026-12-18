export const EVENT_UI_TO_WASM = "EFBSIMVAR_UI_CMD";
export const EVENT_WASM_TO_UI_STATE = "EFBSIMVAR_WASM_STATE";
export const EVENT_WASM_TO_UI_SUGGESTIONS = "EFBSIMVAR_WASM_SUGGESTIONS";

export type VarKind = "avar" | "lvar" | "bvar" | "evar" | "zvar";

export type VarStatus = "pending" | "ok" | "not_found" | "bad_unit" | "error";

export interface WatchSample {
  id: number;
  kind: VarKind;
  expr: string;
  unit: string;
  status: VarStatus;
  value: string;
  numeric: number | null;
  min: number | null;
  max: number | null;
  changed: boolean;
}

export interface BackendSnapshot {
  version: string;
  connected: boolean;
  paused: boolean;
  rate_hz: number;
  message: string;
  watches: WatchSample[];
  lvar_count?: number;
  lvar_suggestions?: LVarSuggestions | null;
}

export interface LVarSuggestions {
  query: string;
  items: string[];
}

export type UiCommand =
  | { cmd: "get_state" }
  | { cmd: "add_var"; expr: string; unit: string }
  | { cmd: "remove_var"; id: number }
  | { cmd: "clear_all" }
  | { cmd: "set_paused"; paused: boolean }
  | { cmd: "set_rate_hz"; rate_hz: number }
  | { cmd: "reset_min_max" }
  | { cmd: "search_lvars"; query: string; limit?: number };

export interface PresetVar {
  label: string;
  expr: string;
  unit: string;
}

export const PRESET_VARS: PresetVar[] = [
  { label: "ALT MSL", expr: "A:INDICATED ALTITUDE", unit: "feet" },
  { label: "ALT AGL", expr: "A:PLANE ALT ABOVE GROUND", unit: "feet" },
  { label: "IAS", expr: "A:AIRSPEED INDICATED", unit: "knots" },
  { label: "GS", expr: "A:GROUND VELOCITY", unit: "knots" },
  { label: "VS", expr: "A:VERTICAL SPEED", unit: "feet per minute" },
  { label: "ENG1 RPM", expr: "A:GENERAL ENG RPM:1", unit: "rpm" },
  { label: "TITLE", expr: "A:TITLE", unit: "string" },
];

export function formatShortNumber(val: number | null): string {
  if (val === null || !Number.isFinite(val)) {
    return "--";
  }
  if (val === 0) {
    return "0";
  }
  const abs = Math.abs(val);
  if (abs >= 1e9 || (abs > 0 && abs < 1e-4)) {
    return val.toExponential(2);
  }
  if (Math.abs(val - Math.round(val)) < 1e-6 && abs < 1e12) {
    return String(Math.round(val));
  }
  return Number(val.toFixed(3)).toString();
}

export function kindBadge(kind: VarKind): string {
  switch (kind) {
    case "avar":
      return "A";
    case "lvar":
      return "L";
    case "bvar":
      return "B";
    case "evar":
      return "E";
    case "zvar":
      return "Z";
  }
}
