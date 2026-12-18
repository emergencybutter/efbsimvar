//! CommBus JSON protocol shared between the Rust WASM module and the EFB UI.

use serde::{Deserialize, Serialize};

use crate::simvar::{VarKind, VarStatus};

/// Event sent from the EFB tablet UI to the Standalone WASM module.
pub const EVENT_UI_TO_WASM: &str = "EFBSIMVAR_UI_CMD";

/// Event sent from the Standalone WASM module to the EFB tablet UI with live values.
pub const EVENT_WASM_TO_UI_STATE: &str = "EFBSIMVAR_WASM_STATE";

/// Event sent from the Standalone WASM module to the EFB tablet UI with live L-Var completions.
pub const EVENT_WASM_TO_UI_SUGGESTIONS: &str = "EFBSIMVAR_WASM_SUGGESTIONS";

/// Commands sent from the EFB UI to the WASM backend.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum UiCommand {
    /// Request an immediate state snapshot.
    GetState,
    /// Add a SimVar to the watch list.
    AddVar {
        expr: String,
        #[serde(default)]
        unit: String,
    },
    /// Remove a watched SimVar by ID.
    RemoveVar { id: u32 },
    /// Remove all watched SimVars.
    ClearAll,
    /// Freeze or resume live sampling.
    SetPaused { paused: bool },
    /// Set update broadcast rate in Hz (clamped to 1..=20).
    SetRateHz { rate_hz: u32 },
    /// Reset recorded min/max values for all watched SimVars.
    ResetMinMax,
    /// Search registered live L-Vars in the active aircraft.
    #[serde(rename = "search_lvars")]
    SearchLVars {
        query: String,
        #[serde(default)]
        limit: Option<usize>,
    },
}

/// Live L-Var autocomplete suggestions broadcast from WASM to the EFB UI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LVarSuggestions {
    pub query: String,
    pub items: Vec<String>,
}

/// Live reading for one watched SimVar sent to the EFB UI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WatchSample {
    pub id: u32,
    pub kind: VarKind,
    pub expr: String,
    pub unit: String,
    pub status: VarStatus,
    pub value: String,
    pub numeric: Option<f64>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub changed: bool,
}

/// Complete state snapshot broadcast from WASM to the EFB UI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BackendSnapshot {
    pub version: String,
    pub connected: bool,
    pub paused: bool,
    pub rate_hz: u32,
    pub message: String,
    pub watches: Vec<WatchSample>,
    #[serde(default)]
    pub lvar_count: usize,
    #[serde(default)]
    pub lvar_suggestions: Option<LVarSuggestions>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_roundtrip() {
        let cmd = UiCommand::AddVar {
            expr: "A:INDICATED ALTITUDE".into(),
            unit: "feet".into(),
        };
        let json = serde_json::to_string(&cmd).unwrap();
        assert!(json.contains("\"cmd\":\"add_var\""));
        let decoded: UiCommand = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, cmd);

        let search = UiCommand::SearchLVars {
            query: "L:A32NX".into(),
            limit: Some(12),
        };
        let sjson = serde_json::to_string(&search).unwrap();
        assert!(sjson.contains("\"cmd\":\"search_lvars\""), "got {sjson}");
        let sdec: UiCommand = serde_json::from_str(&sjson).unwrap();
        assert_eq!(sdec, search);
    }

    #[test]
    fn snapshot_roundtrip() {
        let snap = BackendSnapshot {
            version: "0.1.0".into(),
            connected: true,
            paused: false,
            rate_hz: 5,
            message: String::new(),
            watches: vec![WatchSample {
                id: 1,
                kind: VarKind::AVar,
                expr: "A:INDICATED ALTITUDE".into(),
                unit: "feet".into(),
                status: VarStatus::Ok,
                value: "12500.50".into(),
                numeric: Some(12500.5),
                min: Some(12000.0),
                max: Some(12600.0),
                changed: true,
            }],
            lvar_count: 42,
            lvar_suggestions: None,
        };
        let json = serde_json::to_string(&snap).unwrap();
        let decoded: BackendSnapshot = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded, snap);
    }
}
