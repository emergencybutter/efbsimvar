import fs from "fs";
import binaryen from "binaryen";

const [inputPath, outputPath] = process.argv.slice(2);
if (!inputPath || !outputPath) {
  console.error("usage: node normalize-wasm.mjs <in.wasm> <out.wasm>");
  process.exit(1);
}

const raw = fs.readFileSync(inputPath);
const mod = binaryen.readBinary(raw);

// MSFS 2024's inNative AOT compiler supports WebAssembly MVP + BulkMemory only,
// and rejects LLVM 19+'s 5-byte overlong LEB128 reserved byte in `call_indirect`
// (ERR_INVALID_RESERVED_VALUE / -4059). Re-emitting through Binaryen with
// BulkMemory re-encodes all reserved bytes as single 0x00 bytes while preserving
// MSFS's `GuardPages` and `StackSizesSection` custom sections.
mod.setFeatures(binaryen.Features.BulkMemory | binaryen.Features.BulkMemoryOpt);
if (!mod.validate()) {
  console.error("WASM validation failed for MSFS 2024 MVP+BulkMemory feature set");
  mod.dispose();
  process.exit(1);
}

const emitted = Buffer.from(mod.emitBinary());
mod.dispose();

fs.writeFileSync(outputPath, emitted);
