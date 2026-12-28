// Run from the checkout that produced the ARM64 debug APK. Tauri embeds
// frontend files in the native library.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { globSync, readFileSync } from "node:fs";
import { resolve } from "node:path";
import { brotliDecompressSync } from "node:zlib";

const apk = resolve(
  process.argv[2] ??
    "apps/tauri/gen/android/app/build/outputs/apk/universal/debug/app-universal-debug.apk",
);
const entries = execFileSync("unzip", ["-Z1", apk], { encoding: "utf8" }).trim().split("\n");
const libraries = entries.filter((entry) => entry.startsWith("lib/") && entry.endsWith(".so"));
const app = "lib/arm64-v8a/libwealthfolio_app_lib.so";
assert(libraries.includes(app), "Wealthfolio ARM64 library missing");
assert.equal(new Set(libraries).size, libraries.length, "Duplicate library");
let elf;
for (const name of libraries) {
  assert.match(name, /^lib\/arm64-v8a\/[\w.+-]+\.so$/);
  const bytes = execFileSync("unzip", ["-p", apk, name], { maxBuffer: 768 * 1024 * 1024 });
  assert(bytes.subarray(0, 6).equals(Buffer.from([127, 69, 76, 70, 2, 1])), name);
  assert.equal(bytes.readUInt16LE(18), 183, "Expected AArch64: " + name);
  if (name === app) elf = bytes;
}

function links(html) {
  return Array.from(
    html.matchAll(/<(?:script|link)\b[^>]*\b(?:src|href)=["']([^"']+)["']/gi),
    (m) => m[1],
  ).sort();
}
function digest(bytes) {
  return createHash("sha256").update(bytes).digest("hex");
}
const html = readFileSync("dist/index.html", "utf8");
const urls = links(html);
const main = urls.find((url) => /^\/assets\/main-[\w-]+\.js$/.test(url));
assert(main, "Missing local entry script");
const pending = new Set(["/index.html", ...urls]);
const byHash = new Map();
for (const url of urls) {
  assert.match(url, /^\/(?!\/)[\w./-]+$/);
  assert(!url.includes(".."));
  const hash = digest(readFileSync("dist" + url));
  if (!byHash.has(hash)) byHash.set(hash, []);
  byHash.get(hash).push(url);
}

// The HTML may have been rewritten for CSP. For JS, CSS and other direct
// dependencies, compare the decoded bytes with the Vite output as well.
const assets =
  "target/aarch64-linux-android/debug/build/wealthfolio-app-*/out/tauri-codegen-assets/*";
for (const file of globSync(assets)) {
  if (!/\.(?:html|css|js|json|png)$/.test(file)) continue;
  const encoded = readFileSync(file);
  let decoded;
  try {
    decoded = brotliDecompressSync(encoded);
  } catch {
    decoded = encoded;
  }
  let paths = byHash.get(digest(decoded));
  if (file.endsWith(".html") && decoded.includes(main)) {
    const index = decoded.toString();
    if (!elf.includes(encoded)) continue;
    assert.deepEqual(links(index), urls);
    assert.doesNotMatch(index, /localhost:1420|\/@vite\/client|\/@react-refresh/i);
    paths = ["/index.html"];
  }
  if (!paths || !elf.includes(encoded)) continue;
  for (const path of paths) {
    if (elf.includes(path)) pending.delete(path);
  }
  if (!pending.size) break;
}
assert.deepEqual([...pending], [], "Missing embedded frontend resources");
console.log(
  libraries.length,
  "AArch64 libraries, index.html and",
  urls.length,
  "direct resources verified",
);
console.log(digest(readFileSync(apk)), apk);
