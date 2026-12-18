//! Build & package helper: `cargo xtask dist [--install <MSFS_Community_Dir>]`.
//!
//! 1. Compiles `efbsimvar-wasm` to `wasm32-wasip1` (release) and links via MSFS 2024 SDK `wasm-ld`.
//! 2. Normalizes WASM bytecode via Binaryen for MSFS 2024 inNative compatibility.
//! 3. Builds the MSFS 2024 EFB TypeScript app (`npm run build` in `efb/`).
//! 4. Assembles `dist/voyagersim-efb-simvar/` with `manifest.json` and `layout.json`.
//! 5. Optionally copies the package into the given MSFS 2024 Community folder.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::UNIX_EPOCH;

use serde::Serialize;

const PACKAGE_NAME: &str = "voyagersim-efb-simvar";
const APP_FOLDER_NAME: &str = "EFBSimVar";

#[derive(Serialize)]
struct Layout {
    content: Vec<LayoutEntry>,
}

#[derive(Serialize)]
struct LayoutEntry {
    path: String,
    size: u64,
    date: u64,
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = env::args().skip(1).collect();
    let Some(cmd) = args.first().map(String::as_str) else {
        return Err("usage: cargo xtask dist [--install <MSFS_Community_Dir>]".into());
    };
    if cmd != "dist" {
        return Err(format!("unknown subcommand '{cmd}' (expected 'dist')"));
    }

    let mut install_dir: Option<PathBuf> = None;
    let mut i = 1;
    while i < args.len() {
        if args[i] == "--install" {
            i += 1;
            let dir = args.get(i).ok_or("--install requires a path")?;
            install_dir = Some(PathBuf::from(dir));
        } else {
            return Err(format!("unknown argument '{}'", args[i]));
        }
        i += 1;
    }

    let root = workspace_root()?;

    // 1. Build Rust Standalone WASM staticlib and link with MSFS 2024 SDK wasm-ld.
    println!("==> Building efbsimvar-wasm (wasm32-wasip1, release)...");
    run_cmd(
        Command::new("cargo")
            .args([
                "build",
                "-p",
                "efbsimvar-wasm",
                "--target",
                "wasm32-wasip1",
                "--release",
            ])
            .current_dir(&root),
    )?;

    let sdk_root = env::var("MSFS2024_SDK")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(r"C:\MSFS 2024 SDK"));
    let wasm_ld = sdk_root.join(r"WASM\llvm\bin\wasm-ld.exe");
    let wasi_lib_dir = sdk_root.join(r"WASM\wasi-sysroot\lib\wasm32-wasi");
    let builtins_lib = wasi_lib_dir.join("libclang_rt.builtins-wasm32.a");
    let versions_lib = sdk_root.join(r"WASM\WasmVersions\MSFS_WasmVersions.a");

    let staticlib = root
        .join("target")
        .join("wasm32-wasip1")
        .join("release")
        .join("libefbsimvar_wasm.a");
    let linked_wasm = root
        .join("target")
        .join("wasm32-wasip1")
        .join("release")
        .join("efbsimvar.wasm");

    println!("==> Linking efbsimvar.wasm with MSFS 2024 SDK wasm-ld...");
    run_cmd(
        Command::new(&wasm_ld)
            .args([
                "--no-entry",
                "--stack-guard-page",
                "--allow-undefined",
                "--export-table",
                "--gc-sections",
                "-O3",
                "--strip-debug",
                "--export=malloc",
                "--export=free",
                "--export=__wasm_call_ctors",
                "--export=mallinfo",
                "--export=mchunkit_begin",
                "--export=mchunkit_next",
                "--export=get_pages_state",
                "--export=mark_decommit_pages",
                "--export=module_init",
                "--export=module_deinit",
                "--export=GetSimConnectVersion",
                "--export=GetExtensionVersion",
                "--export=GetExtensionVersionBuffer",
            ])
            .arg("-L")
            .arg(&wasi_lib_dir)
            .arg(&staticlib)
            .arg("-lc")
            .arg(&builtins_lib)
            .arg(&versions_lib)
            .arg("-o")
            .arg(&linked_wasm)
            .current_dir(&root),
    )?;

    // 2. Normalize WASM bytecode via Binaryen so `call_indirect` reserved bytes
    //    are encoded as single 0x00 bytes (fixing MSFS inNative ERR_INVALID_RESERVED_VALUE).
    println!("==> Normalizing efbsimvar.wasm for MSFS 2024 inNative...");
    let efb_dir = root.join("efb");
    let normalized_wasm = root
        .join("target")
        .join("wasm32-wasip1")
        .join("release")
        .join("efbsimvar.normalized.wasm");
    run_cmd(
        Command::new("node")
            .arg(efb_dir.join("normalize-wasm.mjs"))
            .arg(&linked_wasm)
            .arg(&normalized_wasm)
            .current_dir(&efb_dir),
    )?;

    // 3. Build EFB TypeScript app.
    println!("==> Building EFB app...");
    let npm = if cfg!(windows) { "npm.cmd" } else { "npm" };
    run_cmd(Command::new(npm).args(["run", "build"]).current_dir(&efb_dir))?;

    // 4. Assemble Community package in dist/voyagersim-efb-simvar.
    let pkg_dir = root.join("dist").join(PACKAGE_NAME);
    if pkg_dir.exists() {
        fs::remove_dir_all(&pkg_dir).map_err(|e| format!("clean {}: {e}", pkg_dir.display()))?;
    }

    let modules_dir = pkg_dir.join("modules");
    fs::create_dir_all(&modules_dir).map_err(|e| format!("mkdir modules: {e}"))?;

    let wasm_dst = modules_dir.join("efbsimvar.wasm");
    let wasm_raw = fs::read(&normalized_wasm)
        .map_err(|e| format!("read {}: {e}", normalized_wasm.display()))?;
    let wasm_clean = strip_wasm_custom_sections(&wasm_raw)?;
    fs::write(&wasm_dst, wasm_clean)
        .map_err(|e| format!("write {}: {e}", wasm_dst.display()))?;

    let efb_src = efb_dir.join("dist");
    let efb_dst = pkg_dir
        .join("html_ui")
        .join("efb_ui")
        .join("efb_apps")
        .join(APP_FOLDER_NAME);
    copy_dir_all(&efb_src, &efb_dst)?;

    // Generate layout.json and manifest.json.
    let mut entries = Vec::new();
    collect_layout_entries(&pkg_dir, &pkg_dir, &mut entries)?;
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    let total_size: u64 = entries.iter().map(|e| e.size).sum();

    let layout_json = serde_json::to_string_pretty(&Layout { content: entries })
        .map_err(|e| format!("serialize layout.json: {e}"))?;
    fs::write(pkg_dir.join("layout.json"), layout_json)
        .map_err(|e| format!("write layout.json: {e}"))?;

    let version = env!("CARGO_PKG_VERSION");
    let manifest = serde_json::json!({
        "dependencies": [],
        "content_type": "MISC",
        "title": "SimVar Watch",
        "manufacturer": "",
        "creator": "Arnaud Cornet",
        "package_version": version,
        "minimum_game_version": "1.0.0",
        "minimum_compatibility_version": "1.0.0.0",
        "export_type": "Community",
        "builder": "Microsoft Flight Simulator 2024",
        "release_notes": {
            "neutral": {
                "LastUpdate": "",
                "OlderHistory": ""
            }
        },
        "total_package_size": format!("{total_size:020}")
    });
    let manifest_json = serde_json::to_string_pretty(&manifest)
        .map_err(|e| format!("serialize manifest.json: {e}"))?;
    fs::write(pkg_dir.join("manifest.json"), manifest_json)
        .map_err(|e| format!("write manifest.json: {e}"))?;

    println!("==> Package ready: {}", pkg_dir.display());

    // 5. Optional install into MSFS 2024 Community folder.
    if let Some(community) = install_dir {
        let dest = community.join(PACKAGE_NAME);
        if dest.exists() {
            fs::remove_dir_all(&dest).map_err(|e| format!("remove {}: {e}", dest.display()))?;
        }
        copy_dir_all(&pkg_dir, &dest)?;
        println!("==> Installed to: {}", dest.display());
    }

    Ok(())
}

fn strip_wasm_custom_sections(bytes: &[u8]) -> Result<Vec<u8>, String> {
    if bytes.len() < 8 || &bytes[0..4] != b"\0asm" {
        return Err("invalid wasm binary header".into());
    }
    let mut out = Vec::with_capacity(bytes.len());
    out.extend_from_slice(&bytes[0..8]);
    let mut pos = 8;
    while pos < bytes.len() {
        let sec_start = pos;
        let sec_id = bytes[pos];
        pos += 1;
        let mut sec_size: usize = 0;
        let mut shift: u32 = 0;
        loop {
            let b = *bytes.get(pos).ok_or("truncated wasm section size")?;
            pos += 1;
            sec_size |= ((b & 0x7f) as usize) << shift;
            if (b & 0x80) == 0 {
                break;
            }
            shift += 7;
        }
        let sec_end = pos
            .checked_add(sec_size)
            .filter(|&e| e <= bytes.len())
            .ok_or("wasm section extends past EOF")?;
        if sec_id == 12 {
            // Skip DataCount section (not emitted by MSFS SDK and unnecessary without memory.init).
        } else if sec_id != 0 {
            out.extend_from_slice(&bytes[sec_start..sec_end]);
        } else {
            // Keep MSFS 2024 runtime custom sections (`GuardPages`, `StackSizesSection`)
            // while stripping `target_features`, `producers`, `name`, etc.
            let mut npos = pos;
            let mut name_len: usize = 0;
            let mut nshift: u32 = 0;
            while npos < sec_end {
                let b = bytes[npos];
                npos += 1;
                name_len |= ((b & 0x7f) as usize) << nshift;
                if (b & 0x80) == 0 {
                    break;
                }
                nshift += 7;
            }
            if let Some(name) = bytes.get(npos..npos.saturating_add(name_len)) {
                if name == b"GuardPages" || name == b"StackSizesSection" {
                    out.extend_from_slice(&bytes[sec_start..sec_end]);
                }
            }
        }
        pos = sec_end;
    }
    Ok(out)
}

fn workspace_root() -> Result<PathBuf, String> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    manifest_dir
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| "could not find workspace root".into())
}

fn run_cmd(cmd: &mut Command) -> Result<(), String> {
    let status = cmd
        .status()
        .map_err(|e| format!("failed to run {:?}: {e}", cmd.get_program()))?;
    if !status.success() {
        return Err(format!("{:?} exited with {status}", cmd.get_program()));
    }
    Ok(())
}

fn copy_dir_all(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("mkdir {}: {e}", dst.display()))?;
    for entry in fs::read_dir(src).map_err(|e| format!("readdir {}: {e}", src.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let ty = entry.file_type().map_err(|e| e.to_string())?;
        let target = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_all(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), &target)
                .map_err(|e| format!("copy {} -> {}: {e}", entry.path().display(), target.display()))?;
        }
    }
    Ok(())
}

fn collect_layout_entries(
    base: &Path,
    dir: &Path,
    out: &mut Vec<LayoutEntry>,
) -> Result<(), String> {
    for entry in fs::read_dir(dir).map_err(|e| format!("readdir {}: {e}", dir.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let path = entry.path();
        let meta = entry.metadata().map_err(|e| e.to_string())?;
        if meta.is_dir() {
            collect_layout_entries(base, &path, out)?;
        } else {
            let rel = path
                .strip_prefix(base)
                .map_err(|e| e.to_string())?
                .to_string_lossy()
                .replace('\\', "/");
            if rel == "layout.json" || rel == "manifest.json" {
                continue;
            }
            // MSFS layout.json uses Windows FILETIME (100ns ticks since 1601-01-01).
            const EPOCH_DIFF_100NS: u64 = 116_444_736_000_000_000;
            let mtime = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs() * 10_000_000 + u64::from(d.subsec_nanos() / 100) + EPOCH_DIFF_100NS)
                .unwrap_or(EPOCH_DIFF_100NS);
            out.push(LayoutEntry { path: rel, size: meta.len(), date: mtime });
        }
    }
    Ok(())
}
