import fs from "fs";
import path from "path";

const sdkRoot = process.env.MSFS2024_SDK || "C:\\MSFS 2024 SDK";
const srcPath = path.join(
  sdkRoot,
  "Samples",
  "VisualStudio",
  "SimvarWatcher",
  "textsimvars.cs"
);

const src = fs.readFileSync(srcPath, "utf8");

function extractArray(name) {
  const re = new RegExp(
    name + "\\s*=\\s*new\\s+string\\[\\]\\s*\\{([\\s\\S]*?)\\};"
  );
  const m = src.match(re);
  if (!m) {
    throw new Error(`Could not find array ${name} in ${srcPath}`);
  }
  const out = [];
  for (const sm of m[1].matchAll(/"([^"]*)"/g)) {
    out.push(sm[1]);
  }
  return out;
}

const names = extractArray("Names");
const units = extractArray("DefaultUnits");
if (names.length !== units.length) {
  throw new Error(`Length mismatch: ${names.length} vs ${units.length}`);
}

const avars = [];
const unitSet = new Set([
  "number",
  "Bool",
  "string",
  "feet",
  "knots",
  "nautical miles",
  "feet per minute",
  "degrees",
  "radians",
  "percent",
  "percent over 100",
  "rpm",
  "gallons",
  "pounds",
  "kilograms",
  "celsius",
  "fahrenheit",
  "inHg",
  "millibars",
  "seconds",
  "meters",
  "kph",
  "mach",
  "Enum",
  "psi",
  "volts",
  "amperes",
  "watts",
  "Hz",
  "MHz",
  "kHz",
]);

for (let i = 0; i < names.length; i++) {
  const n = names[i].trim();
  if (!n || n === "NONE") continue;
  let u = (units[i] || "").trim();
  if (
    u.includes("`") ||
    u.toLowerCase().includes("structure") ||
    u.includes("SIMCONNECT_")
  ) {
    u = "";
  }
  if (u && !u.includes(",") && !u.includes("(") && !u.includes("/")) {
    unitSet.add(u);
  }
  avars.push([n, u]);
}

const evars = [
  ["ABSOLUTE TIME", "seconds"],
  ["LOCAL TIME", "seconds"],
  ["LOCAL DAY OF WEEK", "number"],
  ["LOCAL DAY OF MONTH", "number"],
  ["LOCAL MONTH OF YEAR", "number"],
  ["LOCAL DAY OF YEAR", "number"],
  ["LOCAL YEAR", "number"],
  ["ZULU TIME", "seconds"],
  ["ZULU DAY OF WEEK", "number"],
  ["ZULU DAY OF MONTH", "number"],
  ["ZULU MONTH OF YEAR", "number"],
  ["ZULU DAY OF YEAR", "number"],
  ["ZULU YEAR", "number"],
  ["TIME ZONE OFFSET", "seconds"],
  ["TIME OF DAY", "Enum"],
  ["SIMULATION TIME", "seconds"],
  ["SIMULATION RATE", "number"],
  ["IS IN VR", "Bool"],
];

const sortedUnits = Array.from(unitSet).sort((a, b) =>
  a.toLowerCase().localeCompare(b.toLowerCase())
);

const out = [
  "// Auto-generated from MSFS 2024 SDK Samples/VisualStudio/SimvarWatcher/textsimvars.cs",
  `export const AVAR_CATALOG: ReadonlyArray<readonly [string, string]> = ${JSON.stringify(avars)};`,
  `export const EVAR_CATALOG: ReadonlyArray<readonly [string, string]> = ${JSON.stringify(evars)};`,
  `export const COMMON_UNITS: readonly string[] = ${JSON.stringify(sortedUnits)};`,
  "",
].join("\n");

fs.writeFileSync("efb/src/simvarCatalog.ts", out, "utf8");
console.log(
  `Generated efb/src/simvarCatalog.ts: ${avars.length} A-Vars, ${evars.length} E-Vars, ${sortedUnits.length} units`
);
