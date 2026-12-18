import {
  GamepadUiView,
  RequiredProps,
  TVNode,
  UiViewProps,
} from "@efb/efb-api";
import { EventBus, FSComponent, Subject, VNode } from "@microsoft/msfs-sdk";
import { wasmBridge } from "../bridge";
import { AVAR_CATALOG, COMMON_UNITS, EVAR_CATALOG } from "../simvarCatalog";
import {
  BackendSnapshot,
  formatShortNumber,
  kindBadge,
  LVarSuggestions,
  PRESET_VARS,
  VarKind,
  WatchSample,
} from "../types";
import { ActionButton } from "./ActionButton";
import { FieldInput } from "./FieldInput";
import "./MainPage.scss";

interface MainPageProps extends RequiredProps<UiViewProps, "appViewService"> {
  bus: EventBus;
}

interface WatchRowHandles {
  root: HTMLDivElement;
  valueEl: HTMLDivElement;
  rangeEl: HTMLDivElement;
}

interface VarSuggestion {
  kind: VarKind;
  name: string;
  expr: string;
  defaultUnit: string;
}

const RATE_OPTIONS = [2, 5, 10] as const;
const MAX_SUGGESTIONS = 25;
const LVAR_SEARCH_DEBOUNCE_MS = 120;

function matchesTokens(candidateLower: string, tokens: string[]): boolean {
  for (const t of tokens) {
    if (!candidateLower.includes(t)) {
      return false;
    }
  }
  return true;
}

function searchCatalog(
  catalog: ReadonlyArray<readonly [string, string]>,
  kind: VarKind,
  prefix: string,
  needle: string,
  limit: number,
  allowEmpty = false
): VarSuggestion[] {
  const tokens = needle.split(/\s+/).filter(Boolean);
  if (tokens.length === 0) {
    if (!allowEmpty) {
      return [];
    }
    return catalog.slice(0, limit).map(([name, defaultUnit]) => ({
      kind,
      name,
      expr: `${prefix}:${name}`,
      defaultUnit,
    }));
  }
  const starts: VarSuggestion[] = [];
  const contains: VarSuggestion[] = [];

  for (const [name, defaultUnit] of catalog) {
    const lower = name.toLowerCase();
    if (!matchesTokens(lower, tokens)) {
      continue;
    }
    const item: VarSuggestion = {
      kind,
      name,
      expr: `${prefix}:${name}`,
      defaultUnit,
    };
    if (lower.startsWith(needle)) {
      starts.push(item);
    } else {
      contains.push(item);
    }
    if (starts.length >= limit && contains.length >= limit) {
      break;
    }
  }
  return starts.concat(contains).slice(0, limit);
}

function searchUnits(query: string, limit: number): string[] {
  const needle = query.trim().toLowerCase();
  if (!needle) {
    return COMMON_UNITS.slice(0, limit);
  }
  const starts: string[] = [];
  const contains: string[] = [];
  for (const u of COMMON_UNITS) {
    const lower = u.toLowerCase();
    if (lower.startsWith(needle)) {
      starts.push(u);
    } else if (lower.includes(needle)) {
      contains.push(u);
    }
  }
  return starts.concat(contains).slice(0, limit);
}

export class MainPage extends GamepadUiView<HTMLDivElement, MainPageProps> {
  public readonly tabName = MainPage.name;

  private readonly statusDotClass = Subject.create("status-dot muted");
  private readonly statusLabelClass = Subject.create("status-label muted");
  private readonly statusText = Subject.create("OFFLINE");
  private readonly versionText = Subject.create("v0.1.0");
  private readonly pauseBtnText = Subject.create("Freeze");
  private readonly pausedSub = Subject.create(false);
  private readonly messageText = Subject.create(
    "Enter any A:, L:, B:, E:, or Z: variable and press Watch."
  );
  private readonly messageClass = Subject.create("message-banner muted");
  private readonly countText = Subject.create("0 watched");
  private readonly emptyClass = Subject.create("empty-state");

  private readonly rateSub = Subject.create<number>(5);

  private readonly exprModel = Subject.create("");
  private readonly unitModel = Subject.create("");
  private readonly exprRef = FSComponent.createRef<FieldInput>();
  private readonly unitRef = FSComponent.createRef<FieldInput>();
  private readonly listRef = FSComponent.createRef<HTMLDivElement>();
  private readonly varDropdownRef = FSComponent.createRef<HTMLDivElement>();
  private readonly unitDropdownRef = FSComponent.createRef<HTMLDivElement>();

  private readonly rows = new Map<number, WatchRowHandles>();
  private paused = false;
  private unsubState: (() => void) | null = null;
  private unsubSuggestions: (() => void) | null = null;

  // Autocomplete state
  private varSuggestions: VarSuggestion[] = [];
  private varActiveIdx = -1;
  private varFocused = false;
  private lastExprQuery = "";
  private liveLVarMatches: string[] = [];
  private lvarSearchTimer: number | null = null;
  private varBlurTimer: number | null = null;

  private unitSuggestions: string[] = [];
  private unitActiveIdx = -1;
  private unitFocused = false;
  private unitBlurTimer: number | null = null;

  public onAfterRender(node: VNode): void {
    super.onAfterRender(node);
    this.unsubState = wasmBridge.onState((snap) => this.applySnapshot(snap));
    this.unsubSuggestions = wasmBridge.onSuggestions((sug) =>
      this.applyLVarSuggestions(sug)
    );
    wasmBridge.send({ cmd: "get_state" });
  }

  public destroy(): void {
    if (this.unsubState) {
      this.unsubState();
      this.unsubState = null;
    }
    if (this.unsubSuggestions) {
      this.unsubSuggestions();
      this.unsubSuggestions = null;
    }
    if (this.lvarSearchTimer !== null) {
      window.clearTimeout(this.lvarSearchTimer);
    }
    if (this.varBlurTimer !== null) {
      window.clearTimeout(this.varBlurTimer);
    }
    if (this.unitBlurTimer !== null) {
      window.clearTimeout(this.unitBlurTimer);
    }
    this.rows.clear();
    super.destroy();
  }

  private applySnapshot(snap: BackendSnapshot): void {
    const lvarCount = snap.lvar_count ?? 0;
    this.versionText.set(`v${snap.version} | ${lvarCount} LVars`);
    this.paused = snap.paused;
    this.rateSub.set(snap.rate_hz);

    if (snap.lvar_suggestions) {
      this.applyLVarSuggestions(snap.lvar_suggestions);
    }

    if (!snap.connected) {
      this.statusDotClass.set("status-dot red");
      this.statusLabelClass.set("status-label red");
      this.statusText.set("DISCONNECTED");
    } else if (snap.paused) {
      this.statusDotClass.set("status-dot amber");
      this.statusLabelClass.set("status-label amber");
      this.statusText.set("FROZEN");
    } else {
      this.statusDotClass.set("status-dot green");
      this.statusLabelClass.set("status-label green");
      this.statusText.set("LIVE");
    }

    this.pauseBtnText.set(snap.paused ? "Resume" : "Freeze");
    this.pausedSub.set(snap.paused);

    if (snap.message) {
      this.messageText.set(snap.message);
      this.messageClass.set("message-banner bad");
    } else {
      this.messageText.set(
        "Supports A:, L:, B:, E:, Z: vars, indexed A-Vars (e.g. GENERAL ENG RPM:1), and string units."
      );
      this.messageClass.set("message-banner muted");
    }

    const n = snap.watches.length;
    this.countText.set(n === 1 ? "1 watched" : `${n} watched`);
    this.emptyClass.set(n === 0 ? "empty-state" : "empty-state hidden");

    this.reconcileRows(snap.watches);
  }

  private reconcileRows(watches: WatchSample[]): void {
    const container = this.listRef.getOrDefault();
    if (!container) {
      return;
    }

    const activeIds = new Set<number>(watches.map((w) => w.id));
    for (const [id, handle] of this.rows.entries()) {
      if (!activeIds.has(id)) {
        handle.root.remove();
        this.rows.delete(id);
      }
    }

    for (const sample of watches) {
      let handle = this.rows.get(sample.id);
      if (!handle) {
        handle = this.createRow(sample);
        this.rows.set(sample.id, handle);
        container.appendChild(handle.root);
      }
      this.updateRow(handle, sample);
    }
  }

  private createRow(sample: WatchSample): WatchRowHandles {
    const root = document.createElement("div");
    root.className = "watch-row";

    const left = document.createElement("div");
    left.className = "watch-meta";

    const topLine = document.createElement("div");
    topLine.className = "watch-title-line";

    const badge = document.createElement("span");
    badge.className = `kind-badge kind-${sample.kind}`;
    badge.textContent = kindBadge(sample.kind);

    const nameEl = document.createElement("span");
    nameEl.className = "watch-expr";
    nameEl.textContent = sample.expr.replace(/^[A-Za-z]:/, "");

    topLine.appendChild(badge);
    topLine.appendChild(nameEl);

    const subLine = document.createElement("div");
    subLine.className = "watch-sub-line";

    const unitEl = document.createElement("span");
    unitEl.className = "watch-unit";
    unitEl.textContent = sample.unit;

    const rangeEl = document.createElement("div");
    rangeEl.className = "watch-range";

    subLine.appendChild(unitEl);
    subLine.appendChild(rangeEl);

    left.appendChild(topLine);
    left.appendChild(subLine);

    const right = document.createElement("div");
    right.className = "watch-right";

    const valueEl = document.createElement("div");
    valueEl.className = "watch-value";
    valueEl.textContent = sample.value;

    const removeBtn = document.createElement("button");
    removeBtn.type = "button";
    removeBtn.className = "remove-btn";
    removeBtn.textContent = "X";
    removeBtn.addEventListener("click", (e) => {
      e.stopPropagation();
      wasmBridge.send({ cmd: "remove_var", id: sample.id });
    });

    right.appendChild(valueEl);
    right.appendChild(removeBtn);

    root.appendChild(left);
    root.appendChild(right);

    return { root, valueEl, rangeEl };
  }

  private updateRow(handle: WatchRowHandles, sample: WatchSample): void {
    handle.valueEl.textContent = sample.value;
    if (sample.status === "ok") {
      handle.valueEl.className = sample.changed
        ? "watch-value ok changed"
        : "watch-value ok";
    } else if (sample.status === "pending") {
      handle.valueEl.className = "watch-value pending";
    } else if (sample.status === "not_found" || sample.status === "bad_unit") {
      handle.valueEl.className = "watch-value warn";
    } else {
      handle.valueEl.className = "watch-value err";
    }

    if (sample.min !== null && sample.max !== null) {
      handle.rangeEl.textContent = `min ${formatShortNumber(sample.min)} | max ${formatShortNumber(sample.max)}`;
    } else {
      handle.rangeEl.textContent = "";
    }
  }

  // --- SimVar Autocomplete ---

  private applyLVarSuggestions(sug: LVarSuggestions): void {
    if (sug.query !== this.lastExprQuery) {
      return;
    }
    this.liveLVarMatches = sug.items;
    this.rebuildVarSuggestions(this.lastExprQuery);
  }

  private updateVarAutocomplete(raw: string): void {
    const trimmed = raw.trim();
    this.lastExprQuery = trimmed;
    this.liveLVarMatches = [];

    if (this.lvarSearchTimer !== null) {
      window.clearTimeout(this.lvarSearchTimer);
      this.lvarSearchTimer = null;
    }

    if (!trimmed) {
      this.hideVarDropdown();
      return;
    }

    const upper = trimmed.toUpperCase();
    const isExplicitL = upper.startsWith("L:") && !upper.startsWith("L:1:");
    const isExplicitA = upper.startsWith("A:");
    const isExplicitE = upper.startsWith("E:");
    const isExplicitOther =
      upper.startsWith("B:") ||
      upper.startsWith("Z:") ||
      upper.startsWith("L:1:");

    this.rebuildVarSuggestions(trimmed);

    // Query live L-Vars from WASM when prefix is L: or when no prefix is given (2+ chars).
    if (isExplicitL || (!isExplicitA && !isExplicitE && !isExplicitOther && trimmed.length >= 2)) {
      const limit = isExplicitL ? MAX_SUGGESTIONS : 6;
      this.lvarSearchTimer = window.setTimeout(() => {
        wasmBridge.send({ cmd: "search_lvars", query: trimmed, limit });
      }, LVAR_SEARCH_DEBOUNCE_MS);
    }
  }

  private rebuildVarSuggestions(trimmed: string): void {
    if (!this.varFocused || !trimmed) {
      this.hideVarDropdown();
      return;
    }

    const upper = trimmed.toUpperCase();
    let results: VarSuggestion[] = [];

    if (upper.startsWith("L:") && !upper.startsWith("L:1:")) {
      results = this.liveLVarMatches.slice(0, MAX_SUGGESTIONS).map((name) => ({
        kind: "lvar",
        name,
        expr: `L:${name}`,
        defaultUnit: "number",
      }));
    } else if (upper.startsWith("A:")) {
      const needle = trimmed.slice(2).trim().toLowerCase();
      results = searchCatalog(AVAR_CATALOG, "avar", "A", needle, MAX_SUGGESTIONS, true);
    } else if (upper.startsWith("E:")) {
      const needle = trimmed.slice(2).trim().toLowerCase();
      results = searchCatalog(EVAR_CATALOG, "evar", "E", needle, MAX_SUGGESTIONS, true);
    } else if (
      upper.startsWith("B:") ||
      upper.startsWith("Z:") ||
      upper.startsWith("L:1:")
    ) {
      results = [];
    } else {
      const needle = trimmed.toLowerCase();
      const lMatches: VarSuggestion[] = this.liveLVarMatches
        .slice(0, 6)
        .map((name) => ({
          kind: "lvar",
          name,
          expr: `L:${name}`,
          defaultUnit: "number",
        }));
      const remaining = MAX_SUGGESTIONS - lMatches.length;
      const aMatches = searchCatalog(
        AVAR_CATALOG,
        "avar",
        "A",
        needle,
        remaining
      );
      const eMatches =
        aMatches.length < remaining
          ? searchCatalog(
              EVAR_CATALOG,
              "evar",
              "E",
              needle,
              remaining - aMatches.length
            )
          : [];
      results = [...aMatches, ...eMatches, ...lMatches].slice(0, MAX_SUGGESTIONS);
    }

    this.varSuggestions = results;
    this.varActiveIdx = -1;
    this.renderVarDropdown();
  }

  private renderVarDropdown(): void {
    const el = this.varDropdownRef.getOrDefault();
    if (!el) {
      return;
    }
    el.innerHTML = "";
    if (!this.varFocused || this.varSuggestions.length === 0) {
      el.classList.add("hidden");
      return;
    }

    this.varSuggestions.forEach((sug, idx) => {
      const row = document.createElement("div");
      row.className =
        idx === this.varActiveIdx ? "ac-item active" : "ac-item";

      const left = document.createElement("div");
      left.className = "ac-left";

      const badge = document.createElement("span");
      badge.className = `kind-badge kind-${sug.kind} sm`;
      badge.textContent = kindBadge(sug.kind);

      const nameEl = document.createElement("span");
      nameEl.className = "ac-name";
      nameEl.textContent = sug.name;

      left.appendChild(badge);
      left.appendChild(nameEl);
      row.appendChild(left);

      if (sug.defaultUnit) {
        const unitEl = document.createElement("span");
        unitEl.className = "ac-unit";
        unitEl.textContent = sug.defaultUnit;
        row.appendChild(unitEl);
      }

      row.addEventListener("mousedown", (e) => {
        e.preventDefault();
        e.stopPropagation();
        this.acceptVarSuggestion(sug);
      });
      row.addEventListener("click", (e) => {
        e.stopPropagation();
        this.acceptVarSuggestion(sug);
      });

      el.appendChild(row);
    });

    el.classList.remove("hidden");
  }

  private acceptVarSuggestion(sug: VarSuggestion): void {
    this.exprModel.set(sug.expr);
    if (sug.defaultUnit) {
      this.unitModel.set(sug.defaultUnit);
    }
    this.hideVarDropdown();
  }

  private hideVarDropdown(): void {
    this.varSuggestions = [];
    this.varActiveIdx = -1;
    const el = this.varDropdownRef.getOrDefault();
    if (el) {
      el.classList.add("hidden");
      el.innerHTML = "";
    }
  }

  // --- Unit Autocomplete ---

  private updateUnitAutocomplete(raw: string): void {
    if (!this.unitFocused) {
      this.hideUnitDropdown();
      return;
    }
    this.unitSuggestions = searchUnits(raw, 10);
    this.unitActiveIdx = -1;
    this.renderUnitDropdown();
  }

  private renderUnitDropdown(): void {
    const el = this.unitDropdownRef.getOrDefault();
    if (!el) {
      return;
    }
    el.innerHTML = "";
    if (!this.unitFocused || this.unitSuggestions.length === 0) {
      el.classList.add("hidden");
      return;
    }

    this.unitSuggestions.forEach((unit, idx) => {
      const row = document.createElement("div");
      row.className =
        idx === this.unitActiveIdx ? "ac-item active" : "ac-item";

      const nameEl = document.createElement("span");
      nameEl.className = "ac-name";
      nameEl.textContent = unit;
      row.appendChild(nameEl);

      row.addEventListener("mousedown", (e) => {
        e.preventDefault();
        e.stopPropagation();
        this.acceptUnitSuggestion(unit);
      });
      row.addEventListener("click", (e) => {
        e.stopPropagation();
        this.acceptUnitSuggestion(unit);
      });

      el.appendChild(row);
    });

    el.classList.remove("hidden");
  }

  private acceptUnitSuggestion(unit: string): void {
    this.unitModel.set(unit);
    this.hideUnitDropdown();
  }

  private hideUnitDropdown(): void {
    this.unitSuggestions = [];
    this.unitActiveIdx = -1;
    const el = this.unitDropdownRef.getOrDefault();
    if (el) {
      el.classList.add("hidden");
      el.innerHTML = "";
    }
  }

  // --- Handlers ---

  private readonly handleAdd = (): void => {
    this.hideVarDropdown();
    this.hideUnitDropdown();
    const expr = (this.exprRef.getOrDefault()?.value ?? this.exprModel.get()).trim();
    const unit = (this.unitRef.getOrDefault()?.value ?? this.unitModel.get()).trim();
    if (!expr) {
      this.messageText.set("Enter a SimVar name to watch.");
      this.messageClass.set("message-banner bad");
      return;
    }
    wasmBridge.send({ cmd: "add_var", expr, unit });
    this.exprModel.set("");
    this.unitModel.set("");
  };

  private readonly handleExprKeyDown = (e: KeyboardEvent): void => {
    if (this.varSuggestions.length > 0) {
      if (e.key === "ArrowDown") {
        e.preventDefault();
        this.varActiveIdx =
          (this.varActiveIdx + 1) % this.varSuggestions.length;
        this.renderVarDropdown();
        return;
      }
      if (e.key === "ArrowUp") {
        e.preventDefault();
        this.varActiveIdx =
          this.varActiveIdx <= 0
            ? this.varSuggestions.length - 1
            : this.varActiveIdx - 1;
        this.renderVarDropdown();
        return;
      }
      if (e.key === "Tab") {
        e.preventDefault();
        const pick =
          this.varSuggestions[this.varActiveIdx >= 0 ? this.varActiveIdx : 0];
        if (pick) {
          this.acceptVarSuggestion(pick);
        }
        return;
      }
      if (e.key === "Escape") {
        e.preventDefault();
        this.hideVarDropdown();
        return;
      }
      if (e.key === "Enter" && this.varActiveIdx >= 0) {
        e.preventDefault();
        this.acceptVarSuggestion(this.varSuggestions[this.varActiveIdx]);
        return;
      }
    }
    if (e.key === "Enter") {
      (e.target as HTMLInputElement | null)?.blur();
      this.handleAdd();
    }
  };

  private readonly handleUnitKeyDown = (e: KeyboardEvent): void => {
    if (this.unitSuggestions.length > 0) {
      if (e.key === "ArrowDown") {
        e.preventDefault();
        this.unitActiveIdx =
          (this.unitActiveIdx + 1) % this.unitSuggestions.length;
        this.renderUnitDropdown();
        return;
      }
      if (e.key === "ArrowUp") {
        e.preventDefault();
        this.unitActiveIdx =
          this.unitActiveIdx <= 0
            ? this.unitSuggestions.length - 1
            : this.unitActiveIdx - 1;
        this.renderUnitDropdown();
        return;
      }
      if (e.key === "Tab") {
        e.preventDefault();
        const pick =
          this.unitSuggestions[this.unitActiveIdx >= 0 ? this.unitActiveIdx : 0];
        if (pick) {
          this.acceptUnitSuggestion(pick);
        }
        return;
      }
      if (e.key === "Escape") {
        e.preventDefault();
        this.hideUnitDropdown();
        return;
      }
      if (e.key === "Enter" && this.unitActiveIdx >= 0) {
        e.preventDefault();
        this.acceptUnitSuggestion(this.unitSuggestions[this.unitActiveIdx]);
        return;
      }
    }
    if (e.key === "Enter") {
      (e.target as HTMLInputElement | null)?.blur();
      this.handleAdd();
    }
  };

  private readonly handleTogglePause = (): void => {
    wasmBridge.send({ cmd: "set_paused", paused: !this.paused });
  };

  private readonly handleResetMinMax = (): void => {
    wasmBridge.send({ cmd: "reset_min_max" });
  };

  private readonly handleClearAll = (): void => {
    wasmBridge.send({ cmd: "clear_all" });
  };

  public render(): TVNode<HTMLDivElement> {
    return (
      <div ref={this.gamepadUiViewRef} class="main-page">
        <div class="header-bar">
          <div class="status-group">
            <div class={this.statusDotClass} />
            <div class={this.statusLabelClass}>{this.statusText}</div>
            <div class="version-badge">{this.versionText}</div>
          </div>
          <div class="header-controls">
            <div class="rate-segment">
              {RATE_OPTIONS.map((hz) => (
                <ActionButton
                  class={{
                    "seg-btn": true,
                    active: this.rateSub.map((cur) => cur === hz),
                  }}
                  onClick={() => wasmBridge.send({ cmd: "set_rate_hz", rate_hz: hz })}
                >
                  {`${hz}Hz`}
                </ActionButton>
              ))}
            </div>
            <ActionButton
              class={{
                "ctrl-btn": true,
                resume: this.pausedSub,
              }}
              onClick={this.handleTogglePause}
            >
              {this.pauseBtnText}
            </ActionButton>
            <ActionButton
              class="ctrl-btn"
              onClick={this.handleResetMinMax}
            >
              Reset Min/Max
            </ActionButton>
            <ActionButton
              class="ctrl-btn danger"
              onClick={this.handleClearAll}
            >
              Clear
            </ActionButton>
          </div>
        </div>

        <div class={this.messageClass}>{this.messageText}</div>

        <div class="add-card">
          <div class="add-row">
            <div class="field-group expr-field">
              <div class="field-label">SIMVAR</div>
              <FieldInput
                ref={this.exprRef}
                class="text-input"
                model={this.exprModel}
                placeholder="A:INDICATED ALTITUDE or L:MY_VAR"
                maxLength={128}
                onFocusIn={() => {
                  if (this.varBlurTimer !== null) {
                    window.clearTimeout(this.varBlurTimer);
                    this.varBlurTimer = null;
                  }
                  this.varFocused = true;
                  this.updateVarAutocomplete(this.exprModel.get());
                }}
                onFocusOut={() => {
                  this.varBlurTimer = window.setTimeout(() => {
                    this.varFocused = false;
                    this.hideVarDropdown();
                  }, 180);
                }}
                onInput={(el) => this.updateVarAutocomplete(el.value)}
                onKeyDown={this.handleExprKeyDown}
              />
              <div ref={this.varDropdownRef} class="ac-dropdown hidden" />
            </div>
            <div class="field-group unit-field">
              <div class="field-label">UNIT</div>
              <FieldInput
                ref={this.unitRef}
                class="text-input"
                model={this.unitModel}
                placeholder="number / feet / string"
                maxLength={48}
                onFocusIn={() => {
                  if (this.unitBlurTimer !== null) {
                    window.clearTimeout(this.unitBlurTimer);
                    this.unitBlurTimer = null;
                  }
                  this.unitFocused = true;
                  this.updateUnitAutocomplete(this.unitModel.get());
                }}
                onFocusOut={() => {
                  this.unitBlurTimer = window.setTimeout(() => {
                    this.unitFocused = false;
                    this.hideUnitDropdown();
                  }, 180);
                }}
                onInput={(el) => this.updateUnitAutocomplete(el.value)}
                onKeyDown={this.handleUnitKeyDown}
              />
              <div ref={this.unitDropdownRef} class="ac-dropdown hidden" />
            </div>
            <ActionButton class="watch-btn" onClick={this.handleAdd}>
              Watch
            </ActionButton>
          </div>

          <div class="presets-row">
            <span class="presets-label">Quick add:</span>
            {PRESET_VARS.map((preset) => (
              <ActionButton
                class="preset-pill"
                onClick={() =>
                  wasmBridge.send({
                    cmd: "add_var",
                    expr: preset.expr,
                    unit: preset.unit,
                  })
                }
              >
                {preset.label}
              </ActionButton>
            ))}
          </div>
        </div>

        <div class="list-header">
          <span class="list-title">WATCHED VARIABLES</span>
          <span class="list-count">{this.countText}</span>
        </div>

        <div class="watch-scroll">
          <div class={this.emptyClass}>
            No SimVars watched yet. Enter a variable above or tap a quick-add pill.
          </div>
          <div ref={this.listRef} class="watch-list" />
        </div>
      </div>
    );
  }
}
