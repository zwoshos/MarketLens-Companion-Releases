const {test}=require('node:test');
const assert=require('node:assert/strict');
const fs=require('node:fs');
const vm=require('node:vm');
const path=require('node:path');
const ts=require('typescript');
const compile=(source)=>ts.transpileModule(source,{compilerOptions:{module:ts.ModuleKind.CommonJS,target:ts.ScriptTarget.ES2022},reportDiagnostics:true});
const setupModule={exports:{}};
vm.runInNewContext(compile(fs.readFileSync(path.join(__dirname,'../src/setup.ts'),'utf8')).outputText,setupModule);
const source=fs.readFileSync(path.join(__dirname,'../src/App.vue'),'utf8').split('<script setup lang="ts">')[1].split('</script>')[0];
const compiled=compile(source+'\nexport {screen, step, selected, retail, forever, canContinue, errors, pathErrors, paths, settingsSection, detectOne, toggleProduct, next, back, finish, initialize, beginEdit, cancelEdit, update, updateNotice, loadCatalog, openSettingsSection, saveChanges, canSave, notifications, language, startWindows, launchMinimized, companionUpdate, checkCompanionUpdate, openCompanionDownloads, fatal, retailSources};');
assert.equal(compiled.diagnostics.length,0);
const copy=x=>JSON.parse(JSON.stringify(x));
const tick=()=>new Promise(r=>setImmediate(r));
function harness({rDone=false,fDone=false,retailError=false,foreverError=false,retailUpdateError=false,wrongRetailPath=false,companionUpdates=[]}={}){
 let r={wowPath:rDone?'C:/WoW/_retail_':null,region:'eu',selectedRealms:[],includeCommodities:true,autoUpdates:true,updateIntervalMinutes:rDone?60:5,startWithWindows:!rDone&&!fDone,notifications:false,launchMinimized:!rDone&&!fDone,language:'de',setupCompleted:rDone,installed:{},lastUpdateAt:null,lastSourceUpdateAt:null,lastError:null};
 let f={path:fDone?'C:/WoW/_forever_':null,region:'eu',markets:fDone?['eu:pve:alliance']:[],autoUpdates:!fDone,intervalMinutes:fDone?60:5,setupCompleted:fDone,lastUpdateAt:null,lastSourceAt:null,lastError:null,installedFingerprint:null};
 const calls=[];let mount;const state=()=>({settings:copy(r),updateRunning:false});
 const backend={getState:async()=>state(),detectWowPaths:async()=>{calls.push('detect-retail');return ['C:/WoW/_retail_'];},normalizeWowPath:async p=>{if(wrongRetailPath)throw Error('Select the live _retail_ folder');return p;},fetchCatalog:async()=>{calls.push('catalog-retail');if(retailError)throw Error('HTTP 400');return {regions:{eu:{commodities:{available:true},connectedRealms:[]}}};},saveSettings:async x=>{calls.push(`save-retail:${x.setupCompleted}:${x.autoUpdates}`);r=copy(x);return state();},updateNow:async()=>{calls.push('update-retail');if(retailUpdateError)throw Error('Retail package checksum failed');r.installed={test:{}};return {};}};
 backend.checkCompanionUpdate = async () => {
  const result = companionUpdates.shift();
  if (result instanceof Error) throw result;
  return result ?? null;
 };
 backend.openCompanionDownloads = async () => { calls.push('open-companion-downloads'); };
 const invoke=async(cmd,args)=>{switch(cmd){case 'get_forever_settings':return copy(f);case 'detect_forever_paths':calls.push('detect-forever');return ['C:/WoW/_forever_'];case 'normalize_forever_path':return args.path;case 'fetch_forever_catalog':calls.push('catalog-forever');return {markets:[{key:'eu:pve:alliance',available:true},{key:'eu:pve:horde',available:false}]};case 'save_forever_settings':calls.push(`save-forever:${args.incoming.setupCompleted}:${args.incoming.autoUpdates}`);f=copy(args.incoming);return copy(f);case 'update_forever':calls.push('update-forever');if(foreverError){f.lastError='Download failed';throw Error('Download failed');}f.installedFingerprint='ok';return copy(f);default:throw Error(cmd);}};
 const vue={ref:value=>({value}),computed:fn=>({get value(){return fn();}}),onMounted:fn=>mount=fn,onBeforeUnmount:()=>{}};
 const timeouts = new Map();
 let now = 0;
 let timeoutId = 0;
 const setTimeout = (callback, delay) => {
  const id = ++timeoutId;
  timeouts.set(id, {callback, due: now + delay});
  return id;
 };
 function advance(ms) {
  now += ms;
  for (const [id, timeout] of timeouts) {
   if (timeout.due <= now) {
    timeouts.delete(id);
    timeout.callback();
   }
  }
 }
 const ctx={exports:{},require:id=>id==='vue'?vue:id==='./api'?{backend}:id==='./setup'?setupModule.exports:id==='@tauri-apps/api/core'?{invoke}:id==='@tauri-apps/api/event'?{listen:async()=>()=>{}}:{default:''},setInterval:()=>0,clearInterval:()=>{},setTimeout,clearTimeout:id=>timeouts.delete(id),console};
 vm.runInNewContext(compiled.outputText,ctx);
 return {...ctx.exports,calls,advance,start:async()=>{await mount();await tick();}};
}
const selectedKeys=h=>Array.from(h.selected.value);
async function selectForever(h){h.toggleProduct('forever');await h.next();await h.next();h.forever.value.markets=['eu:pve:alliance'];await h.next();}
test('fresh install starts step 1 without any catalog or path detection',async()=>{const h=harness();await h.start();assert.equal(h.screen.value,'setup');assert.equal(h.step.value,0);assert.equal(h.canContinue.value,false);assert.deepEqual(h.calls,[]);});
test('Forever only never fetches or updates Retail',async()=>{const h=harness({retailError:true});await h.start();await selectForever(h);assert.equal(h.step.value,3);assert.deepEqual(h.calls,['detect-forever','catalog-forever']);await h.finish();assert.equal(h.screen.value,'dashboard');assert.equal(h.retail.value.setupCompleted,false);assert.equal(h.forever.value.setupCompleted,true);assert.equal(h.forever.value.autoUpdates,true);assert.equal(h.forever.value.installedFingerprint,'ok');assert.ok(!h.calls.includes('update-retail'));assert.ok(!h.calls.includes('catalog-retail'));await h.initialize();assert.equal(h.screen.value,'dashboard');assert.deepEqual(selectedKeys(h),['forever']);});
test('Retail only never fetches Forever',async()=>{const h=harness();await h.start();h.toggleProduct('retail');await h.next();await h.next();await h.next();await h.finish();assert.equal(h.screen.value,'dashboard');assert.ok(h.calls.includes('update-retail'));assert.ok(!h.calls.includes('catalog-forever'));assert.ok(!h.calls.includes('update-forever'));});
test('both products install sequentially, with automatic updates disabled during install',async()=>{const h=harness();await h.start();h.toggleProduct('retail');h.toggleProduct('forever');await h.next();await h.next();h.forever.value.markets=['eu:pve:alliance'];await h.next();await h.finish();assert.equal(h.screen.value,'dashboard');assert.ok(h.calls.indexOf('update-retail')<h.calls.indexOf('update-forever'));assert.ok(h.calls.indexOf('save-retail:true:false')<h.calls.indexOf('update-retail'));assert.ok(h.calls.indexOf('save-forever:true:false')<h.calls.indexOf('update-forever'));});
test('unavailable market prevents advancing',async()=>{const h=harness();await h.start();h.toggleProduct('forever');await h.next();await h.next();h.forever.value.markets=['eu:pve:horde'];assert.equal(h.canContinue.value,false);await h.next();assert.equal(h.step.value,2);});
test('Retail catalog failure stays isolated; back allows Forever-only setup',async()=>{const h=harness({retailError:true});await h.start();h.toggleProduct('retail');h.toggleProduct('forever');await h.next();await h.next();assert.match(h.errors.value.retail,/400/);h.back();h.back();h.toggleProduct('retail');await h.next();await h.next();h.forever.value.markets=['eu:pve:alliance'];assert.equal(h.canContinue.value,true);});
test('completed installations start dashboard without network catalog fetch',async()=>{for(const flags of [{rDone:true},{fDone:true},{rDone:true,fDone:true}]){const h=harness(flags);await h.start();assert.equal(h.screen.value,'dashboard');assert.deepEqual(h.calls,[]);}});
test('Retail shows the installed timestamp of each market without fetching the catalog', async () => {
  const h = harness({rDone:true});
  await h.start();
  h.retail.value.lastSourceUpdateAt = 200;
  h.retail.value.selectedRealms = [3686, 3703];
  h.retail.value.installed = {
    'eu:cr:3686': {sourceUpdatedAt:200, realmNames:['Antonidas']},
    'eu:commodities': {sourceUpdatedAt:300},
    'eu:cr:531': {sourceUpdatedAt:250},
  };
  assert.deepEqual(copy(h.retailSources.value), [
    {market:'eu:commodities', label:'EU-Waren (regionsweit)', timestamp:300},
    {market:'eu:cr:3686', label:'Realmverbund · Antonidas', timestamp:200},
    {market:'eu:cr:531', label:'Realmverbund 531', timestamp:250},
  ]);
  assert.deepEqual(h.calls, []);
  h.language.value = 'en';
  assert.equal(h.retailSources.value[1].label, 'Connected realm · Antonidas');
});

test('a Companion update links to downloads and survives a temporary network failure',async()=>{
 const release = {version:'2.0.2',downloadUrl:'https://github.com/zwoshos/MarketLens-Companion-Releases/releases'};
 const h = harness({rDone:true,companionUpdates:[release,new Error('offline'),null]});
 await h.start();
 assert.equal(h.screen.value,'dashboard');
 assert.deepEqual(h.companionUpdate.value,release);
 await h.openCompanionDownloads();
 assert.deepEqual(h.calls,['open-companion-downloads']);
 await h.checkCompanionUpdate();
 assert.deepEqual(h.companionUpdate.value,release);
 assert.equal(h.fatal.value,'');
 await h.checkCompanionUpdate();
 assert.equal(h.companionUpdate.value,null);
});
test('the first Companion version check leaves the dashboard usable when offline',async()=>{
 const h = harness({fDone:true,companionUpdates:[new Error('offline')]});
 await h.start();
 assert.equal(h.screen.value,'dashboard');
 assert.equal(h.companionUpdate.value,null);
 assert.equal(h.fatal.value,'');
});
test('failed initial download is visible on dashboard and settings remain configured',async()=>{const h=harness({foreverError:true});await h.start();await selectForever(h);await h.finish();assert.equal(h.screen.value,'dashboard');assert.match(h.errors.value.forever,/Download failed/);assert.equal(h.forever.value.setupCompleted,true);assert.equal(h.forever.value.installedFingerprint,null);});
test('editing existing config can be cancelled without saving',async()=>{const h=harness({fDone:true});await h.start();await h.beginEdit();h.toggleProduct('retail');await h.cancelEdit();assert.equal(h.screen.value,'dashboard');assert.deepEqual(selectedKeys(h),['forever']);assert.ok(!h.calls.some(x=>x.startsWith('save')));});


test('settings is a separate screen, preferences can save without fetching or updating markets',async()=>{const h=harness({fDone:true,retailError:true});await h.start();await h.beginEdit();assert.equal(h.screen.value,'settings');await h.openSettingsSection(3);h.notifications.value=true;h.language.value='en';h.forever.value.intervalMinutes=120;assert.equal(h.canSave.value,true);await h.saveChanges();assert.equal(h.screen.value,'dashboard');assert.equal(h.retail.value.language,'en');assert.equal(h.retail.value.notifications,true);assert.equal(h.forever.value.intervalMinutes,120);assert.ok(!h.calls.some(x=>x.startsWith('catalog-')||x.startsWith('update-')));});
test('changing market selection requires catalog validation and updates only selected changed product',async()=>{const h=harness({fDone:true});await h.start();await h.beginEdit();h.forever.value.path='D:/WoW/_forever_';assert.equal(h.canSave.value,false);await h.openSettingsSection(2);assert.equal(h.canSave.value,true);await h.saveChanges();assert.ok(h.calls.includes('update-forever'));assert.ok(!h.calls.includes('update-retail'));});
test('adding Retail to settings does not allow save until installation and data are valid',async()=>{const h=harness({fDone:true});await h.start();await h.beginEdit();h.toggleProduct('retail');assert.equal(h.settingsSection.value,1);assert.equal(h.canSave.value,false);await h.detectOne('retail');assert.equal(h.settingsSection.value,2);assert.equal(h.canSave.value,true);await h.saveChanges();assert.ok(h.calls.includes('update-retail'));assert.ok(!h.calls.includes('update-forever'));});
test('Windows paths render as DOS or UNC without modifying canonical input',()=>{const f=setupModule.exports.displayPath;assert.equal(f(String.raw`\\?\C:\Program Files (x86)\World of Warcraft\_forever_`),String.raw`C:\Program Files (x86)\World of Warcraft\_forever_`);assert.equal(f(String.raw`\\?\UNC\server\share\_retail_`),String.raw`\\server\share\_retail_`);assert.equal(f(String.raw`\\?\Volume{GUID}\foo`),String.raw`\\?\Volume{GUID}\foo`);assert.equal(f('C:/WoW/_retail_'),'C:/WoW/_retail_');});
test('first setup shows the default updates and Windows startup preferences', async () => {
  const h = harness();
  await h.start();
  assert.equal(h.retail.value.autoUpdates, true);
  assert.equal(h.retail.value.updateIntervalMinutes, 5);
  assert.equal(h.forever.value.autoUpdates, true);
  assert.equal(h.forever.value.intervalMinutes, 5);
  assert.match(fs.readFileSync(path.join(__dirname,'../src/App.vue'),'utf8'),/\[5,15,30,60,120,240,1440\]/);
  assert.equal(h.startWindows.value, true);
  assert.equal(h.launchMinimized.value, true);
  assert.equal(h.notifications.value, false);
  await selectForever(h);
  await h.finish();
  assert.equal(h.retail.value.startWithWindows, true);
  assert.equal(h.retail.value.launchMinimized, true);
  assert.equal(h.retail.value.notifications, false);
  assert.equal(h.forever.value.autoUpdates, true);
});

test('existing setup keeps previously saved preferences', async () => {
  const h = harness({fDone: true});
  await h.start();
  assert.equal(h.screen.value, 'dashboard');
  assert.equal(h.startWindows.value, false);
  assert.equal(h.launchMinimized.value, false);
  assert.equal(h.forever.value.autoUpdates, false);
  assert.equal(h.forever.value.intervalMinutes, 60);
});

test('update success has no obsolete first-install restart instruction',async()=>{const h=harness();await h.start();await selectForever(h);await h.finish();const vue=fs.readFileSync(path.join(__dirname,'../src/App.vue'),'utf8');assert.ok(vue.includes('Marktdaten erfolgreich installiert.'));assert.doesNotMatch(vue,/Restart WoW|Starte WoW neu|WoW neu starten|first installation/);});

test('updating both products shows one success notice for five seconds', async () => {
  const h = harness({rDone: true, fDone: true});
  await h.start();
  await h.update();
  assert.deepEqual(h.calls, ['update-retail', 'update-forever']);
  assert.equal(h.updateNotice.value, 'Marktdaten erfolgreich installiert.');
  h.advance(4999);
  assert.ok(h.updateNotice.value);
  h.advance(1);
  assert.equal(h.updateNotice.value, '');
});

test('a later update replaces the success timer and leaves an error visible', async () => {
  const h = harness({rDone: true, fDone: true, foreverError: true});
  await h.start();
  await h.update();
  assert.match(h.updateNotice.value, /Retail/);
  assert.match(h.errors.value.forever, /Download failed/);
  h.advance(4000);
  await h.update('retail');
  h.advance(1000);
  assert.match(h.updateNotice.value, /Retail/);
  h.advance(4000);
  assert.equal(h.updateNotice.value, '');
  assert.match(h.errors.value.forever, /Download failed/);
});

test('adding Retail routes a missing or wrong folder to Installation', async () => {
  const h = harness({fDone: true, wrongRetailPath: true});
  await h.start();
  await h.beginEdit();
  h.toggleProduct('retail');
  assert.equal(h.settingsSection.value, 1);
  await h.detectOne('retail');
  assert.equal(h.settingsSection.value, 1);
  assert.match(h.pathErrors.value.retail, /_retail_/);
  assert.equal(h.canSave.value, false);
  assert.ok(!h.calls.includes('catalog-retail'));
});

test('adding Retail routes a failed catalog to Market data and supports Retry', async () => {
  const h = harness({fDone: true, retailError: true});
  await h.start();
  await h.beginEdit();
  h.toggleProduct('retail');
  await h.detectOne('retail');
  assert.equal(h.settingsSection.value, 2);
  assert.match(h.errors.value.retail, /HTTP 400/);
  assert.equal(h.canSave.value, false);
  await h.loadCatalog('retail');
  assert.equal(h.calls.filter(call => call === 'catalog-retail').length, 2);
  await h.cancelEdit();
  assert.deepEqual(selectedKeys(h), ['forever']);
  assert.ok(!h.calls.some(call => call.startsWith('save')));
});

test('adding Retail with a damaged package preserves existing Forever settings', async () => {
  const h = harness({fDone: true, retailUpdateError: true});
  await h.start();
  const prior = copy(h.forever.value);
  await h.beginEdit();
  h.toggleProduct('retail');
  await h.detectOne('retail');
  await h.saveChanges();
  assert.equal(h.screen.value, 'dashboard');
  assert.match(h.errors.value.retail, /checksum failed/);
  assert.deepEqual(copy(h.forever.value), prior);
  assert.ok(!h.calls.some(call => call.startsWith('save-forever') || call === 'update-forever'));
});
