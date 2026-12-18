//! Pure Rust core for EFB SimVar Watcher (MSFS 2024).
//!
//! Handles SimVar expression parsing (`A:`, `L:`, `B:`, `E:`, `Z:`, indexed
//! A-Vars, and units), watched variable state with min/max tracking, JSON
//! persistence, and the CommBus JSON protocol shared with the EFB UI.

pub mod protocol;
pub mod simvar;

pub use simvar::{
    format_numeric, parse_simvar_spec, PersistedConfig, SimVarSpec, VarKind, VarReading,
    VarStatus, WatchItem, WatchList,
};
