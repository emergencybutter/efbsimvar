//! Hand-written FFI bindings for MSFS 2024 Standalone WASM APIs, checked
//! against the MSFS 2024 SDK headers (`SimConnect.h`, `MSFS_CommBus.h`,
//! `MSFS_Vars.h`, `MSFS_Flow.h`, `MSFS_Core.h`).

#![allow(non_camel_case_types, non_snake_case, dead_code)]

use std::ffi::{c_char, c_int, c_uchar, c_uint, c_ushort, c_void};

pub type Handle = u64;
pub type HResult = i32;
pub type DWord = u32;

pub const S_OK: HResult = 0;

// --- SimConnect constants ---

pub const SIMCONNECT_UNUSED: DWord = 0xFFFF_FFFF;
pub const SIMCONNECT_OBJECT_ID_USER: DWord = 0;

pub const SIMCONNECT_DATATYPE_FLOAT64: c_int = 4;

pub const SIMCONNECT_PERIOD_SIM_FRAME: DWord = 3;

pub const SIMCONNECT_DATA_REQUEST_FLAG_DEFAULT: DWord = 0;

pub const SIMCONNECT_RECV_ID_SIMOBJECT_DATA: DWord = 8;

#[repr(C, packed)]
pub struct SIMCONNECT_RECV {
    pub dwSize: DWord,
    pub dwVersion: DWord,
    pub dwID: DWord,
}

#[repr(C, packed)]
pub struct SIMCONNECT_RECV_SIMOBJECT_DATA {
    pub dwSize: DWord,
    pub dwVersion: DWord,
    pub dwID: DWord,
    pub dwRequestID: DWord,
    pub dwObjectID: DWord,
    pub dwDefineID: DWord,
    pub dwFlags: DWord,
    pub dwentrynumber: DWord,
    pub dwoutof: DWord,
    pub dwDefineCount: DWord,
    pub dwData: DWord,
}

pub type DispatchProc =
    unsafe extern "C" fn(pData: *mut SIMCONNECT_RECV, cbData: DWord, pContext: *mut c_void);

// --- MSFS CommBus ---

pub type FsCommBusWasmCallback =
    unsafe extern "C" fn(buf: *const c_char, bufSize: c_uint, ctx: *mut c_void);

pub const FS_COMM_BUS_BROADCAST_JS: c_uchar = 1 << 0;

// --- MSFS Flow ---

pub type FsFlowEvent = c_ushort;
pub const FS_FLOW_EVENT_FLT_LOADED: FsFlowEvent = 2;
pub const FS_FLOW_EVENT_BACK_TO_MAIN_MENU: FsFlowEvent = 9;
pub const FS_FLOW_EVENT_FLIGHT_START: FsFlowEvent = 14;
pub const FS_FLOW_EVENT_FLIGHT_END: FsFlowEvent = 15;

pub type FsFlowWasmCallback =
    unsafe extern "C" fn(event: FsFlowEvent, buf: *const c_char, bufSize: c_uint, ctx: *mut c_void);

// --- MSFS Vars ---

pub type FsUnitId = c_int;
pub type FsAVarId = c_int;
pub type FsBVarId = c_int;
pub type FsEVarId = c_int;
pub type FsLVarId = c_int;
pub type FsZVarId = c_int;
pub type FsObjectId = c_uint;
pub type FsVarError = c_uint;

pub const FS_VAR_ERROR_NONE: FsVarError = 0;
pub const FS_VAR_INVALID_ID: c_int = -1;
pub const FS_VAR_AVAR_NONE: c_int = 0;
pub const FS_VAR_EVAR_NONE: c_int = 0;
pub const FS_INVALID_UNIT: c_int = -1;
pub const FS_OBJECT_ID_USER_AIRCRAFT: FsObjectId = 0;

/// Matches `eFsVarParamType` in `MSFS_Core.h`.
pub const FS_VAR_PARAM_TYPE_INTEGER: u8 = 0;

/// Matches `FsVarParamVariant` under `#pragma pack(push, 4)` in `MSFS_Core.h`
/// (1-byte tag + 3-byte pad + 24-byte union = 28 bytes, align 4).
#[repr(C, packed(4))]
#[derive(Clone, Copy)]
pub struct FsVarParamVariant {
    pub param_type: u8,
    pub _pad: [u8; 3],
    pub data: [u32; 6],
}

impl FsVarParamVariant {
    pub const fn integer(value: u32) -> Self {
        Self {
            param_type: FS_VAR_PARAM_TYPE_INTEGER,
            _pad: [0; 3],
            data: [value, 0, 0, 0, 0, 0],
        }
    }
}

#[repr(C)]
pub struct FsVarParamArray {
    pub size: c_uint,
    pub array: *mut FsVarParamVariant,
}

impl FsVarParamArray {
    pub const fn empty() -> Self {
        Self {
            size: 0,
            array: std::ptr::null_mut(),
        }
    }

    pub fn from_single(param: &mut FsVarParamVariant) -> Self {
        Self {
            size: 1,
            array: param as *mut FsVarParamVariant,
        }
    }
}

extern "C" {
    // SimConnect
    pub fn SimConnect_Open(
        phSimConnect: *mut Handle,
        szName: *const c_char,
        hWnd: *mut c_void,
        UserEventWin32: DWord,
        hEventHandle: Handle,
        ConfigIndex: DWord,
    ) -> HResult;

    pub fn SimConnect_Close(hSimConnect: Handle) -> HResult;

    pub fn SimConnect_CallDispatch(
        hSimConnect: Handle,
        pfcnDispatch: DispatchProc,
        pContext: *mut c_void,
    ) -> HResult;

    pub fn SimConnect_AddToDataDefinition(
        hSimConnect: Handle,
        DefineID: DWord,
        DatumName: *const c_char,
        UnitsName: *const c_char,
        DatumType: c_int,
        fEpsilon: f32,
        DatumID: DWord,
    ) -> HResult;

    pub fn SimConnect_RequestDataOnSimObject(
        hSimConnect: Handle,
        RequestID: DWord,
        DefineID: DWord,
        ObjectID: DWord,
        Period: DWord,
        Flags: DWord,
        origin: DWord,
        interval: DWord,
        limit: DWord,
    ) -> HResult;

    // MSFS CommBus
    pub fn fsCommBusCall(
        eventName: *const c_char,
        buf: *const c_char,
        bufSize: c_uint,
        broadcastTo: c_uchar,
    ) -> bool;

    pub fn fsCommBusRegister(
        eventName: *const c_char,
        callback: FsCommBusWasmCallback,
        context: *mut c_void,
    ) -> bool;

    pub fn fsCommBusUnregisterAll() -> bool;

    // MSFS Flow
    pub fn fsFlowRegister(callback: FsFlowWasmCallback, context: *mut c_void) -> bool;
    pub fn fsFlowUnregisterAll() -> bool;

    // MSFS Vars
    pub fn fsVarsGetUnitId(unitName: *const c_char) -> FsUnitId;

    // A-Vars
    pub fn fsVarsGetAVarId(aVarName: *const c_char) -> FsAVarId;
    pub fn fsVarsAVarGet(
        aVar: FsAVarId,
        unit: FsUnitId,
        param: FsVarParamArray,
        result: *mut f64,
        target: FsObjectId,
    ) -> FsVarError;
    pub fn fsVarsAVarBufferGet(
        aVar: FsAVarId,
        unit: FsUnitId,
        param: FsVarParamArray,
        buffer: *mut c_void,
        bufferSize: c_int,
        target: FsObjectId,
    ) -> FsVarError;

    // B-Vars
    pub fn fsVarsGetBVarId(
        name: *const c_char,
        callable: bool,
        target: FsObjectId,
    ) -> FsBVarId;
    pub fn fsVarsBVarGet(
        id: FsBVarId,
        unit: FsUnitId,
        value: *mut f64,
        target: FsObjectId,
    ) -> FsVarError;
    pub fn fsVarsBVarStringGet(
        id: FsBVarId,
        buffer: *mut c_char,
        bufferSize: c_int,
        target: FsObjectId,
    ) -> FsVarError;

    // E-Vars
    pub fn fsVarsGetEVarId(name: *const c_char) -> FsEVarId;
    pub fn fsVarsEVarGet(id: FsEVarId, unit: FsUnitId, fvalue: *mut f64) -> FsVarError;

    // L-Vars
    pub fn fsVarsGetLVarId(name: *const c_char) -> FsLVarId;
    pub fn fsVarsRegisterLVar(name: *const c_char) -> FsLVarId;
    pub fn fsVarsGetLVarName(
        lVar: FsLVarId,
        nameBuffer: *mut c_char,
        bufferSize: c_int,
    ) -> FsVarError;
    pub fn fsVarsLVarGet(lVar: FsLVarId, unit: FsUnitId, result: *mut f64) -> FsVarError;
    pub fn fsVarsLVarSet(lVar: FsLVarId, unit: FsUnitId, value: f64) -> FsVarError;

    // Z-Vars
    pub fn fsVarsGetZVarId(name: *const c_char, target: FsObjectId) -> FsZVarId;
    pub fn fsVarsZVarGet(
        zVar: FsZVarId,
        unit: FsUnitId,
        result: *mut f64,
        target: FsObjectId,
    ) -> FsVarError;
}
