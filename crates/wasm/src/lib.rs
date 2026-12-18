//! MSFS 2024 Standalone WASM module for EFB SimVar Watcher.
//!
//! Uses SimConnect for a per-frame tick, MSFS `MSFS_Vars` to read A/L/B/E/Z
//! variables (including indexed A-Vars and string A/B-Vars), persists the watch
//! list in `\work\efbsimvar.json`, and streams live snapshots to the EFB app
//! over MSFS CommBus.

mod ffi;

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_uint, c_void, CString};

use efbsimvar_core::protocol::{
    BackendSnapshot, LVarSuggestions, UiCommand, EVENT_UI_TO_WASM, EVENT_WASM_TO_UI_STATE,
    EVENT_WASM_TO_UI_SUGGESTIONS,
};
use efbsimvar_core::{SimVarSpec, VarKind, VarReading, VarStatus, WatchList};

const DEF_TICK: ffi::DWord = 1;
const REQ_TICK: ffi::DWord = 1;

const CONFIG_PATHS: [&str; 2] = ["\\work\\efbsimvar.json", "/work/efbsimvar.json"];

/// Re-attempt resolving unresolved variable IDs every ~60 sim frames (~1 s).
const RESOLVE_RETRY_FRAMES: u32 = 60;
/// Refresh enumerated L-Var cache at most every ~300 frames (~5 s).
const LVAR_CACHE_TTL_FRAMES: u32 = 300;
const LVAR_SCAN_MAX_ID: c_int = 16384;
const LVAR_SCAN_MAX_GAP: usize = 128;

#[repr(C, packed)]
#[derive(Clone, Copy, Default)]
struct TickData {
    sim_time_s: f64,
}

#[derive(Clone, Copy)]
struct ResolvedVar {
    var_id: c_int,
    unit_id: ffi::FsUnitId,
}

struct Backend {
    h_sim: ffi::Handle,
    watches: WatchList,
    resolved: HashMap<u32, ResolvedVar>,
    paused: bool,
    message: String,
    unit_number: ffi::FsUnitId,
    lvar_alive: ffi::FsLVarId,
    last_sample_sim_time: f64,
    frame_counter: u32,
    lvar_cache: Vec<String>,
    lvar_cache_frame: u32,
    last_suggestions: Option<LVarSuggestions>,
}

thread_local! {
    static BACKEND: RefCell<Option<Backend>> = const { RefCell::new(None) };
}

fn cstr(s: &str) -> CString {
    CString::new(s).unwrap_or_else(|_| CString::new("").unwrap())
}

fn load_config() -> WatchList {
    for path in CONFIG_PATHS {
        if let Ok(text) = std::fs::read_to_string(path) {
            return WatchList::parse_json(&text);
        }
    }
    WatchList::default()
}

fn save_config(watches: &WatchList) {
    let data = watches.to_json();
    for path in CONFIG_PATHS {
        if std::fs::write(path, &data).is_ok() {
            return;
        }
    }
}

fn is_valid_var_id(kind: VarKind, id: c_int) -> bool {
    match kind {
        VarKind::AVar => id != ffi::FS_VAR_INVALID_ID && id != ffi::FS_VAR_AVAR_NONE,
        VarKind::EVar => id != ffi::FS_VAR_INVALID_ID && id != ffi::FS_VAR_EVAR_NONE,
        VarKind::LVar | VarKind::BVar | VarKind::ZVar => id != ffi::FS_VAR_INVALID_ID,
    }
}

fn resolve_spec(spec: &SimVarSpec, unit_number: ffi::FsUnitId) -> ResolvedVar {
    let c_name = cstr(&spec.name);
    let var_id = unsafe {
        match spec.kind {
            VarKind::AVar => ffi::fsVarsGetAVarId(c_name.as_ptr()),
            VarKind::LVar => ffi::fsVarsGetLVarId(c_name.as_ptr()),
            VarKind::BVar => ffi::fsVarsGetBVarId(
                c_name.as_ptr(),
                false,
                ffi::FS_OBJECT_ID_USER_AIRCRAFT,
            ),
            VarKind::EVar => ffi::fsVarsGetEVarId(c_name.as_ptr()),
            VarKind::ZVar => {
                ffi::fsVarsGetZVarId(c_name.as_ptr(), ffi::FS_OBJECT_ID_USER_AIRCRAFT)
            }
        }
    };

    let unit_id = if spec.is_string {
        let c_unit = cstr("string");
        let id = unsafe { ffi::fsVarsGetUnitId(c_unit.as_ptr()) };
        if id != ffi::FS_INVALID_UNIT {
            id
        } else {
            unit_number
        }
    } else {
        let c_unit = cstr(&spec.unit);
        unsafe { ffi::fsVarsGetUnitId(c_unit.as_ptr()) }
    };

    ResolvedVar { var_id, unit_id }
}

fn read_spec(spec: &SimVarSpec, res: ResolvedVar) -> VarReading {
    if !is_valid_var_id(spec.kind, res.var_id) {
        return VarReading::Status(VarStatus::NotFound);
    }
    if !spec.is_string && res.unit_id == ffi::FS_INVALID_UNIT {
        return VarReading::Status(VarStatus::BadUnit);
    }

    match spec.kind {
        VarKind::AVar => {
            let mut param_variant = spec.index.map(ffi::FsVarParamVariant::integer);
            let param_array = match param_variant.as_mut() {
                Some(p) => ffi::FsVarParamArray::from_single(p),
                None => ffi::FsVarParamArray::empty(),
            };

            if spec.is_string {
                let mut buf = [0u8; 256];
                let err = unsafe {
                    ffi::fsVarsAVarBufferGet(
                        res.var_id,
                        res.unit_id,
                        param_array,
                        buf.as_mut_ptr() as *mut c_void,
                        buf.len() as c_int,
                        ffi::FS_OBJECT_ID_USER_AIRCRAFT,
                    )
                };
                if err != ffi::FS_VAR_ERROR_NONE {
                    return VarReading::Status(VarStatus::Error);
                }
                let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
                let text = String::from_utf8_lossy(&buf[..end]).into_owned();
                VarReading::Text(text)
            } else {
                let mut val = 0.0_f64;
                let err = unsafe {
                    ffi::fsVarsAVarGet(
                        res.var_id,
                        res.unit_id,
                        param_array,
                        &mut val,
                        ffi::FS_OBJECT_ID_USER_AIRCRAFT,
                    )
                };
                if err != ffi::FS_VAR_ERROR_NONE {
                    return VarReading::Status(VarStatus::Error);
                }
                VarReading::Numeric(val)
            }
        }
        VarKind::LVar => {
            let mut val = 0.0_f64;
            let err = unsafe { ffi::fsVarsLVarGet(res.var_id, res.unit_id, &mut val) };
            if err != ffi::FS_VAR_ERROR_NONE {
                VarReading::Status(VarStatus::Error)
            } else {
                VarReading::Numeric(val)
            }
        }
        VarKind::BVar => {
            if spec.is_string {
                let mut buf = [0u8; 256];
                let err = unsafe {
                    ffi::fsVarsBVarStringGet(
                        res.var_id,
                        buf.as_mut_ptr() as *mut c_char,
                        buf.len() as c_int,
                        ffi::FS_OBJECT_ID_USER_AIRCRAFT,
                    )
                };
                if err != ffi::FS_VAR_ERROR_NONE {
                    return VarReading::Status(VarStatus::Error);
                }
                let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
                let text = String::from_utf8_lossy(&buf[..end]).into_owned();
                VarReading::Text(text)
            } else {
                let mut val = 0.0_f64;
                let err = unsafe {
                    ffi::fsVarsBVarGet(
                        res.var_id,
                        res.unit_id,
                        &mut val,
                        ffi::FS_OBJECT_ID_USER_AIRCRAFT,
                    )
                };
                if err != ffi::FS_VAR_ERROR_NONE {
                    VarReading::Status(VarStatus::Error)
                } else {
                    VarReading::Numeric(val)
                }
            }
        }
        VarKind::EVar => {
            let mut val = 0.0_f64;
            let err = unsafe { ffi::fsVarsEVarGet(res.var_id, res.unit_id, &mut val) };
            if err != ffi::FS_VAR_ERROR_NONE {
                VarReading::Status(VarStatus::Error)
            } else {
                VarReading::Numeric(val)
            }
        }
        VarKind::ZVar => {
            let mut val = 0.0_f64;
            let err = unsafe {
                ffi::fsVarsZVarGet(
                    res.var_id,
                    res.unit_id,
                    &mut val,
                    ffi::FS_OBJECT_ID_USER_AIRCRAFT,
                )
            };
            if err != ffi::FS_VAR_ERROR_NONE {
                VarReading::Status(VarStatus::Error)
            } else {
                VarReading::Numeric(val)
            }
        }
    }
}

impl Backend {
    fn snapshot(&self) -> BackendSnapshot {
        BackendSnapshot {
            version: env!("CARGO_PKG_VERSION").to_string(),
            connected: self.h_sim != 0,
            paused: self.paused,
            rate_hz: self.watches.rate_hz,
            message: self.message.clone(),
            watches: self.watches.samples(),
            lvar_count: self.lvar_cache.len(),
            lvar_suggestions: self.last_suggestions.clone(),
        }
    }

    fn broadcast_state(&self) {
        let snap = self.snapshot();
        if let Ok(json) = serde_json::to_string(&snap) {
            let ev = cstr(EVENT_WASM_TO_UI_STATE);
            let payload = cstr(&json);
            unsafe {
                ffi::fsCommBusCall(
                    ev.as_ptr(),
                    payload.as_ptr(),
                    payload.as_bytes_with_nul().len() as c_uint,
                    ffi::FS_COMM_BUS_BROADCAST_JS,
                );
            }
        }
    }

    fn sample_all(&mut self, retry_unresolved: bool) {
        let unit_number = self.unit_number;
        for item in &mut self.watches.items {
            let entry = self
                .resolved
                .entry(item.id)
                .or_insert_with(|| resolve_spec(&item.spec, unit_number));
            if retry_unresolved && !is_valid_var_id(item.spec.kind, entry.var_id) {
                *entry = resolve_spec(&item.spec, unit_number);
            }
            let reading = read_spec(&item.spec, *entry);
            item.apply_reading(reading);
        }
    }

    fn invalidate_cache(&mut self) {
        self.resolved.clear();
        self.lvar_cache.clear();
    }

    fn refresh_lvar_cache_if_needed(&mut self) {
        let stale = self.lvar_cache.is_empty()
            || self.frame_counter.wrapping_sub(self.lvar_cache_frame) >= LVAR_CACHE_TTL_FRAMES;
        if !stale {
            return;
        }
        self.lvar_cache.clear();
        self.lvar_cache_frame = self.frame_counter;

        let min_scan_end = (self.lvar_alive.max(0) + LVAR_SCAN_MAX_GAP as c_int).min(LVAR_SCAN_MAX_ID);
        let mut buf = [0u8; 256];
        let mut consecutive_misses = 0usize;
        for id in 0..LVAR_SCAN_MAX_ID {
            buf[0] = 0;
            let err = unsafe {
                ffi::fsVarsGetLVarName(id, buf.as_mut_ptr() as *mut c_char, buf.len() as c_int)
            };
            if err == ffi::FS_VAR_ERROR_NONE {
                let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
                if end > 0 {
                    if let Ok(name) = std::str::from_utf8(&buf[..end]) {
                        self.lvar_cache.push(name.to_string());
                    }
                }
                consecutive_misses = 0;
            } else {
                consecutive_misses += 1;
                if id >= min_scan_end && consecutive_misses >= LVAR_SCAN_MAX_GAP {
                    break;
                }
            }
        }
        if self.lvar_cache.is_empty() && self.lvar_alive >= 0 {
            buf[0] = 0;
            let err = unsafe {
                ffi::fsVarsGetLVarName(
                    self.lvar_alive,
                    buf.as_mut_ptr() as *mut c_char,
                    buf.len() as c_int,
                )
            };
            eprintln!(
                "EFBSimVar: lvar scan found 0 entries (lvar_alive={} probe_err=0x{:x})",
                self.lvar_alive, err
            );
        }
    }

    fn search_lvars(&mut self, query: &str, limit: usize) {
        self.refresh_lvar_cache_if_needed();
        let cleaned = query
            .trim()
            .strip_prefix("L:")
            .or_else(|| query.trim().strip_prefix("l:"))
            .unwrap_or(query.trim())
            .trim();
        let needle = cleaned.to_ascii_lowercase();
        let tokens: Vec<&str> = needle.split_whitespace().collect();
        let max_items = limit.clamp(1, 30);

        let mut prefix_matches = Vec::new();
        let mut substr_matches = Vec::new();

        for name in &self.lvar_cache {
            let lower = name.to_ascii_lowercase();
            if tokens.is_empty() {
                prefix_matches.push(name.clone());
            } else if tokens.iter().all(|t| lower.contains(t)) {
                if lower.starts_with(&needle) {
                    prefix_matches.push(name.clone());
                } else {
                    substr_matches.push(name.clone());
                }
            }
        }

        prefix_matches.sort_by(|a, b| a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase()));
        substr_matches.sort_by(|a, b| a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase()));

        let mut items = prefix_matches;
        if items.len() < max_items {
            items.extend(substr_matches.into_iter().take(max_items - items.len()));
        } else {
            items.truncate(max_items);
        }

        let resp = LVarSuggestions {
            query: query.to_string(),
            items,
        };
        self.last_suggestions = Some(resp.clone());
        if let Ok(json) = serde_json::to_string(&resp) {
            let ev = cstr(EVENT_WASM_TO_UI_SUGGESTIONS);
            let payload = cstr(&json);
            unsafe {
                ffi::fsCommBusCall(
                    ev.as_ptr(),
                    payload.as_ptr(),
                    payload.as_bytes_with_nul().len() as c_uint,
                    ffi::FS_COMM_BUS_BROADCAST_JS,
                );
            }
        }
        self.broadcast_state();
    }

    fn on_tick(&mut self, raw: TickData) {
        self.frame_counter = self.frame_counter.wrapping_add(1);
        if self.paused || self.watches.items.is_empty() {
            return;
        }

        let rate = self.watches.rate_hz.max(1);
        let period_s = 1.0 / (rate as f64);
        let frame_stride = (60 / rate).max(1);
        let dt = (raw.sim_time_s - self.last_sample_sim_time).abs();
        let should_sample = dt >= period_s || self.frame_counter % frame_stride == 0;
        if !should_sample {
            return;
        }
        self.last_sample_sim_time = raw.sim_time_s;

        let retry = self.frame_counter % RESOLVE_RETRY_FRAMES == 0;
        self.sample_all(retry);
        self.broadcast_state();
    }

    fn on_ui_command(&mut self, json: &str) {
        let Ok(cmd) = serde_json::from_str::<UiCommand>(json) else {
            return;
        };
        match cmd {
            UiCommand::GetState => {
                self.refresh_lvar_cache_if_needed();
                if !self.paused && !self.watches.items.is_empty() {
                    self.sample_all(true);
                }
                self.broadcast_state();
            }
            UiCommand::AddVar { expr, unit } => {
                match self.watches.add(&expr, &unit) {
                    Ok(id) => {
                        self.message.clear();
                        if let Some(item) = self.watches.items.iter_mut().find(|w| w.id == id) {
                            let res = resolve_spec(&item.spec, self.unit_number);
                            self.resolved.insert(id, res);
                            let reading = read_spec(&item.spec, res);
                            item.apply_reading(reading);
                        }
                        save_config(&self.watches);
                    }
                    Err(e) => {
                        self.message = e;
                    }
                }
                self.broadcast_state();
            }
            UiCommand::RemoveVar { id } => {
                self.watches.remove(id);
                self.resolved.remove(&id);
                self.message.clear();
                save_config(&self.watches);
                self.broadcast_state();
            }
            UiCommand::ClearAll => {
                self.watches.clear();
                self.resolved.clear();
                self.message.clear();
                save_config(&self.watches);
                self.broadcast_state();
            }
            UiCommand::SetPaused { paused } => {
                self.paused = paused;
                self.message.clear();
                self.broadcast_state();
            }
            UiCommand::SetRateHz { rate_hz } => {
                self.watches.set_rate_hz(rate_hz);
                save_config(&self.watches);
                self.broadcast_state();
            }
            UiCommand::ResetMinMax => {
                self.watches.reset_min_max();
                self.broadcast_state();
            }
            UiCommand::SearchLVars { query, limit } => {
                self.search_lvars(&query, limit.unwrap_or(12));
            }
        }
    }
}

unsafe extern "C" fn simconnect_dispatch(
    p_data: *mut ffi::SIMCONNECT_RECV,
    _cb_data: ffi::DWord,
    _p_context: *mut c_void,
) {
    if p_data.is_null() {
        return;
    }
    let dw_id = std::ptr::addr_of!((*p_data).dwID).read_unaligned();
    if dw_id != ffi::SIMCONNECT_RECV_ID_SIMOBJECT_DATA {
        return;
    }
    let pkt = p_data as *const ffi::SIMCONNECT_RECV_SIMOBJECT_DATA;
    let req_id = std::ptr::addr_of!((*pkt).dwRequestID).read_unaligned();
    if req_id != REQ_TICK {
        return;
    }
    let data_ptr = std::ptr::addr_of!((*pkt).dwData) as *const TickData;
    let raw = data_ptr.read_unaligned();

    BACKEND.with(|cell| {
        if let Ok(mut guard) = cell.try_borrow_mut() {
            if let Some(backend) = guard.as_mut() {
                backend.on_tick(raw);
            }
        }
    });
}

unsafe extern "C" fn comm_bus_callback(buf: *const c_char, buf_size: c_uint, _ctx: *mut c_void) {
    if buf.is_null() || buf_size == 0 {
        return;
    }
    let slice = std::slice::from_raw_parts(buf as *const u8, buf_size as usize);
    let trimmed = match slice.iter().position(|&b| b == 0) {
        Some(pos) => &slice[..pos],
        None => slice,
    };
    let Ok(json) = std::str::from_utf8(trimmed) else {
        return;
    };
    BACKEND.with(|cell| {
        if let Ok(mut guard) = cell.try_borrow_mut() {
            if let Some(backend) = guard.as_mut() {
                backend.on_ui_command(json);
            }
        }
    });
}

unsafe extern "C" fn flow_callback(
    event: ffi::FsFlowEvent,
    _buf: *const c_char,
    _buf_size: c_uint,
    _ctx: *mut c_void,
) {
    match event {
        ffi::FS_FLOW_EVENT_FLT_LOADED
        | ffi::FS_FLOW_EVENT_FLIGHT_START
        | ffi::FS_FLOW_EVENT_FLIGHT_END
        | ffi::FS_FLOW_EVENT_BACK_TO_MAIN_MENU => {
            BACKEND.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(backend) = guard.as_mut() {
                        backend.invalidate_cache();
                    }
                }
            });
        }
        _ => {}
    }
}

#[no_mangle]
pub extern "C" fn module_init() {
    eprintln!("EFBSimVar: module_init starting");
    let mut h_sim: ffi::Handle = 0;
    let app_name = cstr("EFBSimVar");
    let hr = unsafe {
        ffi::SimConnect_Open(&mut h_sim, app_name.as_ptr(), std::ptr::null_mut(), 0, 0, 0)
    };
    let init_message = if hr != ffi::S_OK {
        eprintln!("EFBSimVar: SimConnect_Open failed with hr=0x{:08x}", hr as u32);
        h_sim = 0;
        format!("SimConnect_Open failed (0x{:08x})", hr as u32)
    } else {
        let name = cstr("SIMULATION TIME");
        let unit = cstr("seconds");
        unsafe {
            ffi::SimConnect_AddToDataDefinition(
                h_sim,
                DEF_TICK,
                name.as_ptr(),
                unit.as_ptr(),
                ffi::SIMCONNECT_DATATYPE_FLOAT64,
                0.0,
                ffi::SIMCONNECT_UNUSED,
            );
            ffi::SimConnect_RequestDataOnSimObject(
                h_sim,
                REQ_TICK,
                DEF_TICK,
                ffi::SIMCONNECT_OBJECT_ID_USER,
                ffi::SIMCONNECT_PERIOD_SIM_FRAME,
                ffi::SIMCONNECT_DATA_REQUEST_FLAG_DEFAULT,
                0,
                0,
                0,
            );
        }
        String::new()
    };

    let unit_number = unsafe { ffi::fsVarsGetUnitId(cstr("number").as_ptr()) };
    let lvar_alive = unsafe { ffi::fsVarsRegisterLVar(cstr("EFBSIMVAR_WASM_ALIVE").as_ptr()) };
    if lvar_alive != ffi::FS_VAR_INVALID_ID {
        unsafe {
            ffi::fsVarsLVarSet(lvar_alive, unit_number, 1.0);
        }
    }

    let backend = Backend {
        h_sim,
        watches: load_config(),
        resolved: HashMap::new(),
        paused: false,
        message: init_message,
        unit_number,
        lvar_alive,
        last_sample_sim_time: 0.0,
        frame_counter: 0,
        lvar_cache: Vec::new(),
        lvar_cache_frame: 0,
        last_suggestions: None,
    };

    BACKEND.with(|cell| {
        *cell.borrow_mut() = Some(backend);
    });

    unsafe {
        let ev_cmd = cstr(EVENT_UI_TO_WASM);
        let ok = ffi::fsCommBusRegister(ev_cmd.as_ptr(), comm_bus_callback, std::ptr::null_mut());
        eprintln!("EFBSimVar: fsCommBusRegister({EVENT_UI_TO_WASM}) -> {ok}");
        ffi::fsFlowRegister(flow_callback, std::ptr::null_mut());
        if h_sim != 0 {
            ffi::SimConnect_CallDispatch(h_sim, simconnect_dispatch, std::ptr::null_mut());
        }
    }
}

#[no_mangle]
pub extern "C" fn module_deinit() {
    BACKEND.with(|cell| {
        if let Some(backend) = cell.borrow_mut().take() {
            save_config(&backend.watches);
            unsafe {
                ffi::fsFlowUnregisterAll();
                ffi::fsCommBusUnregisterAll();
                if backend.h_sim != 0 {
                    ffi::SimConnect_Close(backend.h_sim);
                }
            }
        }
    });
}
