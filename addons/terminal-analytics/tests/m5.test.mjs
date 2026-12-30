import { test } from 'node:test';
import assert from 'node:assert/strict';
import { inspectM5 } from '../src/m5.ts';
import { variantStore } from '../src/variants.ts';

const symbol = 'ALFA@MISX', day = '2026-12-28';
const base = Date.parse(day + 'T10:00:00Z') / 1000;
const series = {source:'DEMO', instrument:symbol, venue:'MISX', interval:'M5', price_kind:'trades', adjustment:'as-received'};
const rows = [100,100,100,104,101].map((n,i) => ({revision:1, candle:{
  start:base + i*300, end:base + (i+1)*300, state:'closed', close:String(n), price_unit:'RUB',
}}));
const {variants} = (await variantStore({get:async () => null})).read().config;
const inspect = (data, signal) => inspectM5(data, symbol, day, variants, signal);

test('M5 archive runs both stored variants and recalculates a correction', async () => {
  const result = await inspect({series, rows});
  assert.deepEqual(result.columns[0].values,[null,null,100,102,101.5]);
  assert.equal(result.columns[1].values.at(-1),305/3);
  const updated = structuredClone(rows);
  updated[3].candle.close = '108.0';
  updated[3].revision++;
  assert.equal((await inspect({series,rows:updated})).columns[0].values.at(-1),102.5);
});
test('M5 restarts warm-up after a gap, allows elapsed real intervals and can be cancelled', async () => {
  const result = await inspect({series,rows:rows.filter((_,i) => i !== 2)});
  assert.equal(result.breaks,1);
  assert.deepEqual(result.columns[1].values,[null,null,null,null]);
  const live = structuredClone({series,rows});
  live.series.source = 'FINAM';
  for (const {candle} of live.rows) Object.assign(candle, {state:'elapsed',price_unit:'native'});
  assert.equal((await inspect(live)).columns[0].values.at(-1),101.5);
  await assert.rejects(inspect(live, AbortSignal.abort()), {name:'AbortError'});
});
test('M5 rejects daily data, wrong identity, wrong day, missing, duplicate and invalid candles', async () => {
  for (const patch of [{interval:'D1'},{instrument:'X'},{source:'unknown'},{venue:'other'}])
    await assert.rejects(inspect({series:{...series,...patch},rows}));
  for (const data of [[],[rows[0],rows[0]],rows.toReversed(),[{...rows[0],revision:0}],Array(289).fill(rows[0])])
    await assert.rejects(inspect({series,rows:data}));
  for (const patch of [{state:'open'},{start:base+1},{close:'NaN'},{close:'1e2'},{close:'0'}])
    await assert.rejects(inspect({series,rows:[{revision:1,candle:{...rows[0].candle,...patch}}]}));
  await assert.rejects(inspectM5({series,rows}, symbol, '2026-12-27', variants));
});
