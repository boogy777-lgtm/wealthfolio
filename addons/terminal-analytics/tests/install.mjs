import { bundleHost } from './bundle-host.mjs';
import { readFileSync, mkdirSync, writeFileSync } from 'node:fs';
import { resolve, join } from 'node:path';
import { createRequire } from 'node:module';
import { createHash } from 'node:crypto';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { execFileSync } from 'node:child_process';
import assert from 'node:assert/strict';
const repo = resolve(process.argv[2] || '../fork');
const runtime = resolve(process.argv[3] || '../qa/cli');
const { chromium } = createRequire(join(repo, 'package.json'))('@playwright/test');
const load = name => JSON.parse(readFileSync(name,'utf8'));
const version = load(join(repo,'package.json')).version;
const profile = mkdtempSync(join(tmpdir(),'analytics-install-'));
const zip = readFileSync('dist/terminal-analytics-0.3.0.zip');
const previous = readFileSync(process.env.PREVIOUS_ZIP || '../../../inputs/Terminal/terminal-analytics-0.2.0.zip');
const entry = await bundleHost(repo,'tests/install-entry.tsx');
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
let selected = previous;
const log = [];
const native = (cmd, p={}) => JSON.parse(execFileSync(join(runtime,version),[], {
  input:JSON.stringify({cmd,p}),env:{...process.env,QA_PROFILE_DIR:profile},encoding:'utf8'
}));
await page.exposeFunction('invokeLocal', (cmd,p={})=>{
  log.push(cmd);
  if (cmd==='plugin:dialog|open') {
    assert.equal(p.options.filters[0].extensions[0],'zip');
    return 'content://qa/analytics.zip';
  }
  if (cmd==='plugin:fs|read_file') {
    assert.equal(p.path,'content://qa/analytics.zip');
    return [...selected];
  }
  if(cmd==='check_all_addon_updates') return [];
  assert.equal(p.scopeId,'rnd-scope');
  if (cmd==='extract_addon_zip'||cmd==='install_addon_zip') {
    assert(Buffer.from(p.zipDataB64,'base64').equals(selected));
    p.bytes=[...selected]; delete p.zipDataB64;
  } else {
    assert(['list_installed_addons','load_addon_for_runtime','get_addon_storage_item','set_addon_storage_item'].includes(cmd),cmd);
    if(cmd!=='list_installed_addons') assert.equal(p.addonId,'terminal-analytics');
  }
  return native(cmd,p);
});
await page.addInitScript(()=>{
  if(window!==top) return;
  window.__TAURI_INTERNALS__={async invoke(cmd,p={}){
    if(cmd==='plugin:log|log'){ if(p.level>=4)console.error('Host',p.message); return; }
    if(cmd.startsWith('plugin:haptics|')) return;
    if(cmd==='get_platform') return {os:'android',is_mobile:true,is_desktop:false};
    return await window.invokeLocal(cmd,p);
  }};
});
const pin=page.locator('nav').getByText('Аналитика',{exact:true});
const button = name=>page.getByRole('button',{name,exact:true});
const frame=page.frameLocator('iframe[title*="Аналитика"]');
const target=id=>frame.getByTestId(id);
const read = ()=>native('get_addon_storage_item',{addonId:'terminal-analytics',key:'display.v1'});
const snap = async name=>{await page.waitForTimeout(500);await page.screenshot({path:screens+'/'+version+'-'+name+'.png',animations:'disabled'})};
async function install(tag){
  await page.goto(origin+'/settings/addons');
  await page.locator('button[title="Install from file"]').first().click();
  const dialog=page.getByRole('dialog').filter({has:button('Approve & install')});
  await dialog.waitFor();
  const consent=await dialog.innerText();
  assert(consent.includes('Аналитика') && consent.includes(tag),consent);
  assert(consent.includes('View price history') && !consent.includes('Network access'),consent);
  if(tag==='0.3.0') {report.consent=consent; await snap('permissions')}
  assert.equal(log.filter(c=>c==='install_addon_zip').length,tag==='0.3.0'?1:0);
  await button('Approve & install').click();
  await dialog.waitFor({state:'hidden'});
  await pin.waitFor({state:'visible'});
  await page.waitForTimeout(650);
  const items=native('list_installed_addons');
  assert.equal(items.length,1);
  assert.equal(items[0].metadata.version,tag);
  report.steps.push('install '+tag);
}
try {
  assert.equal(native('list_installed_addons').length,0);
  await install('0.2.0');
  await button('Unpin Аналитика from navigation').click();
  await pin.waitFor({state:'hidden'});
  await button('Pin Аналитика to navigation').click();
  await pin.waitFor({state:'visible'});
  report.steps.push('unpin and pin from installed card');
  await pin.click();
  await target('open-events').click();
  await target('filter-up').click();
  await page.waitForTimeout(650);
  const saved=read();
  assert(saved && saved.includes('up'),String(saved));
  report.steps.push('persist filter via SQLite');
  selected = zip;
  await install('0.3.0');
  await snap('installed');
  assert.equal(await page.getByText("v0.3.0",{exact:true}).count(),1);
  assert.equal(read(),saved);
  await pin.click();
  await target('open-events').click();
  await page.waitForTimeout(450);
  assert.equal(await target('filter-up').getAttribute('aria-pressed'),'true');
  await target('event-3').click();
  assert.match(await target('screen-basis').innerText(),/102/);
  report.steps.push('saved filter and EMA after upgrade');
  await page.reload();
  assert.match(await target('screen-basis').innerText(),/102/);
  assert.equal(await page.evaluate(()=>navigator.onLine),false);
  report.steps.push('offline reload');
  assert.deepEqual(report.blockedRequests,[]);
  assert.deepEqual(report.errors,[]);
  report.calls=log;
  report.pass=true;
  writeFileSync('dist/install-'+version+'.json',JSON.stringify(report,null,2)+'\n');
  console.log(JSON.stringify(report));
} catch (e) {
  console.error(log, (await page.locator('body').innerText()).slice(0,500));
  await page.screenshot({path:'dist/debug-'+version+'.png'});
  throw e;
} finally {
  await browser.close();
  rmSync(profile,{recursive:true,force:true});
}
