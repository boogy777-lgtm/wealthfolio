// RND-001 • Node 24 + Rust 1.100.1. Run from analytics: node scripts/kernel-test.mjs
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import "./kernel-build.mjs";

const { indicators, optionPnl, optionBreakEven, futuresSize } = await import("../src/engine.ts");
const { wasm } = await import("../kernel/generated.ts");
const cwd = new URL("../kernel/", import.meta.url);
const cargo = (...args) => execFileSync("cargo", args, { cwd, encoding: "utf8", stdio: ["ignore", "pipe", "inherit"] });
console.log(cargo("fmt", "--all", "--", "--check"));
console.log(cargo("test", "--locked"));
console.log(cargo("clippy", "--locked", "--all-targets", "--all-features", "--", "-D", "warnings"));
const artifact = readFileSync(new URL("target/wasm32-unknown-unknown/release/analytics_kernel.wasm", cwd));
assert.deepEqual(Buffer.from(wasm, "base64"), artifact);
assert.deepEqual(WebAssembly.Module.imports(new WebAssembly.Module(artifact)), []);

const series = new Map();
let positions = 0;
const native = cargo("run", "--release", "--locked", "--example", "parity").trim().split(/\r?\n/);
for (const line of native) {
  const [kind, ...fields] = line.split(" ");
  const [x, y, z, v, w] = fields.map(Number);
  switch (kind) {
    case "row": {
      if (!series.has(x)) series.set(x, []);
      series.get(x).push({ close: y, cross: z === 2 ? 0 : z, ema: z === 2 ? null : v, sma: z === 2 ? null : w });
      break;
    }
    case "pnl":
      assert.equal(optionPnl(x, 100, 4, y, z === 1 ? "call" : "put"), v, line);
      positions++;
      break;
    case "level":
      assert.equal(optionBreakEven(100, 4, x === 1 ? "call" : "put"), y, line);
      positions++;
      break;
    case "size":
      assert.equal(futuresSize(x), y, line);
      positions++;
      break;
    default: assert.fail(line);
  }
}
assert.equal(series.size, 10);
assert.equal(positions, 70);
const near = (a, b) => assert.ok(Math.abs(a - b) <= 1e-9, `expected ${b}, received ${a}`);
for (const [period, rows] of series) {
  assert.equal(rows.length, 512);
  const values = rows.map((row) => row.close);
  const samples = indicators(values, period);
  assert.deepEqual(samples, rows, `Rust/Wasm parity for period ${period}`);
  // Independent JS reference uses full windows and the EMA difference equation.
  let previousEma;
  for (let i = period - 1; i < values.length; i++) {
    const sma = values.slice(i + 1 - period, i + 1).reduce((a, b) => a + b, 0) / period;
    const ema = previousEma === undefined ? sma : previousEma + (values[i] - previousEma) * 2 / (period + 1);
    near(samples[i].sma, sma);
    near(samples[i].ema, ema);
    previousEma = ema;
  }
}
console.log("Native Rust ↔ embedded Wasm: 5120 indicator rows and 70 position results matched exactly.");
console.log("Independent SMA/EMA reference: 10 periods, tolerance 1e-9.");

const closes = [100, 100, 100, 104, 101];
const demo = indicators(closes);
assert.deepEqual(demo.map((r) => r.ema), [null, null, 100, 102, 101.5]);
assert.deepEqual(demo.map((r) => r.sma), [null, null, 100, 304 / 3, 305 / 3]);
assert.deepEqual(demo.map((r) => r.cross), [0, 0, 0, 1, -1]);
assert.deepEqual(indicators([100, 100, 100, 100, 101]).map((r) => r.cross), [0, 0, 0, 0, 1]);
assert.deepEqual(indicators(closes.concat(110)).slice(0, 5), demo);
near(indicators(closes, 2)[4].ema, 101.5555555556);
assert.deepEqual(indicators([]), []);
assert.throws(() => indicators(closes, 0), RangeError);
assert.throws(() => indicators(closes, 2.5), RangeError);
assert.throws(() => indicators([100, NaN]), RangeError);
assert.throws(() => indicators([100, , 101]), RangeError);
assert.throws(() => indicators([100, Infinity]), RangeError);
assert.throws(() => optionPnl(100, 100, 4, 0.9), RangeError);
assert.throws(() => optionPnl(100, 100, -1, 2), RangeError);
assert.throws(() => optionPnl(100, 100, 4, 2, "other"), RangeError);
assert.throws(() => futuresSize(-1), RangeError);
assert.deepEqual(indicators(closes), demo);
assert.equal(optionPnl(110, 100, 4, 2), 120);
assert.equal(optionBreakEven(100, 4), 104);
assert.equal(optionBreakEven(100, 4, "put"), 96);
assert.deepEqual([99, 100, 101].map((s) => optionPnl(s, 90, 11, 4) + optionPnl(s, 100, 4, -1, "put")), [-50, 0, 40]);
assert.deepEqual([100000, 4000].map((a) => futuresSize(a)), [10, 0]);
console.log("WF-06/07 demo, revision, invalid input, O01, O07 payout only, F01/F04: passed.");
