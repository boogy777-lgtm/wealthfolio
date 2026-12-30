// RND-001 • Node 24.24 + compiled Wasm • npm run build && npm test
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { unzipSync, strFromU8 } from 'fflate';
import { normalize, inspectDaily } from '../src/history.ts';
import { preferences } from '../src/platform.ts';
import { optionPnl, optionBreakEven } from '../src/engine.ts';
import { market } from '../src/ui/demo.ts';
import { wasm } from '../kernel/generated.ts';

const id='SEC:DEMO:XMOS';
const data=[100,100,100,104,101].map((close,i)=>({
  timestamp:'2026-01-'+(12+i)+'T15:00:00Z', close:String(close), assetId:id, dataSource:'DEMO', currency:'RUB',
})).reverse();

test('The three canonical files, digest, one link, all routes and two local methods',()=>{
  const file='terminal-analytics-0.3.0.zip';
  const zip=readFileSync('dist/'+file);
  assert.equal(readFileSync('dist/SHA256SUMS','utf8').trim(),createHash('sha256').update(zip).digest('hex')+'  '+file);
  const items=unzipSync(zip);
  assert.deepEqual(Object.keys(items).sort(),['LICENSE-ta.txt','dist/addon.js','manifest.json']);
  const m=JSON.parse(strFromU8(items['manifest.json']));
  assert.deepEqual(m,JSON.parse(readFileSync('manifest.json','utf8')));
  assert.equal(m.network,undefined);
  assert.deepEqual(m.permissions.map(p=>[p.category,p.functions]),[['quotes',['getHistory','getCandles']]]);
  assert.equal(m.contributes.links.sidebar.length,1);
  assert.equal(m.contributes.links.sidebar[0].route,'catalog');
  assert.equal(m.contributes.routes.length,20);
  assert.equal(new Set(m.contributes.routes.map(x=>x.id)).size,20);
  assert.equal(new Set(m.contributes.routes.map(x=>x.path)).size,20);
  for(let i=1;i<=12;i++) assert(m.contributes.routes.some(x=>x.path==='bt-'+String(i).padStart(2,'0')));
  const code=strFromU8(items[m.main]);
  assert(code.includes(wasm));
  assert(code.includes('.api.quotes.getHistory('));
  assert(code.includes('.api.quotes.getCandles('));
  assert.doesNotMatch(code,/\.api\.(?:network|secrets|accounts|portfolio|market|activities)|\bfetch\(|\bXMLHttpRequest\b|\bWebSocket\b|\blocalStorage\b|\bsessionStorage\b|\.quotes\.update\(/);
});
test('Daily descending decimal strings → chronological prices, two reads, stable input',async()=>{
  const before=structuredClone(data);
  const calls=[];
  const rows=await inspectDaily(async asset=>{calls.push(asset);return calls.length===1 ? data : data.toReversed()},id);
  assert.deepEqual(calls,[id,id]);
  assert.deepEqual(data,before);
  assert.deepEqual(rows.map(row=>row.close),[100,100,100,104,101]);
  assert.deepEqual(rows.map(row=>row.ema),[null,null,100,102,101.5]);
  assert(Math.abs(rows.at(-1).sma-305/3)<1e-10);
  assert.deepEqual(rows.map(row=>row.cross),[0,0,0,1,-1]);
});
test('Reject mixed asset, source, currency, dates, duplicates, empty and oversized input',()=>{
  for(const patch of [{assetId:'other'},{dataSource:'other'},{currency:'USD'},{timestamp:'2026-02-31'},
      {timestamp:data[1].timestamp},{timestamp:'2026-02-01T10:00:00'},{close:'NaN'},{close:null},{close:''}]){
    assert.throws(()=>normalize([{...data[0],...patch},...data.slice(1)],id));
  }
  assert.throws(()=>normalize([],id));
  assert.throws(()=>normalize(Array(20001).fill(data[0]),id));
  assert.equal(normalize([{...data[0],close:0}],id)[0].close,0);
});
test('A changed input invalidates the displayed result, never substitute demo data',async()=>{
  let n=0;
  await assert.rejects(inspectDaily(async()=>++n===1 ? data : data.slice(1),id), /изменился/);
  await assert.rejects(inspectDaily(async()=>{throw new Error('denied')},id),/denied/);
  const rows=await inspectDaily(async()=>data.slice(0,2),id);
  assert.equal(rows.at(-1).ema,null);
});
test('Only valid choices persist. Delayed writes keep the latest selection after reload',async()=>{
  const records = {};
  const storage = {
    get:async k=>records[k]??null,
    set:async(k,v)=>{ if(v.includes('bank')) await new Promise(r=>setTimeout(r,12)); records[k]=v; }
  };
  const prefs=await preferences(storage);
  prefs.save({qty:'12',sector:'bank',asset:'ALFA',extra:'bad'});
  prefs.save({qty:'3',sector:'energy',asset:'DELT',strike:'110',kind:'put',sma:'off'});
  await prefs.settled();
  assert.deepEqual(Object.keys(records),['display.v1']);
  assert.deepEqual((await preferences(storage)).read().settings,{qty:'3',sector:'energy',asset:'DELT',strike:'110',kind:'put',sma:'off'});
});
test('No destructive write on corrupt or unavailable preferences, recover from write error',async()=>{
  let writes=0;
  for(const get of [async()=>'{',async()=>{throw new Error()}]){
    const prefs=await preferences({get, set:async()=>writes++});
    prefs.save({event:'4'}); await prefs.settled();
    assert.equal(prefs.read().settings.event,'4'); assert(prefs.read().error);
    assert.equal(writes,0);
  }
  const prefs=await preferences({get:async()=>null, set:async()=>{if(!writes++) throw new Error()}});
  prefs.save({event:'4'}); await prefs.settled(); assert(prefs.read().error);
  prefs.save({event:'3'}); await prefs.settled(); assert.equal(prefs.read().error,undefined);
});
test('All 120 board selections, payoff at five points and break-even',()=>{
  let count=0;
  for(const asset of market) for(const row of asset.options) for(const kind of ['call','put']) for(let q=1;q<=5;q++) {
    count++;
    const p=row[kind].at(-1);
    const be=optionBreakEven(row.strike,p,kind);
    assert.equal(be,row.strike+(kind==='call'?p:-p));
    for(const s of [80,90,100,110,120,be]) {
      const expected=(Math.max(0,kind==='call'?s-row.strike:row.strike-s)-p)*10*q;
      assert(Math.abs(optionPnl(s,row.strike,p,q,kind)-expected)<1e-9);
    }
  }
  assert.equal(count,120);
});
