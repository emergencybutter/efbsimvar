import {
  BackendSnapshot,
  EVENT_UI_TO_WASM,
  EVENT_WASM_TO_UI_STATE,
  EVENT_WASM_TO_UI_SUGGESTIONS,
  LVarSuggestions,
  UiCommand,
} from "./types";

interface CommBusLike {
  callWasm(eventName: string, payload: string): void;
  on(eventName: string, callback: (payload: string) => void): void;
}

declare function RegisterCommBusListener(callback?: () => void): CommBusLike;

declare function RegisterViewListener(
  listenerName: string,
  callback?: () => void
): {
  call(eventName: string, ...args: any[]): void;
  on?(eventName: string, callback: (...args: any[]) => void): void;
};

function parseCommBusJson<T>(raw: string): T {
  const cleaned = typeof raw === "string" ? raw.replace(/\0+$/, "") : String(raw);
  return JSON.parse(cleaned) as T;
}

export class WasmBridge {
  private commBus: CommBusLike | null = null;
  private readonly stateListeners = new Set<(snap: BackendSnapshot) => void>();
  private readonly suggestionListeners = new Set<(s: LVarSuggestions) => void>();
  private lastSnapshot: BackendSnapshot | null = null;

  public init(): void {
    let apiUsed = "none";

    const onReady = () => {
      const alive = SimVar.GetSimVarValue("L:EFBSIMVAR_WASM_ALIVE", "number");
      console.log(
        `[EFBSimVar] CommBus ready (api=${apiUsed}), L:EFBSIMVAR_WASM_ALIVE=${alive}`
      );
      this.send({ cmd: "get_state" });
    };

    try {
      if (typeof RegisterCommBusListener === "function") {
        apiUsed = "RegisterCommBusListener";
        this.commBus = RegisterCommBusListener(onReady);
      } else if (typeof RegisterViewListener === "function") {
        apiUsed = "RegisterViewListener(JS_LISTENER_COMM_BUS)";
        const raw = RegisterViewListener("JS_LISTENER_COMM_BUS", onReady);
        if (raw) {
          this.commBus = {
            callWasm(eventName: string, payload: string): void {
              raw.call("CALL_WASM", eventName, payload);
            },
            on(eventName: string, callback: (payload: string) => void): void {
              raw.on?.(eventName, callback);
            },
          };
        }
      } else {
        console.warn(
          "[EFBSimVar] Neither RegisterCommBusListener nor RegisterViewListener is defined"
        );
      }

      if (this.commBus) {
        this.commBus.on(EVENT_WASM_TO_UI_STATE, (raw: string) => {
          try {
            const snap = parseCommBusJson<BackendSnapshot>(raw);
            this.lastSnapshot = snap;
            this.stateListeners.forEach((cb) => cb(snap));
          } catch (e) {
            console.error("[EFBSimVar] invalid state JSON", e, raw);
          }
        });

        this.commBus.on(EVENT_WASM_TO_UI_SUGGESTIONS, (raw: string) => {
          try {
            const sug = parseCommBusJson<LVarSuggestions>(raw);
            this.suggestionListeners.forEach((cb) => cb(sug));
          } catch (e) {
            console.error("[EFBSimVar] invalid suggestions JSON", e, raw);
          }
        });

        window.setTimeout(() => {
          if (!this.lastSnapshot) {
            this.send({ cmd: "get_state" });
          }
        }, 1000);
      }
    } catch (e) {
      console.error("[EFBSimVar] failed to register CommBus listener", e);
    }
  }

  public get snapshot(): BackendSnapshot | null {
    return this.lastSnapshot;
  }

  public onState(cb: (snap: BackendSnapshot) => void): () => void {
    this.stateListeners.add(cb);
    if (this.lastSnapshot) {
      cb(this.lastSnapshot);
    }
    return () => this.stateListeners.delete(cb);
  }

  public onSuggestions(cb: (s: LVarSuggestions) => void): () => void {
    this.suggestionListeners.add(cb);
    return () => this.suggestionListeners.delete(cb);
  }

  public send(cmd: UiCommand): void {
    if (!this.commBus) {
      console.warn("[EFBSimVar] Cannot send command (commBus not ready):", cmd);
      return;
    }
    try {
      this.commBus.callWasm(EVENT_UI_TO_WASM, JSON.stringify(cmd));
    } catch (e) {
      console.error("[EFBSimVar] CommBus send failed", e);
    }
  }
}

export const wasmBridge = new WasmBridge();
