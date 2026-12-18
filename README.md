# SimVar Watch (MSFS 2024 EFB)

A Microsoft Flight Simulator 2024 EFB app and Rust Standalone WASM module that lets you enter any SimVar and watch its live value directly on the in-sim EFB tablet.

## Features

- **All MSFS 2024 variable namespaces**:
  - **A-Vars** (`A:INDICATED ALTITUDE` or plain `INDICATED ALTITUDE`), including indexed A-Vars (`A:GENERAL ENG RPM:1`) and string A-Vars (`A:TITLE` with unit `string`)
  - **L-Vars** (`L:WT_VNAV_TOD_DISTANCE`)
  - **B-Vars** (`B:AUTOPILOT_ALTITUDE_LOCK`, numeric or `string`)
  - **E-Vars** (`E:ZULU TIME`)
  - **Z-Vars** (`Z:MY_LOCAL` or `L:1:MY_LOCAL`)
  - Inline unit shorthand: `(A:INDICATED ALTITUDE, feet)` or `INDICATED ALTITUDE, feet`
- **Live controls**: Freeze/resume updates, selectable refresh rate (`2 Hz`, `5 Hz`, `10 Hz`), live min/max tracking with one-tap reset, and quick-add presets.
- **Auto-retry resolution**: Aircraft-specific L/B/Z-Vars that initialize after flight load are automatically re-resolved and start updating once available.
- **Persistence**: Your watch list and refresh rate are persisted in MSFS WASM storage (`\work\efbsimvar.json`).

## Architecture

```
crates/core    efbsimvar-core: pure Rust SimVar expression parser, watch list
               state, min/max tracking, JSON persistence, and CommBus protocol.
crates/wasm    efbsimvar-wasm: MSFS 2024 Standalone WASM module (wasm32-wasip1)
               using SimConnect, MSFS Vars, MSFS CommBus, and MSFS Flow.
efb            MSFS 2024 EFB app (TypeScript + @efb/efb-api + @microsoft/msfs-sdk).
xtask          `cargo xtask dist` builds WASM + EFB and assembles a ready-to-drop
               MSFS 2024 Community package with layout.json and manifest.json.
```

## Build and install

Prerequisites:
- Stable Rust toolchain with `wasm32-wasip1` target (`rustup target add wasm32-wasip1`)
- MSFS 2024 SDK (default `C:\MSFS 2024 SDK` or set `MSFS2024_SDK`)
- Node.js 18+

```powershell
# Run core unit tests
cargo test -p efbsimvar-core

# Install EFB npm dependencies (once)
cd efb; npm install; cd ..

# Build WASM + EFB and assemble Community package in dist/voyagersim-efb-simvar
cargo xtask dist

# Or build and install directly into your MSFS 2024 Community folder
cargo xtask dist --install "C:\Path\To\MSFS2024\Community"
```

## License

MIT
