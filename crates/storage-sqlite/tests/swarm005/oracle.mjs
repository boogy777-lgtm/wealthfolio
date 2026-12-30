// node oracle.mjs terminal-analytics-0.3.0.zip native.ndjson
import assert from "node:assert/strict";
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { inflateRawSync } from "node:zlib";

const tolerance = 1e-9;
const zipSha256 = "c2ac064aa99fa071f09d86dc4a522719e9f9ade7ae4f6cf1efa94d7b38c7740d";
const sha256 = (bytes) => createHash("sha256").update(bytes).digest("hex");

// Only this audited ZIP layout is supported. Never execute the addon's JavaScript.
function extractKernel(zip) {
  assert.equal(sha256(zip), zipSha256, "expected the audited terminal-analytics-0.3.0.zip");
  const header = zip.indexOf("dist/addon.js") - 30; // Fixed part of a ZIP local file header.
  assert.equal(zip.readUInt32LE(header), 0x04034b50);
  assert.equal(zip.readUInt16LE(header + 8), 8); // DEFLATE
  const start = header + 30 + zip.readUInt16LE(header + 26) + zip.readUInt16LE(header + 28);
  const js = inflateRawSync(zip.subarray(start, start + zip.readUInt32LE(header + 18)));
  const match = /var BA="(AGFzbQ[A-Za-z0-9+/=]+)"/.exec(js.toString("utf8"));
  assert(match, "missing embedded Wasm");
  return Buffer.from(match[1], "base64");
}

// Start each stage from scratch. Dependent stages skip leading warm-up nulls.
function wasmStage(input, period, method) {
  assert.equal(kernel.begin_series(period), 1, "Wasm rejected period");
  return input.map((value) => {
    if (value === null) return null;
    const status = kernel.push_close(value);
    if (status === 2) return null;
    assert([-1, 0, 1].includes(status), "Wasm rejected close");
    const output = kernel[method]();
    assert(Number.isFinite(output), "non-finite Wasm output");
    return output;
  });
}

// Independent reference. Seed EMA with the first N closes and sum SMA windows directly.
function reference(close, period, chain) {
  const seed = close.slice(0, period).reduce((sum, x) => sum + x, 0) / period;
  let ema = null;
  const a = close.map((x, i) => {
    if (i + 1 < period) return null;
    const previous = ema;
    ema = previous === null ? seed : previous + (2 * (x - previous)) / (period + 1);
    if (!chain) return ema;
    return previous === null ? null : (previous + ema) / 2;
  });
  const b = close.map((x, i) => (i < 2 ? null : (close[i - 2] + close[i - 1] + x) / 3));
  return { a, b };
}

function counters() {
  return {
    series: 0,
    closes: 0,
    numeric: 0,
    warmupNulls: 0,
    longestSegment: 0,
    resets: 0,
    ema2: 0,
    chain3: 0,
    maxAbs: { nativeMath: 0, wasmMath: 0, nativeWasm: 0 },
  };
}

function compare(native, wasm, math, label, stats) {
  if (math === null) {
    assert(native === null && wasm === null, label + " expected warm-up null");
    stats.warmupNulls++;
    return;
  }
  assert([native, wasm, math].every(Number.isFinite), label + " expected finite output");
  const diff = {
    nativeMath: Math.abs(native - math),
    wasmMath: Math.abs(wasm - math),
    nativeWasm: Math.abs(native - wasm),
  };
  for (const [pair, error] of Object.entries(diff)) {
    assert(error <= tolerance, label + " " + pair + " absolute error " + error);
    stats.maxAbs[pair] = Math.max(stats.maxAbs[pair], error);
  }
  stats.numeric++;
}

function check(row, stats) {
  const { close, reset, periodA, chain } = row;
  assert(typeof row.case === "string" && row.case.trim(), "missing case label");
  assert(Array.isArray(close) && close.length > 0 && close.every(Number.isFinite), "bad closes");
  assert(Number.isInteger(periodA) && periodA >= 1 && periodA <= 65536, "bad periodA");
  assert(typeof chain === "boolean", "bad chain flag");
  assert(Array.isArray(reset) && reset[0] === 0, "missing initial reset");
  for (const key of ["a", "b"]) {
    assert(Array.isArray(row[key]) && row[key].length === close.length, "bad length for " + key);
  }
  stats.series++;
  stats.closes += close.length;
  stats.resets += reset.length - 1;
  for (const [index, start] of reset.entries()) {
    const end = index + 1 < reset.length ? reset[index + 1] : close.length;
    assert(Number.isInteger(end) && start < end && end <= close.length, "invalid reset index");
    const input = close.slice(start, end);
    const math = reference(input, periodA, chain);
    const ema = wasmStage(input, periodA, "ema");
    const wasm = { a: chain ? wasmStage(ema, 2, "sma") : ema, b: wasmStage(input, 3, "sma") };
    stats.longestSegment = Math.max(stats.longestSegment, input.length);
    if (periodA === 2 && !chain && math.a.at(-1) !== null) stats.ema2++;
    if (periodA === 3 && chain && math.a.at(-1) !== null) stats.chain3++;
    for (const key of ["a", "b"]) {
      for (let i = 0; i < input.length; i++) {
        const label = row.case + " " + key + "[" + (start + i) + "]";
        compare(row[key][start + i], wasm[key][i], math[key][i], label, stats);
      }
    }
  }
}

assert.equal(process.argv.length, 4, "usage: node oracle.mjs <addon.zip> <native.ndjson>");
const bytes = extractKernel(readFileSync(process.argv[2]));
const kernel = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports;

// Prove the comparator rejects both a wrong number and an early result.
const control = {
  case: "WF-06",
  close: [100, 100, 100, 104, 101],
  reset: [0],
  periodA: 3,
  chain: true,
  a: [null, null, null, 101, 101.75],
  b: [null, null, 100, 304 / 3, 305 / 3],
};
check(control, counters());
assert.throws(() => check({ ...control, a: control.a.with(4, 101.76) }, counters()), /nativeMath/);
assert.throws(() => check({ ...control, b: control.b.with(1, 0) }, counters()), /warm-up null/);

const stats = counters();
for (const line of readFileSync(process.argv[3], "utf8").trimEnd().split(/\r?\n/)) {
  check(JSON.parse(line), stats);
}
assert(stats.longestSegment >= 2 * 288, "missing two continuous M5 days");
assert(stats.ema2 && stats.chain3 && stats.resets, "missing EMA(2), EMA(3) → SMA(2) or gap reset");
assert.equal(stats.numeric + stats.warmupNulls, 2 * stats.closes);
console.log(JSON.stringify({ zipSha256, wasmSha256: sha256(bytes), tolerance, ...stats }));
