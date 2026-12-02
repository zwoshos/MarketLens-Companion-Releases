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
const compiled=compile(source+'\nexport {screen, step, selected, retail, forever, canContinue, errors, paths, toggleProduct, next, back, finish, initialize, beginEdit, cancelEdit, update, loadCatalog, openSettingsSection, saveChanges, canSave, notifications, language, startWindows, launchMinimized};');
assert.equal(compiled.diagnostics.length,0);
const copy=x=>JSON.parse(JSON.stringify(x));
const tick=()=>new Promise(r=>setImmediate(r));
function harness({rDone=false,fDone=false,retailError=false,foreverError=false}={}){
 let r={wowPath:rDone?'C:/WoW/_retail_':null,region:'eu',selectedRealms:[],includeCommodities:true,features:{current:true,history:true},autoUpdates:true,updateIntervalMinutes:60,startWithWindows:!rDone&&!fDone,notifications:false,launchMinimized:!rDone&&!fDone,language:'de',setupCompleted:rDone,installed:{},lastUpdateAt:null,lastSourceUpdateAt:null,lastError:null};
 let f={path:fDone?'C:/WoW/_forever_':null,region:'eu',markets:fDone?['eu:pve:alliance']:[],autoUpdates:!fDone,intervalMinutes:60,setupCompleted:fDone,lastUpdateAt:null,lastSourceAt:null,lastError:null,installedFingerprint:null};
 const calls=[];let mount;const state=()=>({settings:copy(r),updateRunning:false});
 const backend={getState:async()=>state(),detectWowPaths:async()=>{calls.push('detect-retail');return ['C:/WoW/_retail_'];},normalizeWowPath:async p=>p,fetchCatalog:async()=>{calls.push('catalog-retail');if(retailError)throw Error('HTTP 400');return {regions:{eu:{commodities:{available:true},connectedRealms:[]}}};},saveSettings:async x=>{calls.push(`save-retail:${x.setupCompleted}:${x.autoUpdates}`);r=copy(x);return state();},updateNow:async()=>{calls.push('update-retail');r.installed={test:{}};return {};}};
 const invoke=async(cmd,args)=>{switch(cmd){case 'get_forever_settings':return copy(f);case 'detect_forever_paths':calls.push('detect-forever');return ['C:/WoW/_forever_'];case 'normalize_forever_path':return args.path;case 'fetch_forever_catalog':calls.push('catalog-forever');return {markets:[{key:'eu:pve:alliance',available:true},{key:'eu:pve:horde',available:false}]};case 'save_forever_settings':calls.push(`save-forever:${args.incoming.setupCompleted}:${args.incoming.autoUpdates}`);f=copy(args.incoming);return copy(f);case 'update_forever':calls.push('update-forever');if(foreverError){f.lastError='Download failed';throw Error('Download failed');}f.installedFingerprint='ok';return copy(f);default:throw Error(cmd);}};
 const vue={ref:value=>({value}),computed:fn=>({get value(){return fn();}}),onMounted:fn=>mount=fn,onBeforeUnmount:()=>{}};
 const ctx={exports:{},require:id=>id==='vue'?vue:id==='./api'?{backend}:id==='./setup'?setupModule.exports:id==='@tauri-apps/api/core'?{invoke}:id==='@tauri-apps/api/event'?{listen:async()=>()=>{}}:{default:''},setInterval:()=>0,clearInterval:()=>{},console};
 vm.runInNewContext(compiled.outputText,ctx);
 return {...ctx.exports,calls,start:async()=>{await mount();await tick();}};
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
test('failed initial download is visible on dashboard and settings remain configured',async()=>{const h=harness({foreverError:true});await h.start();await selectForever(h);await h.finish();assert.equal(h.screen.value,'dashboard');assert.match(h.errors.value.forever,/Download failed/);assert.equal(h.forever.value.setupCompleted,true);assert.equal(h.forever.value.installedFingerprint,null);});
test('editing existing config can be cancelled without saving',async()=>{const h=harness({fDone:true});await h.start();await h.beginEdit();h.toggleProduct('retail');await h.cancelEdit();assert.equal(h.screen.value,'dashboard');assert.deepEqual(selectedKeys(h),['forever']);assert.ok(!h.calls.some(x=>x.startsWith('save')));});


test('settings is a separate screen, preferences can save without fetching or updating markets',async()=>{const h=harness({fDone:true,retailError:true});await h.start();await h.beginEdit();assert.equal(h.screen.value,'settings');await h.openSettingsSection(3);h.notifications.value=true;h.language.value='en';h.forever.value.intervalMinutes=120;assert.equal(h.canSave.value,true);await h.saveChanges();assert.equal(h.screen.value,'dashboard');assert.equal(h.retail.value.language,'en');assert.equal(h.retail.value.notifications,true);assert.equal(h.forever.value.intervalMinutes,120);assert.ok(!h.calls.some(x=>x.startsWith('catalog-')||x.startsWith('update-')));});
test('changing market selection requires catalog validation and updates only selected changed product',async()=>{const h=harness({fDone:true});await h.start();await h.beginEdit();h.forever.value.path='D:/WoW/_forever_';assert.equal(h.canSave.value,false);await h.openSettingsSection(2);assert.equal(h.canSave.value,true);await h.saveChanges();assert.ok(h.calls.includes('update-forever'));assert.ok(!h.calls.includes('update-retail'));});
test('adding Retail to settings does not allow save until installation and data are valid',async()=>{const h=harness({fDone:true});await h.start();await h.beginEdit();h.toggleProduct('retail');assert.equal(h.canSave.value,false);h.retail.value.wowPath='C:/WoW/_retail_';assert.equal(h.canSave.value,false);await h.openSettingsSection(2);assert.equal(h.canSave.value,true);await h.saveChanges();assert.ok(h.calls.includes('update-retail'));assert.ok(!h.calls.includes('update-forever'));});
test('Windows paths render as DOS or UNC without modifying canonical input',()=>{const f=setupModule.exports.displayPath;assert.equal(f(String.raw`\\?\C:\Program Files (x86)\World of Warcraft\_forever_`),String.raw`C:\Program Files (x86)\World of Warcraft\_forever_`);assert.equal(f(String.raw`\\?\UNC\server\share\_retail_`),String.raw`\\server\share\_retail_`);assert.equal(f(String.raw`\\?\Volume{GUID}\foo`),String.raw`\\?\Volume{GUID}\foo`);assert.equal(f('C:/WoW/_retail_'),'C:/WoW/_retail_');});
test('first setup shows the default updates and Windows startup preferences', async () => {
  const h = harness();
  await h.start();
  assert.equal(h.retail.value.autoUpdates, true);
  assert.equal(h.retail.value.updateIntervalMinutes, 60);
  assert.equal(h.forever.value.autoUpdates, true);
  assert.equal(h.forever.value.intervalMinutes, 60);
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
});

test('update success has no obsolete first-install restart instruction',async()=>{const h=harness();await h.start();await selectForever(h);await h.finish();const vue=fs.readFileSync(path.join(__dirname,'../src/App.vue'),'utf8');assert.ok(vue.includes('Marktdaten erfolgreich installiert.'));assert.doesNotMatch(vue,/Restart WoW|Starte WoW neu|WoW neu starten|first installation/);});
