//! SimVar specification parsing, watch list management, and persistence.

use serde::{Deserialize, Serialize};

use crate::protocol::WatchSample;

/// Default broadcast update rate in Hz.
pub const DEFAULT_RATE_HZ: u32 = 5;
/// Maximum number of simultaneously watched SimVars.
pub const MAX_WATCHES: usize = 64;

/// MSFS 2024 variable namespace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VarKind {
    AVar,
    LVar,
    BVar,
    EVar,
    ZVar,
}

impl VarKind {
    pub fn prefix(self) -> &'static str {
        match self {
            VarKind::AVar => "A",
            VarKind::LVar => "L",
            VarKind::BVar => "B",
            VarKind::EVar => "E",
            VarKind::ZVar => "Z",
        }
    }
}

/// Resolution / read status of a watched variable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VarStatus {
    Pending,
    Ok,
    NotFound,
    BadUnit,
    Error,
}

/// Parsed SimVar specification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimVarSpec {
    pub kind: VarKind,
    /// Base variable name (without prefix or `:index`).
    pub name: String,
    /// Optional 1-based index for indexed A-Vars (e.g. `GENERAL ENG RPM:1`).
    pub index: Option<u32>,
    /// Unit name (e.g. `feet`, `knots`, `number`, `Bool`, `string`).
    pub unit: String,
    /// True if the requested unit is a string type (`string`).
    pub is_string: bool,
}

impl SimVarSpec {
    /// Canonical display expression, e.g. `A:GENERAL ENG RPM:1` or `L:MY_VAR`.
    pub fn canonical_expr(&self) -> String {
        match self.index {
            Some(idx) => format!("{}:{}:{}", self.kind.prefix(), self.name, idx),
            None => format!("{}:{}", self.kind.prefix(), self.name),
        }
    }
}

/// Parses a user-entered SimVar expression and optional unit string.
///
/// Supported formats:
/// - `INDICATED ALTITUDE` (defaults to `A:`)
/// - `A:INDICATED ALTITUDE`
/// - `A:GENERAL ENG RPM:1` or `GENERAL ENG RPM:1`
/// - `L:WT_VNAV_TOD_DISTANCE`
/// - `B:AUTOPILOT_ALTITUDE_LOCK`
/// - `E:ZULU TIME`
/// - `Z:MY_LOCAL` or `L:1:MY_LOCAL`
/// - Inline unit: `A:INDICATED ALTITUDE, feet` (used when `raw_unit` is blank)
/// - Optional surrounding parentheses like `(A:INDICATED ALTITUDE, feet)`
pub fn parse_simvar_spec(raw_expr: &str, raw_unit: &str) -> Result<SimVarSpec, String> {
    let mut expr = raw_expr.trim();
    if expr.starts_with('(') && expr.ends_with(')') && expr.len() >= 2 {
        expr = expr[1..expr.len() - 1].trim();
    }

    let mut unit = raw_unit.trim().to_string();
    if let Some((left, right)) = expr.split_once(',') {
        expr = left.trim();
        if unit.is_empty() {
            unit = right.trim().to_string();
        }
    }

    if expr.is_empty() {
        return Err("Enter a SimVar name.".into());
    }

    // Parse namespace prefix.
    let (kind, rest) = if let Some(r) = strip_prefix_ci(expr, "L:1:") {
        (VarKind::ZVar, r)
    } else if let Some(r) = strip_prefix_ci(expr, "A:") {
        (VarKind::AVar, r)
    } else if let Some(r) = strip_prefix_ci(expr, "L:") {
        (VarKind::LVar, r)
    } else if let Some(r) = strip_prefix_ci(expr, "B:") {
        (VarKind::BVar, r)
    } else if let Some(r) = strip_prefix_ci(expr, "E:") {
        (VarKind::EVar, r)
    } else if let Some(r) = strip_prefix_ci(expr, "Z:") {
        (VarKind::ZVar, r)
    } else {
        (VarKind::AVar, expr)
    };

    let rest = rest.trim();
    if rest.is_empty() {
        return Err("SimVar name cannot be empty.".into());
    }

    // Parse optional `:index` suffix for A-Vars (e.g., `GENERAL ENG RPM:1`).
    let (name, index) = if kind == VarKind::AVar {
        if let Some((base, idx_str)) = rest.rsplit_once(':') {
            let idx_str = idx_str.trim();
            if idx_str.is_empty() {
                return Err("SimVar index after ':' cannot be empty.".into());
            }
            let idx = idx_str
                .parse::<u32>()
                .map_err(|_| format!("Invalid SimVar index '{idx_str}'."))?;
            let base = base.trim();
            if base.is_empty() {
                return Err("SimVar name before ':' cannot be empty.".into());
            }
            (base.to_string(), Some(idx))
        } else {
            (rest.to_string(), None)
        }
    } else {
        (rest.to_string(), None)
    };

    if unit.is_empty() {
        unit = "number".to_string();
    }
    let is_string = unit.eq_ignore_ascii_case("string");

    Ok(SimVarSpec {
        kind,
        name,
        index,
        unit,
        is_string,
    })
}

fn strip_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    if s.len() >= prefix.len() && s[..prefix.len()].eq_ignore_ascii_case(prefix) {
        Some(&s[prefix.len()..])
    } else {
        None
    }
}

/// Formats a numeric SimVar reading cleanly for display.
pub fn format_numeric(val: f64) -> String {
    if !val.is_finite() {
        return "NaN".into();
    }
    if val == 0.0 {
        return "0".into();
    }
    let abs = val.abs();
    if abs >= 1e9 || (abs > 0.0 && abs < 1e-4) {
        return format!("{val:.4e}");
    }
    // Check if effectively an integer.
    let rounded = val.round();
    if (val - rounded).abs() < 1e-6 && abs < 1e12 {
        return format!("{}", rounded as i64);
    }
    // Otherwise format with up to 4 decimal places, trimming trailing zeros.
    let s = format!("{val:.4}");
    let trimmed = s.trim_end_matches('0').trim_end_matches('.');
    if trimmed == "-0" {
        "0".into()
    } else {
        trimmed.into()
    }
}

/// Result of sampling a single SimVar from MSFS.
#[derive(Debug, Clone, PartialEq)]
pub enum VarReading {
    Numeric(f64),
    Text(String),
    Status(VarStatus),
}

/// Runtime state of a watched SimVar.
#[derive(Debug, Clone)]
pub struct WatchItem {
    pub id: u32,
    pub spec: SimVarSpec,
    pub status: VarStatus,
    pub value: String,
    pub numeric: Option<f64>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub changed: bool,
}

impl WatchItem {
    pub fn new(id: u32, spec: SimVarSpec) -> Self {
        Self {
            id,
            spec,
            status: VarStatus::Pending,
            value: "--".into(),
            numeric: None,
            min: None,
            max: None,
            changed: false,
        }
    }

    pub fn apply_reading(&mut self, reading: VarReading) {
        match reading {
            VarReading::Numeric(v) => {
                let formatted = format_numeric(v);
                self.changed = self.status == VarStatus::Ok && self.value != formatted;
                self.status = VarStatus::Ok;
                self.value = formatted;
                self.numeric = Some(v);
                if v.is_finite() {
                    self.min = Some(match self.min {
                        Some(m) => m.min(v),
                        None => v,
                    });
                    self.max = Some(match self.max {
                        Some(m) => m.max(v),
                        None => v,
                    });
                }
            }
            VarReading::Text(s) => {
                self.changed = self.status == VarStatus::Ok && self.value != s;
                self.status = VarStatus::Ok;
                self.value = s;
                self.numeric = None;
            }
            VarReading::Status(st) => {
                self.changed = false;
                self.status = st;
                self.value = match st {
                    VarStatus::Pending => "--".into(),
                    VarStatus::NotFound => "NOT FOUND".into(),
                    VarStatus::BadUnit => "BAD UNIT".into(),
                    VarStatus::Error => "ERROR".into(),
                    VarStatus::Ok => self.value.clone(),
                };
                self.numeric = None;
            }
        }
    }

    pub fn reset_min_max(&mut self) {
        self.min = self.numeric.filter(|v| v.is_finite());
        self.max = self.numeric.filter(|v| v.is_finite());
    }

    pub fn to_sample(&self) -> WatchSample {
        WatchSample {
            id: self.id,
            kind: self.spec.kind,
            expr: self.spec.canonical_expr(),
            unit: self.spec.unit.clone(),
            status: self.status,
            value: self.value.clone(),
            numeric: self.numeric,
            min: self.min,
            max: self.max,
            changed: self.changed,
        }
    }
}

/// Persisted entry saved to `\work\efbsimvar.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistedEntry {
    pub expr: String,
    pub unit: String,
}

/// Persisted configuration saved to `\work\efbsimvar.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersistedConfig {
    #[serde(default = "default_rate_hz")]
    pub rate_hz: u32,
    #[serde(default)]
    pub watches: Vec<PersistedEntry>,
}

fn default_rate_hz() -> u32 {
    DEFAULT_RATE_HZ
}

impl Default for PersistedConfig {
    fn default() -> Self {
        Self {
            rate_hz: DEFAULT_RATE_HZ,
            watches: Vec::new(),
        }
    }
}

/// Collection of watched SimVars with ID allocation and persistence helpers.
#[derive(Debug, Clone)]
pub struct WatchList {
    next_id: u32,
    pub rate_hz: u32,
    pub items: Vec<WatchItem>,
}

impl Default for WatchList {
    fn default() -> Self {
        Self {
            next_id: 1,
            rate_hz: DEFAULT_RATE_HZ,
            items: Vec::new(),
        }
    }
}

impl WatchList {
    pub fn from_persisted(cfg: &PersistedConfig) -> Self {
        let mut list = Self {
            next_id: 1,
            rate_hz: cfg.rate_hz.clamp(1, 20),
            items: Vec::new(),
        };
        for entry in &cfg.watches {
            let _ = list.add(&entry.expr, &entry.unit);
        }
        list
    }

    pub fn to_persisted(&self) -> PersistedConfig {
        PersistedConfig {
            rate_hz: self.rate_hz,
            watches: self
                .items
                .iter()
                .map(|w| PersistedEntry {
                    expr: w.spec.canonical_expr(),
                    unit: w.spec.unit.clone(),
                })
                .collect(),
        }
    }

    pub fn parse_json(text: &str) -> Self {
        serde_json::from_str::<PersistedConfig>(text)
            .map(|cfg| Self::from_persisted(&cfg))
            .unwrap_or_default()
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(&self.to_persisted()).unwrap_or_else(|_| "{}".into())
    }

    pub fn set_rate_hz(&mut self, rate_hz: u32) {
        self.rate_hz = rate_hz.clamp(1, 20);
    }

    pub fn add(&mut self, raw_expr: &str, raw_unit: &str) -> Result<u32, String> {
        if self.items.len() >= MAX_WATCHES {
            return Err(format!("Watch list is full (max {MAX_WATCHES} variables)."));
        }
        let spec = parse_simvar_spec(raw_expr, raw_unit)?;
        // Prevent exact duplicate (same kind, name, index, and unit).
        if self.items.iter().any(|w| {
            w.spec.kind == spec.kind
                && w.spec.name.eq_ignore_ascii_case(&spec.name)
                && w.spec.index == spec.index
                && w.spec.unit.eq_ignore_ascii_case(&spec.unit)
        }) {
            return Err(format!(
                "Already watching {} ({}).",
                spec.canonical_expr(),
                spec.unit
            ));
        }
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        self.items.push(WatchItem::new(id, spec));
        Ok(id)
    }

    pub fn remove(&mut self, id: u32) -> bool {
        let before = self.items.len();
        self.items.retain(|w| w.id != id);
        self.items.len() != before
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    pub fn reset_min_max(&mut self) {
        for item in &mut self.items {
            item.reset_min_max();
        }
    }

    pub fn samples(&self) -> Vec<WatchSample> {
        self.items.iter().map(WatchItem::to_sample).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_avar_defaults_and_index() {
        let s = parse_simvar_spec("INDICATED ALTITUDE", "feet").unwrap();
        assert_eq!(s.kind, VarKind::AVar);
        assert_eq!(s.name, "INDICATED ALTITUDE");
        assert_eq!(s.index, None);
        assert_eq!(s.unit, "feet");
        assert_eq!(s.canonical_expr(), "A:INDICATED ALTITUDE");

        let s2 = parse_simvar_spec("A:GENERAL ENG RPM:1", "rpm").unwrap();
        assert_eq!(s2.kind, VarKind::AVar);
        assert_eq!(s2.name, "GENERAL ENG RPM");
        assert_eq!(s2.index, Some(1));
        assert_eq!(s2.unit, "rpm");
        assert_eq!(s2.canonical_expr(), "A:GENERAL ENG RPM:1");
    }

    #[test]
    fn parse_lvar_bvar_evar_zvar_and_inline_unit() {
        let l = parse_simvar_spec("l:WT_VNAV_TOD_DISTANCE", "").unwrap();
        assert_eq!(l.kind, VarKind::LVar);
        assert_eq!(l.name, "WT_VNAV_TOD_DISTANCE");
        assert_eq!(l.unit, "number");
        assert_eq!(l.canonical_expr(), "L:WT_VNAV_TOD_DISTANCE");

        let b = parse_simvar_spec("B:AUTOPILOT_ALTITUDE_LOCK", "").unwrap();
        assert_eq!(b.kind, VarKind::BVar);
        assert_eq!(b.name, "AUTOPILOT_ALTITUDE_LOCK");

        let e = parse_simvar_spec("E:ZULU TIME", "seconds").unwrap();
        assert_eq!(e.kind, VarKind::EVar);
        assert_eq!(e.name, "ZULU TIME");
        assert_eq!(e.unit, "seconds");

        let z = parse_simvar_spec("L:1:MY_LOCAL", "").unwrap();
        assert_eq!(z.kind, VarKind::ZVar);
        assert_eq!(z.name, "MY_LOCAL");
        assert_eq!(z.canonical_expr(), "Z:MY_LOCAL");

        let inline = parse_simvar_spec("(A:TITLE, string)", "").unwrap();
        assert_eq!(inline.kind, VarKind::AVar);
        assert_eq!(inline.name, "TITLE");
        assert_eq!(inline.unit, "string");
        assert!(inline.is_string);
    }

    #[test]
    fn parse_rejects_invalid() {
        assert!(parse_simvar_spec("", "").is_err());
        assert!(parse_simvar_spec("L:", "").is_err());
        assert!(parse_simvar_spec("A:RPM:abc", "rpm").is_err());
        assert!(parse_simvar_spec("A:RPM:", "rpm").is_err());
    }

    #[test]
    fn format_numeric_values() {
        assert_eq!(format_numeric(0.0), "0");
        assert_eq!(format_numeric(-0.0), "0");
        assert_eq!(format_numeric(12500.0), "12500");
        assert_eq!(format_numeric(123.4500), "123.45");
        assert_eq!(format_numeric(-0.0025), "-0.0025");
        assert_eq!(format_numeric(f64::NAN), "NaN");
    }

    #[test]
    fn watch_list_lifecycle_and_persistence() {
        let mut wl = WatchList::default();
        let id1 = wl.add("INDICATED ALTITUDE", "feet").unwrap();
        assert!(wl.add("A:indicated altitude", "FEET").is_err());
        let id2 = wl.add("L:MY_VAR", "").unwrap();
        assert_ne!(id1, id2);

        wl.items[0].apply_reading(VarReading::Numeric(1000.0));
        wl.items[0].apply_reading(VarReading::Numeric(1250.5));
        assert!(wl.items[0].changed);
        assert_eq!(wl.items[0].min, Some(1000.0));
        assert_eq!(wl.items[0].max, Some(1250.5));

        wl.reset_min_max();
        assert_eq!(wl.items[0].min, Some(1250.5));
        assert_eq!(wl.items[0].max, Some(1250.5));

        let json = wl.to_json();
        let restored = WatchList::parse_json(&json);
        assert_eq!(restored.items.len(), 2);
        assert_eq!(restored.items[0].spec.canonical_expr(), "A:INDICATED ALTITUDE");
        assert_eq!(restored.items[0].spec.unit, "feet");
        assert_eq!(restored.items[1].spec.canonical_expr(), "L:MY_VAR");

        assert!(wl.remove(id1));
        assert_eq!(wl.items.len(), 1);
        wl.clear();
        assert!(wl.items.is_empty());
    }
}
