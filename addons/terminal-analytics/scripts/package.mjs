import { build } from 'esbuild';
import { zipSync, strToU8, unzipSync } from 'fflate';
import { readFileSync, writeFileSync, mkdirSync } from 'node:fs';
import { createHash } from 'node:crypto';
import assert from 'node:assert/strict';

const json = readFileSync('manifest.json');
const manifest = JSON.parse(json);
const { version, name } = JSON.parse(readFileSync('package.json'));
assert.equal(manifest.version, version);
assert.equal(manifest.id, name);
const dependencies = Object.keys(manifest.hostDependencies);
const result = await build({
  entryPoints: ['src/index.tsx'], bundle: true, write: false, metafile: true,
  outfile: manifest.main, format: 'esm', jsx: 'automatic', target: ['chrome107', 'safari16'],
  minify: true, charset: 'utf8', external: dependencies,
});
assert.equal(result.outputFiles.length, 1, 'Expected one JS entry');
const js = result.outputFiles[0].contents;
for (const item of result.metafile.outputs[manifest.main].imports) {
  assert(item.external && (dependencies.includes(item.path) || item.path === 'react/jsx-runtime'), item.path);
}
assert(!Object.keys(result.metafile.inputs).some(path => path.includes('node_modules/')), 'Use host dependencies');
const files = {
  'manifest.json': json,
  [manifest.main]: js,
  'LICENSE-ta.txt': strToU8(readFileSync('kernel/LICENSE-ta.txt', 'utf8')),
};
// A fixed local calendar date also produces the same DOS timestamp across time zones.
const bytes = zipSync(files, { level: 9, mtime: new Date(2026, 11, 29, 0, 0, 0) });
const verified = unzipSync(bytes);
for (const [file, input] of Object.entries(files)) assert(Buffer.from(verified[file]).equals(input));
mkdirSync('dist', { recursive: true });
const out = name + '-' + version + '.zip';
writeFileSync('dist/' + out, bytes);
const line = createHash('sha256').update(bytes).digest('hex') + '  ' + out;
writeFileSync('dist/SHA256SUMS', line + '\n');
console.log(line, bytes.byteLength, 'bytes');
