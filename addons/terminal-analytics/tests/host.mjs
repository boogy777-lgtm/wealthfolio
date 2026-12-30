import { bundleHost } from './bundle-host.mjs';
import { readFileSync, mkdirSync, writeFileSync } from 'node:fs';
import { resolve, join } from 'node:path';
import { createRequire } from 'node:module';
import { createHash } from 'node:crypto';
import { unzipSync, strFromU8 } from 'fflate';
import assert from 'node:assert/strict';
const repo = resolve(process.argv[2] || '../fork');
const runtime = resolve(process.argv[3] || '../qa/runtime');
const { chromium } = createRequire(join(repo, 'package.json'))('@playwright/test');
const load = name => JSON.parse(readFileSync(name,'utf8'));
const version = load(join(repo,'package.json')).version;
const data = load(join(runtime,version+'.json'));
const zip = readFileSync('dist/terminal-analytics-0.3.0.zip');
const unpacked = unzipSync(zip);
assert.equal(data.files.find(f=>f.isMain).content, strFromU8(unpacked['dist/addon.js']));
const daily = load(join(runtime,'daily-'+version+'.json'));
const entry = await bundleHost(repo);
const dir = join(repo,'apps/frontend/public/__generated__');
const origin = 'http://127.0.0.1:4174';
const csp = load(join(repo,'apps/tauri/tauri.conf.json')).app.security.csp;
const html = '<!doctype html><html lang="en" class="light"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><link rel="stylesheet" href="/__generated__/addon-sandbox-runtime.css"></head><body class="font-sans"><div id="root" class="app-shell" data-mobile-navigation="true" data-nav-style="material"></div><script type="module" src="/host.js"></script></body></html>';
const screens = 'dist/screens';
mkdirSync(screens,{recursive:true});
const browser = await chromium.launch({executablePath:process.env.CHROMIUM || '/usr/bin/chromium', args:['--disable-dev-shm-usage']});
const report = { version, chromium:browser.version(), sha256:createHash('sha256').update(zip).digest('hex'), steps:[], blockedRequests:[], errors:[] };
const portrait={width:390,height:810}, landscape={width:810,height:390};
const context = await browser.newContext({viewport:portrait, locale:'ru-RU', reducedMotion:'reduce', serviceWorkers:'block', hasTouch:true});
const page = await context.newPage();
page.setDefaultTimeout(12000);
page.on('pageerror',e=>{report.errors.push(String(e));console.log('pageerror',e.message.slice(0,320))});
page.on('console',m=>{ if (['error','warning'].includes(m.type())) console.log(m.type(),m.text().slice(0,330)) });
// Serve only local bytes while Chromium is offline, including on reload.
await context.route('**/*',route=>{
  const url = new URL(route.request().url());
  if(url.origin===origin){
    if (url.pathname==='/host.js') return route.fulfill({body:Buffer.from(entry), contentType:'text/javascript'});
    if (url.pathname==='/__generated__/addon-sandbox-runtime.js' || url.pathname==='/__generated__/addon-sandbox-runtime.css')
      return route.fulfill({path:join(dir,url.pathname.split('/').pop())});
    if (route.request().isNavigationRequest()) return route.fulfill({body:html, contentType:'text/html', headers:{'Content-Security-Policy':csp}});
  }
  report.blockedRequests.push(url.pathname.slice(0,90));
  return route.abort();
});
await context.setOffline(true);
await page.addInitScript(({data,daily})=>{
  if (window!==top) return;
  // Failure injection only on an explicit second run after the happy paths.
  if(location.search==='?deny') data.metadata.permissions=[];
  window.testAddon=data;
  window.requestLog=[];
  window.routerCalls=[];
  window.addEventListener('message',e=>{
    if(e.data?.addonId===data.metadata.id && e.data?.type==='router.add') window.routerCalls.push(e.data.route);
  });
  const commands = {async invoke(cmd,p={}){
    if(cmd==='plugin:log|log') { if (p.level>=4) console.log('host',p.message); return; }
    if(cmd.startsWith('plugin:haptics|')) return;
    if(cmd==='get_platform') return {os:'android',is_mobile:true,is_desktop:false};
    if(p.scopeId!=='rnd-scope') throw new Error('test profile');
    window.requestLog.push(cmd);
    if(cmd==='list_installed_addons') return [{metadata:data.metadata,filePath:'demo'}];
    if(cmd==='get_quote_history') return p.symbol===daily[0].assetId ? daily : [];
    if(cmd==='finam_archive' && p.symbol==='ALFA@MISX' && p.day==='2026-12-28') {
      const t=Date.parse(p.day+'T10:00:00Z')/1000;
      return {
        series:{source:'DEMO', instrument:p.symbol, venue:'MISX', interval:'M5', price_kind:'trades', adjustment:'as-received'},
        rows:[100,100,100,104,101].map((n,i)=>({revision:1,candle:{
          start:t+i*300,end:t+(i+1)*300,state:'closed',close:String(n),price_unit:'RUB',
        }})),gaps:[],
      };
    }
    if(p.addonId!==data.metadata.id) throw new Error('add-on id');
    if(cmd==='load_addon_for_runtime') return data;
    if(cmd==='get_addon_storage_item') return localStorage.getItem('mock:'+p.key);
    if(cmd==='set_addon_storage_item') { localStorage.setItem('mock:'+p.key,p.value); return; }
    throw new Error('Unexpected IPC '+cmd);
  }};
  window.__TAURI_INTERNALS__=commands;
},{data,daily});
const frame=page.frameLocator('iframe[title*="Аналитика"]');
const target=id=>frame.getByTestId(id);
const click=id=>target(id).click();
const check=async id=>{
  const main=target('screen-'+id);
  await main.waitFor({state:'visible'});
  await page.waitForTimeout(100);
  const overflow=await main.evaluate(el=>el.ownerDocument.documentElement.scrollWidth-el.ownerDocument.documentElement.clientWidth);
  assert(overflow<=1,'Horizontal overflow '+overflow+'px on '+id);
  report.steps.push(id+'@'+page.viewportSize().width);
  console.log('visible', report.steps.at(-1));
};
const shot=async label=>{
  await page.waitForTimeout(240);
  await page.screenshot({path:screens+'/'+version+'-'+label+'.png',animations:'disabled'});
};
const go=async (button,id)=>{await click(button); await check(id)};
const back=async id=>{await page.goBack();await check(id)};
const text=async id=>target('screen-'+id).innerText();
const requireText=async(id,re)=>assert.match(await text(id),re);
const pin=page.locator('nav').getByText('Аналитика',{exact:true});
if (process.env.FAST_320) {
  try {
    await page.setViewportSize({width:320,height:680});
    await page.goto(origin+'/addons/terminal-analytics/bt-01');
    await check('bt-01');
    await target('variant-A').getByText('101.5',{exact:true}).waitFor();
    await check('bt-01');
    assert.deepEqual(report.blockedRequests,[]); assert.deepEqual(report.errors,[]);
    console.log('PASS host iframe at 320px with loaded variants');
  } finally { await browser.close(); }
  process.exit(0);
}
try {
  await page.goto(origin+'/dashboard');
  await pin.waitFor({state:'visible'});
  const checkHost=await page.evaluate(()=>({routes:routes.length,links:links.length,checked,online:navigator.onLine}));
  assert.deepEqual(checkHost,{routes:20,links:1,checked:{valid:true,warnings:[],errors:[],compatible:true},online:false});
  assert.equal(await page.locator('nav').getByText('Holdings').count(),0);
  await page.evaluate(()=>window.testPin(false));
  await page.locator('nav').getByText('Holdings').waitFor();
  await page.getByRole('button',{name:'More options'}).click();
  const link=page.getByRole('link',{name:'Аналитика'});
  await link.waitFor({state:'visible'});
  await shot('more');
  const start = Date.now();
  await link.click();
  await target('screen-catalog').waitFor();
  report.firstOpenMs=Date.now()-start;
  await check('catalog');
  await page.evaluate(()=>window.testPin(true));
  await pin.waitFor({state:'visible'});
  const registrations=await page.evaluate(()=>window.routerCalls);
  assert.deepEqual(registrations.map(x=>x.routeId).sort(),data.metadata.contributes.routes.map(x=>x.id).sort());
  assert.equal(await frame.locator('[data-testid^=open-bt-]').count(),12);
  await shot('catalog');
  await go('open-m5','m5');
  await click('demo-m5');
  assert(!(await page.evaluate(()=>requestLog)).includes('finam_archive'));
  await click('read-m5'); await target('m5-result').waitFor();
  await requireText('m5',/101,5/); await requireText('m5',/101,666667/);
  assert.equal((await page.evaluate(()=>requestLog)).filter(c=>c==='finam_archive').length,1);
  await shot('m5');
  await target('m5-symbol').fill('SBER@MISX');
  assert.equal(await target('m5-result').count(),0);
  await go('back','catalog');
  await go('open-events','events');
  await shot('events'); await click('filter-up');
  await go('event-3','basis');
  await requireText('basis',/102/);
  await requireText('basis',/104/);
  await shot('basis');
  await go('open-candle','candle');
  await requireText('candle',/780/);
  await shot('candle');
  await back('basis'); await back('events');
  assert.equal(await target('filter-up').getAttribute('aria-pressed'),'true');
  assert.equal(await target('event-4').count(),0);
  await click('filter-all'); await go('event-4','basis'); await requireText('basis',/101,5/);
  await go('open-candle','candle'); await go('to-events','events'); await go('back','catalog');
  await go('open-bt-09','bt-09');
  const tiles = await frame.locator('[data-testid^=asset-]').evaluateAll(els=>els.map(el=>el.getBoundingClientRect().height));
  assert(tiles[0]===tiles[1] && tiles[3]>tiles[0] && tiles[2]<tiles[0]);
  await shot('market'); await click('sector-bank');
  await go('asset-ALFA','instrument'); await shot('instrument'); await go('open-chart','bt-01');
  await requireText('bt-01',/101,5/);
  await frame.locator('svg.recharts-surface').first().waitFor();
  assert.equal(await target('screen-bt-01').locator('table').count(),1);
  const a=target('variant-A'), b=target('variant-B');
  await a.getByText('101.5',{exact:true}).waitFor();
  await frame.getByLabel('Период A',{exact:true}).fill('0');
  await a.getByRole('button',{name:'Сохранить A'}).click();
  assert.match(await a.getByRole('alert').innerText(),/period/);
  assert.match(await a.innerText(),/ревизия 1/);
  await frame.getByLabel('Период A',{exact:true}).fill('2');
  await a.getByRole('button',{name:'Сохранить A'}).click();
  await a.getByText('101.5555555556',{exact:true}).waitFor();
  assert.match(await a.innerText(),/ревизия 2/); assert.match(await b.innerText(),/ревизия 1/);
  await page.waitForTimeout(300); await page.reload(); await check('bt-01');
  await a.getByText('101.5555555556',{exact:true}).waitFor();
  assert.equal(await frame.getByLabel('Период A',{exact:true}).inputValue(),'2');
  await frame.getByLabel('Период A',{exact:true}).fill('3');
  await a.getByLabel('Цепочка').check();
  await a.getByRole('button',{name:'Сохранить A'}).click();
  await a.getByText('101.75',{exact:true}).waitFor();
  await frame.getByRole('button',{name:'Исправить закрытие 10:15 на 100'}).click();
  await a.getByText('100.25',{exact:true}).waitFor();
  await frame.getByRole('button',{name:'Вернуть исходную свечу 10:15'}).click();
  await a.getByLabel('Цепочка').uncheck();
  await a.getByRole('button',{name:'Сохранить A'}).click();
  await a.getByText('101.5',{exact:true}).waitFor();
  report.steps.push('WF-06 variants, chain, correction and reload in host iframe');
  await shot('chart');
  await page.setViewportSize(landscape); await check('bt-01'); await shot('chart-wide');
  await click('toggle-sma'); await go('open-board','bt-08'); await click('call-100');
  await page.setViewportSize(portrait); await check('bt-08'); await shot('board');
  await go('open-position','bt-05');
  assert.match(await target('pnl').innerText(),/120/);
  await requireText('bt-05',/104/); await requireText('bt-05',/80/);
  await shot('position'); await page.setViewportSize(landscape); await check('bt-05'); await shot('position-wide');
  await click('qty-plus'); assert.match(await target('pnl').innerText(),/180/);
  await go('open-contract','contract'); await shot('contract');
  await back('bt-05'); assert.equal(await target('qty').innerText(),'3');
  await back('bt-08'); assert.equal(await target('call-100').getAttribute('aria-pressed'),'true');
  await back('bt-01'); assert.equal(await target('toggle-sma').getAttribute('aria-pressed'),'false');
  await back('instrument'); await back('bt-09');
  assert.equal(await target('sector-bank').getAttribute('aria-pressed'),'true');
  await page.setViewportSize(portrait);
  assert(!(await page.evaluate(()=>requestLog)).includes('get_quote_history'));
  await page.reload(); await check('bt-09'); await pin.waitFor();
  assert.equal(await target('sector-bank').getAttribute('aria-pressed'),'true');
  await go('back','catalog');
  await go('open-daily','daily');
  await target('daily-id').fill('NO-DATA'); await click('read-daily');
  await frame.getByRole('alert').waitFor();
  await requireText('daily', /нет сохранённых/);
  await target('daily-id').fill(daily[0].assetId); await click('read-daily');
  await target('daily-result').waitFor();
  await requireText('daily',/101,5/); await requireText('daily',/101,666667/);
  assert.equal((await page.evaluate(()=>requestLog)).filter(c=>c==='get_quote_history').length,3);
  await shot('daily');
  await target('daily-result').evaluate(el=>el.scrollIntoView({block:'end'}));
  await shot('daily-table');
  await go('back','catalog');
  for(const tool of ['02','03','04','06','07','10','11','12']){
    await go('open-bt-'+tool,'bt-'+tool);
    if(tool!=='02') await requireText('bt-'+tool,/Не реализовано/);
    await go('back','catalog');
  }
  await go('open-bt-05','bt-05');
  assert.equal(await target('qty').innerText(),'3');
  await click('qty-minus'); await go('open-contract','contract'); await go('back','bt-05');
  await page.evaluate(()=>document.documentElement.classList.replace('light','dark'));
  await target('screen-bt-05').evaluate(el=>el.ownerDocument.defaultView.scrollTo(0,0));
  await shot('position-dark');
  await page.setViewportSize(landscape);
  await page.goto(origin+'/addons/terminal-analytics?deny');
  await check('catalog');
  await go('open-daily','daily');
  await target('daily-id').fill(daily[0].assetId); await click('read-daily');
  await frame.getByRole('alert').waitFor();
  await requireText('daily', /quotes.getHistory/);
  assert(!(await page.evaluate(()=>requestLog)).includes('get_quote_history'));
  await go('back','catalog'); await go('open-m5','m5');
  await click('demo-m5'); await click('read-m5');
  await frame.getByRole('alert').waitFor();
  await requireText('m5',/quotes.getCandles/);
  assert(!(await page.evaluate(()=>requestLog)).includes('finam_archive'));
  await go('back','catalog'); await go('open-events','events');
  await go('event-3','basis'); await go('open-candle','candle');
  await go('back','basis'); await go('back','events'); await go('back','catalog');
  await page.setViewportSize({width:320,height:680}); await check('catalog');
  await go('open-bt-09','bt-09'); await go('asset-ALFA','instrument');
  await go('open-chart','bt-01'); await go('open-board','bt-08'); await click('put-100');
  await go('open-position','bt-05'); assert.match(await target('pnl').innerText(),/120/);
  await go('open-contract','contract');
  for(const id of ['bt-05','bt-08','bt-01','instrument','bt-09','catalog']) await go('back',id);
  assert.deepEqual(report.blockedRequests,[]);
  assert.deepEqual(report.errors,[]);
  report.pass=true;
} catch(e) {
  console.error(String(e).slice(0,850));
  await shot('failed').catch(()=>{});
  console.error(await page.evaluate(()=>({url:location.pathname,err:window.startFailed,body:document.body.innerText.slice(0,440),count:window.routerCalls?.length,ipc:window.requestLog?.slice(-10)})));
  console.error(await frame.locator('body').innerText({timeout:800}).then(x=>x.slice(0,520)).catch(()=>'-'));
  process.exitCode=1;
} finally {
  writeFileSync('dist/host-'+version+'.json',JSON.stringify(report,null,2));
  console.log(JSON.stringify(report));
  await browser.close();
}
