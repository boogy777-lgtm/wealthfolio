import { test } from 'node:test';
import assert from 'node:assert/strict';
import { calculate, validateVariant, variantStore } from '../src/variants.ts';
const closes = [100, 100, 100, 104, 101];
const stage = (method, period, input = 'close', id = 'first') => ({ id, method, period, input });
const variant = stages => ({ id: 'A', revision: 1, stages });
const values = (rows, id = 'first') => rows[id].map(r => r.value);
const near = (x, y) => assert.ok(Math.abs(x-y) < 1e-9, `${x} != ${y}`);
test('WF-06 warmup, parameter, chain, crossing and corrected candle', async () => {
  const ema = await calculate(variant([stage('EMA',3)]), closes);
  assert.deepEqual(values(ema), [null,null,100,102,101.5]);
  assert.deepEqual(ema.first.map(x => x.cross), [0,0,0,1,-1]);
  const sma = await calculate(variant([stage('SMA',3)]), closes);
  near(values(sma)[3], 304/3); near(values(sma)[4], 305/3);
  const two = values(await calculate(variant([stage('EMA',2)]), closes));
  assert.deepEqual(two.slice(0,3),[null,100,100]); near(two[3], 102.6666666667); near(two[4],101.5555555556);
  const chained = await calculate(variant([stage('EMA',3),stage('SMA',2,'first','second')]),closes);
  assert.deepEqual(values(chained,'second'),[null,null,null,101,101.75]);
  const corrected = await calculate(variant([stage('EMA',3)]),[100,100,100,100,101]);
  assert.deepEqual(values(corrected),[null,null,100,100,100.5]);
  assert.deepEqual(corrected.first.map(x => x.cross),[0,0,0,0,1]);
});
test('Invalid fields, cycles, wrong inputs, missing and nonfinite candles are rejected', async () => {
  for(const item of [variant([stage('EMA',0)]),variant([stage('EMA',2.5)]),variant([stage('BOGUS',3)]),variant([stage('EMA',3,'bad')]),variant([stage('EMA',3,42)]),variant([stage('EMA',3,'second'),stage('SMA',2,'first','second')])]) assert.throws(() => validateVariant(item),/поле/);
  for(const data of [[100,NaN],[100,Infinity],[100,,101]]) await assert.rejects(calculate(variant([stage('EMA',3)]),data),/closes/);
});
test('Cancellation and isolated concurrent calculations', async () => {
  const controller = new AbortController(); const pending = calculate(variant([stage('EMA',3)]),Array(3000).fill(100),controller.signal); controller.abort();
  await assert.rejects(pending, {name:'AbortError'});
  const [a,b] = await Promise.all([calculate(variant([stage('EMA',3)]),closes),calculate({...variant([stage('SMA',2)]),id:'B'},closes)]);
  assert.deepEqual(values(a),[null,null,100,102,101.5]); assert.deepEqual(values(b),[null,100,100,102,102.5]);
});
test('Storage: independent revision, reload, invalid update and write failure retry', async () => {
  const records = {'display.v1':'{"sector":"bank"}'}; let fail = false;
  const storage = { get: async k => records[k] ?? null, set: async (k,v) => { if(fail) throw Error('failed'); records[k]=v; } };
  const store = await variantStore(storage); const [a,b] = store.read().config.variants;
  store.save({...a, stages:[stage('EMA',2)]}); await store.settled();
  assert.deepEqual(store.read().config.variants[1],b); assert.equal(store.read().config.variants[0].revision,2);
  assert.throws(()=>store.save({...a,stages:[stage('EMA',0)]}),/period/);
  assert.equal(store.read().config.variants[0].stages[0].period,2);
  assert.deepEqual((await variantStore(storage)).read().config,store.read().config);
  assert.equal(records['display.v1'],'{"sector":"bank"}');
  fail=true; store.save({...b,stages:[stage('SMA',4)]}); await store.settled(); assert.ok(store.read().error);
  fail=false; store.save(store.read().config.variants[1]); await store.settled(); assert.equal(store.read().error,undefined);
  assert.deepEqual((await variantStore(storage)).read().config,store.read().config);
});
test('Corrupt persisted state is never overwritten', async () => {
  let writes = 0; const store = await variantStore({get:async()=>'{',set:async()=>writes++});
  store.save(variant([stage('EMA',2)])); await store.settled(); assert.equal(writes,0); assert.ok(store.read().error);
});
test('Closed bar boundary rejects gaps, future availability, stale data and mixed series', async () => {
  const { closedPrices } = await import('../src/candles.ts');
  const base = {source:'demo',instrument:'ALFA',session:'main',priceBasis:'RUB',calendar:'demo-v1',intervalMs:300000,state:'closed',revision:1,open:100,high:105,low:99,close:100,volume:1};
  const bars = closes.map((close,i)=>({...base,close,start:i*300000,end:(i+1)*300000,availableAt:(i+1)*300000}));
  assert.deepEqual(closedPrices(bars,1500000,0),closes);
  for(const [index,patch] of [[1,{start:600000,end:900000}],[1,{source:'other'}],[2,{state:'open'}],[4,{availableAt:1500001}],[4,{close:NaN}],[4,{revision:0}],[4,{high:90}]]) {
    const changed = bars.map((b,i)=>i===index?{...b,...patch}:b); assert.throws(()=>closedPrices(changed,1500000,0),/поле/);
  }
  assert.throws(()=>closedPrices(bars,1500001,0),/устаревание/);
});
test('Native and Wasm bit-identical for WF-06 stages, chain and correction', async () => {
  const {execFileSync} = await import('node:child_process');
  const native = execFileSync('cargo',['run','--quiet','--release','--locked','--example','wf06'],{cwd:new URL('../kernel/',import.meta.url),encoding:'utf8'}).trim().split('\n').map(line=>line.trim().split(/\s+/));
  const chained=await calculate(variant([stage('EMA',3),stage('SMA',2,'first','second')]),closes);
  const rest=await Promise.all([calculate(variant([stage('SMA',3)]),closes),calculate(variant([stage('EMA',2)]),closes),calculate(variant([stage('EMA',3)]),[100,100,100,100,101])]);
  const all=[values(chained),values(chained,'second'),...rest.map(x=>values(x))];
  const bits = n => { if(n===null) return 'none';const b=new ArrayBuffer(8);const v=new DataView(b);v.setFloat64(0,n);return v.getBigUint64(0).toString(16).padStart(16,'0'); };
  assert.deepEqual(all.map(a=>a.map(bits)),native);
});
