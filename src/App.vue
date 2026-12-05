<script setup lang="ts">
import { computed, onMounted, onBeforeUnmount, ref } from 'vue';
import { open } from '@tauri-apps/plugin-dialog';
import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { backend, type CompanionUpdate } from './api';
import { configuredProducts, displayPath, initialScreen, marketSelectionKey, products, selectionValid, type Product } from './setup';
import type { Settings, Catalog, UpdateEvent, CatalogConnectedRealm } from './types';
import logo from './assets/marketlens.png';
import { version } from '../package.json';

interface ForeverSettings {
  path: string | null; region: string; markets: string[]; autoUpdates: boolean;
  intervalMinutes: number; setupCompleted: boolean; lastUpdateAt: number | null;
  lastSourceAt: number | null; lastError: string | null; installedFingerprint: string | null;
}
interface Market { key: string; available: boolean; dataset?: {sourceUpdatedAt: number} | null }
const retail = ref<Settings | null>(null);
const forever = ref<ForeverSettings | null>(null);
const language = ref<'de' | 'en'>(typeof navigator !== 'undefined' && /^de(?:-|$)/i.test(navigator.language) ? 'de' : 'en');
const languages = ['de','en'] as const;
const tr = (de: string, en: string) => language.value === 'de' ? de : en;
const screen = ref<'loading' | 'setup' | 'settings' | 'dashboard' | 'error'>('loading');
const step = ref(0);
const selected = ref<Product[]>([]);
const busy = ref(false);
const detecting = ref(false);
const externalBusy = ref(false);
const progress = ref('');
const fatal = ref('');
const errors = ref<Record<Product, string>>({retail:'',forever:''});
const pathErrors = ref<Record<Product, string>>({retail:'',forever:''});
const realmNotice = ref('');
const updateNotice = ref('');
const companionUpdate = ref<CompanionUpdate | null>(null);
const catalog = ref<Catalog | null>(null);
const markets = ref<Market[]>([]);
const catalogLoading = ref<Record<Product, boolean>>({retail:false,forever:false});
const search = ref('');
const settingsSection = ref(0);
const settingsOriginal = ref<Partial<Record<Product,string>>>({});
const section = computed(() => screen.value==='settings' ? settingsSection.value : step.value);
const settingsTabs = computed(() => [
  tr('Spielversionen', 'Game versions'),
  tr('Installation', 'Installation'),
  tr('Marktdaten', 'Market data'),
  tr('Anwendung & Updates', 'Application & updates'),
  tr('Sicherheit & Diagnose', 'Security & diagnostics'),
]);
const startWindows = ref(false);
const launchMinimized = ref(false);
const notifications = ref(false);
let epoch = 0;
let listeners: UnlistenFn[] = [];
let timer: ReturnType<typeof setInterval> | undefined;
let companionCheckTimer: ReturnType<typeof setInterval> | undefined;
let updateNoticeTimer: ReturnType<typeof setTimeout> | undefined;
let mounted = true;
const configured = computed(() => configuredProducts(!!retail.value?.setupCompleted, !!forever.value?.setupCompleted));
const steps = computed(() => [tr('Spielversionen','Game versions'),tr('Installation','Installation'),tr('Marktdaten','Market data'),tr('Aktualisierungen','Updates')]);
const name = (p:Product) => p === 'retail' ? 'Retail' : 'Forever';
const paths = computed(() => ({retail:retail.value?.wowPath ?? null, forever:forever.value?.path ?? null}));
const regionData = computed(() => catalog.value?.regions[retail.value?.region ?? 'eu']);
const availableRealms = computed(() => regionData.value?.connectedRealms.filter(r=>r.available) ?? []);
const realmName = (r:CatalogConnectedRealm) => r.realms.map(x=>x.name).join(', ') || r.name || `CR ${r.id}`;
const realmNameById = (id:number) => {const r=availableRealms.value.find(r=>r.id===id);return r?realmName(r):`CR ${id}`;};
const realmResults = computed(() => availableRealms.value.filter(r=>realmName(r).toLocaleLowerCase().includes(search.value.trim().toLocaleLowerCase())).slice(0,60));
const ready = computed(() => ({
  retail: !!retail.value && !!regionData.value && !catalogLoading.value.retail && !errors.value.retail &&
    (retail.value.includeCommodities || retail.value.selectedRealms.length > 0) &&
    (!retail.value.includeCommodities || !!regionData.value.commodities?.available) &&
    retail.value.selectedRealms.every(id=>availableRealms.value.some(r=>r.id===id)),
  forever: !!forever.value && !catalogLoading.value.forever && !errors.value.forever && forever.value.markets.length>0 && forever.value.markets.every(key=>markets.value.some(m=>m.key===key && m.available)),
}));
function dataSelection(p:Product):string {
  if(p==='retail' && retail.value){const r=retail.value;return marketSelectionKey(p,r.wowPath,r.region,r.selectedRealms,[r.includeCommodities]);}
  if(p==='forever' && forever.value){const f=forever.value;return marketSelectionKey(p,f.path,f.region,f.markets);}
  return '';
}
const changedProducts = computed(() => selected.value.filter(p=>settingsOriginal.value[p]!==dataSelection(p)));
const canSave = computed(() => !busy.value && !detecting.value && !externalBusy.value && selected.value.length>0 && selected.value.every(p=>!!paths.value[p] && !pathErrors.value[p]) && changedProducts.value.every(p=>ready.value[p]));
const canContinue = computed(() => !busy.value && !detecting.value && !externalBusy.value && selectionValid(selected.value,paths.value,step.value,ready.value));
const fmt = (ts:number|null|undefined) => ts ? new Date(ts*1000).toLocaleString(language.value==='de'?'de-DE':'en-GB',{dateStyle:'short',timeStyle:'short'}) : '—';
const marketLabel = (key:string) => {const [,rule,house]=key.split(':');return `${({pve:'Normal',pvp:'PvP',rp:'RP',rppvp:'RP-PvP'} as Record<string,string>)[rule]??rule} · ${({alliance:tr('Allianz','Alliance'),horde:'Horde',blackwater:'Blackwater'} as Record<string,string>)[house]??house}`;};
function clearUpdateNotice() {
  clearTimeout(updateNoticeTimer);
  updateNoticeTimer = undefined;
  updateNotice.value = '';
}

function showUpdateNotice(updated: Product[]) {
  if (!mounted || !updated.length) return;
  if (updated.length === 1) {
    const product = name(updated[0]);
    updateNotice.value = tr(`Marktdaten für ${product} erfolgreich installiert.`, `Market data for ${product} successfully installed.`);
  } else {
    updateNotice.value = tr('Marktdaten erfolgreich installiert.', 'Market data successfully installed.');
  }
  updateNoticeTimer = setTimeout(clearUpdateNotice, 5000);
}

function resetMessages(){pathErrors.value={retail:'',forever:''};errors.value={retail:'',forever:''};realmNotice.value='';clearUpdateNotice();fatal.value='';}
function applyState(r:Settings,f:ForeverSettings){retail.value=r;forever.value=f;language.value=r.language;startWindows.value=r.startWithWindows;launchMinimized.value=r.launchMinimized;notifications.value=r.notifications;}
async function refresh(){if(busy.value||screen.value==='loading'||screen.value==='error')return;try{const [r,f]=await Promise.all([backend.getState(),invoke<ForeverSettings>('get_forever_settings')]);if(!busy.value&&mounted){externalBusy.value=r.updateRunning;if(screen.value==='dashboard'){retail.value=r.settings;forever.value=f;}}}catch(e){fatal.value=String(e);}}
async function initialize(){screen.value='loading';fatal.value='';try{const [r,f]=await Promise.all([backend.getState(),invoke<ForeverSettings>('get_forever_settings')]);applyState(r.settings,f);externalBusy.value=r.updateRunning;selected.value=[...configured.value];screen.value=initialScreen(r.settings.setupCompleted,f.setupCompleted);step.value=0;}catch(e){fatal.value=String(e);screen.value='error';}}
const newRetailSetup = () => screen.value === 'settings' && selected.value.includes('retail') && !retail.value?.setupCompleted;
function toggleProduct(p: Product) {
  const enabling = !selected.value.includes(p);
  selected.value = products.filter(x => x === p ? enabling : selected.value.includes(x));
  if (p === 'retail' && enabling && newRetailSetup()) {
    if (!paths.value.retail) {
      settingsSection.value = 1;
      pathErrors.value.retail = tr('Wähle zuerst den Retail-Spielordner.', 'Choose the Retail game folder first.');
    } else {
      void prepareRetailMarkets();
    }
  }
}

async function validatePath(p: Product, path: string) {
  const normalized = p === 'retail' ? await backend.normalizeWowPath(path) : await invoke<string>('normalize_forever_path', {path});
  if (p === 'retail' && retail.value) retail.value.wowPath = normalized;
  if (p === 'forever' && forever.value) forever.value.path = normalized;
}

async function prepareRetailMarkets() {
  const path = paths.value.retail;
  if (!newRetailSetup() || !path) return;
  const request = epoch;
  detecting.value = true;
  try {
    await validatePath('retail', path);
    if (request !== epoch || !newRetailSetup()) return;
    pathErrors.value.retail = '';
    settingsSection.value = 2;
    detecting.value = false;
    await loadCatalog('retail');
  } catch (error) {
    if (request === epoch && newRetailSetup()) {
      settingsSection.value = 1;
      pathErrors.value.retail = String(error);
    }
  } finally {
    if (request === epoch) detecting.value = false;
  }
}

async function choose(p: Product) {
  pathErrors.value[p] = '';
  detecting.value = true;
  try {
    const path = await open({directory:true,multiple:false,title:`World of Warcraft ${name(p)}`,defaultPath:paths.value[p]?displayPath(paths.value[p]!):undefined});
    if (typeof path === 'string') {
      await validatePath(p, path);
      if (p === 'retail' && newRetailSetup()) await prepareRetailMarkets();
    }
  } catch (error) {
    pathErrors.value[p] = String(error);
  } finally {
    detecting.value = false;
  }
}

async function detect(p: Product, silent = false) {
  pathErrors.value[p] = '';
  try {
    const found = p === 'retail' ? await backend.detectWowPaths() : await invoke<string[]>('detect_forever_paths');
    if (found.length) await validatePath(p, found[0]);
    else if (!silent) pathErrors.value[p] = tr('Keine Installation gefunden. Bitte wähle den Ordner manuell.', 'No installation found. Choose the folder manually.');
  } catch (error) {
    if (!silent) pathErrors.value[p] = String(error);
  }
}

async function detectOne(p: Product) {
  detecting.value = true;
  try {
    await detect(p);
    if (p === 'retail' && !pathErrors.value.retail && newRetailSetup()) await prepareRetailMarkets();
  } finally {
    detecting.value = false;
  }
}

async function loadCatalog(p: Product) {
  if (!selected.value.includes(p) || !retail.value || !forever.value) return;
  const request = epoch;
  const region = p === 'retail' ? retail.value.region : forever.value.region;
  catalogLoading.value[p] = true;
  errors.value[p] = '';
  if (p === 'retail') catalog.value = null;
  try {
    if (p === 'retail') {
      const result = await backend.fetchCatalog(region);
      if (request === epoch && retail.value.region === region) catalog.value = result;
    } else {
      const result = await invoke<{markets:Market[]}>('fetch_forever_catalog', {region});
      if (request === epoch && forever.value.region === region) markets.value = result.markets;
    }
  } catch (error) {
    if (request === epoch) errors.value[p] = String(error);
  } finally {
    if (request === epoch) catalogLoading.value[p] = false;
  }
}
async function loadSelected(){epoch++;catalog.value=null;markets.value=[];catalogLoading.value={retail:false,forever:false};await Promise.all(selected.value.map(loadCatalog));}
async function changeRegion(p:Product){if(p==='retail'&&retail.value){retail.value.selectedRealms=[];catalog.value=null;search.value='';}else if(forever.value){forever.value.markets=[];markets.value=[];}await loadCatalog(p);}
async function detectRealms(){if(!retail.value?.wowPath)return;try{const found=await invoke<{id:number|null;name:string}[]>('detect_saved_realms',{wowPath:retail.value.wowPath});const ids=availableRealms.value.filter(r=>r.realms.some(x=>found.some(f=>f.id===x.id||f.name.toLowerCase()===x.name.toLowerCase()))).map(r=>r.id);retail.value.selectedRealms=[...new Set([...retail.value.selectedRealms,...ids])];realmNotice.value=ids.length?tr(`${ids.length} Realm(s) erkannt.`,`${ids.length} realm(s) detected.`):tr('Keine passenden Realms erkannt.','No matching realms detected.');}catch(e){realmNotice.value=String(e);}}
async function next(){if(!canContinue.value)return;step.value++;if(step.value===1){detecting.value=true;try{for(const p of selected.value){const path=paths.value[p];if(path){try{await validatePath(p,path);}catch(e){if(p==='retail'&&retail.value)retail.value.wowPath=null;if(p==='forever'&&forever.value)forever.value.path=null;pathErrors.value[p]=String(e);}}else await detect(p,true);}}finally{detecting.value=false;}}if(step.value===2)await loadSelected();}
function back(){if(step.value>0){epoch++;catalogLoading.value={retail:false,forever:false};step.value--;resetMessages();}}
async function beginEdit(){
  if(busy.value||externalBusy.value)return;
  await initialize();if(screen.value==='error')return;
  epoch++;catalog.value=null;markets.value=[];catalogLoading.value={retail:false,forever:false};
  settingsOriginal.value={};for(const p of configured.value)settingsOriginal.value[p]=dataSelection(p);
  screen.value='settings';settingsSection.value=0;resetMessages();
}
async function openSettingsSection(index:number){
  if(busy.value||detecting.value||externalBusy.value)return;
  settingsSection.value=index;
  if(index===2)await loadSelected();
}
async function saveChanges(){
  if(!canSave.value||!retail.value||!forever.value)return;
  await persistConfiguration([...changedProducts.value]);
}
async function cancelEdit(){if(busy.value)return;epoch++;catalogLoading.value={retail:false,forever:false};resetMessages();await initialize();}
async function updateProducts(products: Product[]): Promise<Product[]> {
  const updated: Product[] = [];
  for (const product of products) {
    progress.value = tr(`${name(product)}: Daten werden geprüft und installiert…`, `${name(product)}: Verifying and installing data…`);
    errors.value[product] = '';
    try {
      if (product === 'retail') {
        await backend.updateNow();
        retail.value = (await backend.getState()).settings;
      } else {
        forever.value = await invoke<ForeverSettings>('update_forever');
      }
      updated.push(product);
    } catch (error) {
      errors.value[product] = String(error);
    }
  }
  return updated;
}
async function finish(){if(!canContinue.value)return;await persistConfiguration([...selected.value]);}
function foreverPreferences(value: ForeverSettings) {
  return JSON.stringify([marketSelectionKey('forever', value.path, value.region, value.markets),
    value.setupCompleted, value.autoUpdates, value.intervalMinutes]);
}

async function persistConfiguration(toUpdate: Product[]) {
  if (!retail.value || !forever.value) return;
  busy.value = true;
  fatal.value = '';
  clearUpdateNotice();
  try {
    progress.value = tr('Einstellungen werden gespeichert…', 'Saving settings…');
    const r = JSON.parse(JSON.stringify(retail.value)) as Settings;
    const f = JSON.parse(JSON.stringify(forever.value)) as ForeverSettings;
    const previousForever = await invoke<ForeverSettings>('get_forever_settings');
    r.setupCompleted = selected.value.includes('retail');
    f.setupCompleted = selected.value.includes('forever');
    r.language = language.value;
    r.startWithWindows = startWindows.value;
    r.launchMinimized = launchMinimized.value;
    r.notifications = notifications.value;
    if (!r.setupCompleted) r.autoUpdates = false;
    if (!f.setupCompleted) f.autoUpdates = false;

    const retailUpdate = toUpdate.includes('retail');
    const foreverUpdate = toUpdate.includes('forever');
    retail.value = (await backend.saveSettings({...r, autoUpdates: retailUpdate ? false : r.autoUpdates})).settings;
    if (foreverUpdate || foreverPreferences(f) !== foreverPreferences(previousForever)) {
      forever.value = await invoke<ForeverSettings>('save_forever_settings', {
        incoming: {...f, autoUpdates: foreverUpdate ? false : f.autoUpdates},
      });
    }
    const updated = await updateProducts(toUpdate);
    if (retailUpdate && r.autoUpdates) {
      retail.value = (await backend.saveSettings({...retail.value!, autoUpdates: true})).settings;
    }
    if (foreverUpdate && f.autoUpdates) {
      forever.value = await invoke<ForeverSettings>('save_forever_settings', {incoming: {...forever.value!, autoUpdates: true}});
    }
    screen.value = 'dashboard';
    showUpdateNotice(updated);
  } catch (error) {
    fatal.value = String(error);
  } finally {
    busy.value = false;
    progress.value = '';
  }
}
async function update(product?: Product) {
  if (busy.value || externalBusy.value) return;
  busy.value = true;
  clearUpdateNotice();
  try {
    showUpdateNotice(await updateProducts(product ? [product] : configured.value));
  } finally {
    busy.value = false;
    progress.value = '';
    await refresh();
  }
}
async function persistLanguage(){if(screen.value!=='dashboard'||!retail.value||busy.value||externalBusy.value)return;busy.value=true;try{retail.value=(await backend.saveSettings({...retail.value,language:language.value})).settings;}catch(e){fatal.value=String(e);}finally{busy.value=false;}}
async function openFolder(p:Product){try{if(p==='retail')await backend.openDataFolder();else await invoke('open_forever_data_folder');}catch(e){fatal.value=String(e);}}
async function openProjectWebsite() {
  try {
    await invoke('open_project_website');
  } catch (error) {
    fatal.value = String(error);
  }
}
async function checkCompanionUpdate() {
  try {
    const update = await backend.checkCompanionUpdate();
    if (mounted) companionUpdate.value = update;
  } catch {
    // Keep the last confirmed release when the public endpoint is unavailable.
  }
}
async function openCompanionDownloads() {
  try {
    await backend.openCompanionDownloads();
  } catch (error) {
    fatal.value = String(error);
  }
}
const source = (p:Product) => p==='retail'?retail.value?.lastSourceUpdateAt:forever.value?.lastSourceAt;
const retailSources = computed(() => Object.entries(retail.value?.installed ?? {}).sort(([a], [b]) => a.localeCompare(b))
  .flatMap(([market, dataset]) => {
    const [region, kind, realmId] = market.split(':');
    if (kind === 'commodities') {
      const area = region.toUpperCase();
      return [{ market, label: tr(`${area}-Waren (regionsweit)`, `${area} commodities (region-wide)`), timestamp: dataset.sourceUpdatedAt }];
    }
    if (kind !== 'cr' || !realmId) return [];
    const names = dataset.realmNames?.join(', ');
    const kindLabel = tr('Realmverbund', 'Connected realm');
    return [{ market, label: names ? `${kindLabel} · ${names}` : `${kindLabel} ${realmId}`, timestamp: dataset.sourceUpdatedAt }];
  }));
const last = (p:Product) => p==='retail'?retail.value?.lastUpdateAt:forever.value?.lastUpdateAt;
const installed = (p:Product) => p==='retail'?!!Object.keys(retail.value?.installed??{}).length:!!forever.value?.installedFingerprint;
const lastError = (p:Product) => errors.value[p]||(p==='retail'?retail.value?.lastError:forever.value?.lastError);
const auto = (p:Product) => p==='retail'?retail.value?.autoUpdates:forever.value?.autoUpdates;
const interval = (p:Product) => p==='retail'?retail.value?.updateIntervalMinutes:forever.value?.intervalMinutes;
onMounted(async () => {
  void checkCompanionUpdate();
  companionCheckTimer = setInterval(() => void checkCompanionUpdate(), 6 * 60 * 60 * 1000);
  await initialize();
  try {
    listeners.push(await listen<UpdateEvent>('marketlens:update', event => {
      if (['dashboard', 'settings'].includes(screen.value)) {
        externalBusy.value = !['done', 'error'].includes(event.payload.phase);
        if (!busy.value && !externalBusy.value) void refresh();
      }
    }));
    listeners.push(await listen('marketlens:settings-changed', () => void refresh()));
  } catch (error) {
    fatal.value = String(error);
  }
  timer = setInterval(() => void refresh(), 5000);
});
onBeforeUnmount(() => {
  mounted = false;
  epoch++;
  clearUpdateNotice();
  listeners.forEach(fn => fn());
  clearInterval(timer);
  clearInterval(companionCheckTimer);
});
</script>

<template>
  <main class="shell" @copy.prevent>
    <header class="app-header">
      <div class="brand">
        <img :src="logo" alt="" draggable="false"/>
        <div>
          <h1>MarketLens <span>Companion</span></h1>
          <p>{{tr('Auktionshausdaten für World of Warcraft','Auction house data for World of Warcraft')}}</p>
        </div>
      </div>
      <div class="header-actions">
        <button v-if="screen==='dashboard'" class="settings-button" :disabled="busy||externalBusy" @click="beginEdit">
          {{tr('Einstellungen', 'Settings')}}
        </button>
        <div class="languages" aria-label="Language">
          <button v-for="l in languages" :key="l" :class="{active:language===l}" :disabled="busy||externalBusy" @click="language=l;persistLanguage()">{{l.toUpperCase()}}</button>
        </div>
      </div>
    </header>
    <div v-if="companionUpdate" class="notice companion-update" role="status">
      <p>{{tr(`Dein Companion ist veraltet. Bitte aktualisiere ihn auf Version ${companionUpdate.version}.`, `Your Companion is out of date. Update to version ${companionUpdate.version}.`)}}</p>
      <a :href="companionUpdate.downloadUrl" draggable="false" @click.prevent="openCompanionDownloads">{{tr('Downloads öffnen', 'Open downloads')}}</a>
    </div>
    <div v-if="fatal" role="alert" class="notice error">{{fatal}}</div>
    <section v-if="screen==='loading'" class="empty"><span class="spinner"/>{{tr('Einstellungen werden geladen…','Loading settings…')}}</section>
    <section v-else-if="screen==='error'" class="empty"><button class="primary" @click="initialize">{{tr('Erneut versuchen','Try again')}}</button></section>
    <template v-else-if="(screen==='setup'||screen==='settings') && retail && forever">
      <div v-if="screen==='settings'" class="dashboard-heading"><div><h2>{{tr('Einstellungen','Settings')}}</h2><p class="intro">{{tr('Verwalte Spielversionen, Marktdaten und die Anwendung.','Manage game versions, market data and the application.')}}</p></div><button :disabled="busy||detecting" @click="cancelEdit">{{tr('Zur Übersicht','Back to overview')}}</button></div>
      <div :class="screen==='setup'?'wizard':'settings-panel'">
      <aside v-if="screen==='setup'" class="wizard-side"><p class="eyebrow">{{tr('Erste Einrichtung','First setup')}}</p><h2>{{tr('Einrichtung','Setup')}}</h2><ol><li v-for="(label,i) in steps" :key="i" :class="{current:step===i,done:step>i}" :aria-current="step===i?'step':undefined"><span>{{step>i?'✓':i+1}}</span>{{label}}</li></ol><p class="side-note">{{tr('MarketLens lädt geprüfte Marktdaten in ein separates Daten-Addon.','MarketLens installs verified market data in a separate data addon.')}}</p></aside>
      <nav v-else class="settings-nav" :aria-label="tr('Einstellungen','Settings')"><button v-for="(label,i) in settingsTabs" :key="i" :class="{active:settingsSection===i}" :aria-current="settingsSection===i?'page':undefined" :disabled="busy||detecting||externalBusy" @click="openSettingsSection(i)">{{label}}</button></nav>
      <section :class="screen==='setup'?'wizard-body':'settings-body'" :inert="busy"><div v-if="screen==='setup'" class="step-caption">{{tr('Schritt','Step')}} {{step+1}} / {{steps.length}}</div>
        <template v-if="section===0"><h2>{{tr('Spielversionen auswählen','Choose game versions')}}</h2><p class="intro">{{tr('Für welche WoW-Versionen möchtest du Marktdaten erhalten? Eine oder beide Versionen sind möglich.','Which WoW versions should receive market data? Select one or both.')}}</p><div class="version-options"><label v-for="p in products" :key="p" class="version-option" :class="{selected:selected.includes(p)}"><input type="checkbox" :checked="selected.includes(p)" @change="toggleProduct(p)"/><div><strong>{{name(p)}}</strong><small>{{p==='retail'?tr('Regionsweite Waren und Connected Realms','Regional commodities and connected realms'):tr('Rulesets, Fraktionen und Blackwater','Rulesets, factions and Blackwater')}}</small></div></label></div><p class="hint">{{tr('Du kannst deine Auswahl später jederzeit ändern.','You can change your selection at any time.')}}</p></template>
        <template v-else-if="section===1"><h2>{{tr('Installationsordner','Installation folders')}}</h2><p class="intro">{{tr('Wähle die jeweiligen Live-Spielordner. Retail und Forever bleiben getrennt.','Choose the corresponding live game folders. Retail and Forever remain separate.')}}</p><section v-for="p in selected" :key="p" class="group"><div class="group-heading"><h3>{{name(p)}}</h3><span :class="paths[p]?'valid':'muted'">{{paths[p]?tr('Erkannt','Detected'):tr('Nicht ausgewählt','Not selected')}}</span></div><div class="path">{{paths[p]?displayPath(paths[p]!):(p==='retail'?'…/_retail_/':'…/_forever_/')}}</div><div class="actions"><button :disabled="detecting" @click="detectOne(p)">{{tr('Automatisch erkennen','Auto detect')}}</button><button :disabled="detecting" @click="choose(p)">{{tr('Ordner auswählen','Choose folder')}}</button></div><p v-if="pathErrors[p]" class="inline-error" role="alert">{{pathErrors[p]}}</p></section></template>
        <template v-else-if="section===2"><h2>{{tr('Marktdaten auswählen','Choose market data')}}</h2><p class="intro">{{tr('Lege fest, welche Märkte aktualisiert werden sollen.','Select the markets to keep up to date.')}}</p><section v-if="selected.includes('retail')" class="group"><div class="group-heading"><h3>Retail</h3><button :disabled="catalogLoading.retail" @click="loadCatalog('retail')">{{tr('Katalog aktualisieren','Refresh catalog')}}</button></div><label class="setting"><span>{{tr('Region','Region')}}</span><select v-model="retail.region" :disabled="catalogLoading.retail" @change="changeRegion('retail')"><option v-if="retail.region!=='eu' && retail.region!=='us'" :value="retail.region" disabled>{{retail.region.toUpperCase()}}</option><option value="eu">{{tr('Europa','Europe')}}</option><option value="us">{{tr('Amerika','Americas')}}</option></select></label><p v-if="catalogLoading.retail" class="muted">{{tr('Katalog wird geladen…','Loading catalog…')}}</p><p v-if="errors.retail" class="inline-error" role="alert">{{errors.retail}}</p><template v-if="regionData"><label class="setting"><span>{{tr('Regionsweite Waren','Regional commodities')}}</span><input v-model="retail.includeCommodities" type="checkbox" :disabled="!regionData.commodities?.available&&!retail.includeCommodities"/></label><div class="setting"><span>{{tr('Connected Realms','Connected realms')}}</span><button @click="detectRealms">{{tr('Realms erkennen','Detect realms')}}</button></div><p v-if="realmNotice" class="hint">{{realmNotice}}</p><input v-model="search" class="search" :placeholder="tr('Realm suchen…','Find realm…')"/><div class="chips"><button v-for="id in retail.selectedRealms" :key="id" @click="retail.selectedRealms=retail.selectedRealms.filter(x=>x!==id)">{{realmNameById(id)}} ×</button></div><div class="realm-list"><label v-for="r in realmResults" :key="r.id" class="setting"><span>{{realmName(r)}}</span><input v-model="retail.selectedRealms" :value="r.id" type="checkbox"/></label><p v-if="!realmResults.length" class="hint">{{tr('Keine verfügbaren Realms.','No available realms.')}}</p></div><p class="hint">{{tr('Jeder Markt enthält aktuelle Preise und Historie.','Each market includes current prices and history.')}}</p></template></section>
          <section v-if="selected.includes('forever')" class="group"><div class="group-heading"><h3>Forever</h3><button :disabled="catalogLoading.forever" @click="loadCatalog('forever')">{{tr('Katalog aktualisieren','Refresh catalog')}}</button></div><label class="setting"><span>{{tr('Region','Region')}}</span><select v-model="forever.region" :disabled="catalogLoading.forever" @change="changeRegion('forever')"><option value="eu">{{tr('Europa','Europe')}}</option><option value="us">{{tr('Amerika','Americas')}}</option></select></label><p v-if="catalogLoading.forever" class="muted">{{tr('Katalog wird geladen…','Loading catalog…')}}</p><p v-if="errors.forever" role="alert" class="inline-error">{{errors.forever}}</p><div class="market-grid"><label v-for="m in markets" :key="m.key" class="market-option" :class="{unavailable:!m.available}"><input v-model="forever.markets" :value="m.key" type="checkbox" :disabled="!m.available&&!forever.markets.includes(m.key)"/><span><strong>{{marketLabel(m.key)}}</strong><small>{{m.available?fmt(m.dataset?.sourceUpdatedAt):tr('Nicht verfügbar','Unavailable')}}</small></span></label></div></section><p v-if="!selected.every(p=>ready[p])" class="hint">{{tr('Wähle für jede Spielversion mindestens einen verfügbaren Datenbestand.','Select at least one available dataset for each game version.')}}</p></template>
        <template v-else-if="section===3"><h2>{{tr('Aktualisierungen','Updates')}}</h2><p class="intro">{{screen==='setup'?tr('Lege fest, wann neue Marktdaten heruntergeladen werden sollen. Beim Abschluss werden die ausgewählten Daten erstmals installiert.','Choose when market data should be downloaded. Finishing setup installs the selected data.'):tr('Verwalte automatische Updates und das Startverhalten.','Manage automatic updates and startup behavior.')}}</p><section v-for="p in selected" :key="p" class="group"><h3>{{name(p)}}</h3><template v-if="p==='retail'"><label class="setting"><span>{{tr('Automatische Updates','Automatic updates')}}</span><input v-model="retail.autoUpdates" type="checkbox"/></label><label class="setting"><span>{{tr('Intervall','Interval')}}</span><select v-model.number="retail.updateIntervalMinutes" :disabled="!retail.autoUpdates"><option v-for="n in [5,15,30,60,120,240,1440]" :key="n" :value="n">{{n}} min</option></select></label></template><template v-else><label class="setting"><span>{{tr('Automatische Updates','Automatic updates')}}</span><input v-model="forever.autoUpdates" type="checkbox"/></label><label class="setting"><span>{{tr('Intervall','Interval')}}</span><select v-model.number="forever.intervalMinutes" :disabled="!forever.autoUpdates"><option v-for="n in [5,15,30,60,120,240,1440]" :key="n" :value="n">{{n}} min</option></select></label></template></section><section class="group"><h3>{{tr('Anwendung','Application')}}</h3><label class="setting"><span>{{tr('Mit Windows starten','Start with Windows')}}</span><input v-model="startWindows" type="checkbox"/></label><label class="setting"><span>{{tr('Minimiert starten','Start minimized')}}</span><input v-model="launchMinimized" type="checkbox" :disabled="!startWindows"/></label><label class="setting"><span>{{tr('Update-Benachrichtigungen','Update notifications')}}</span><input v-model="notifications" type="checkbox"/></label></section><label v-if="screen==='settings'" class="setting language-setting"><span>{{tr('Programmsprache','Application language')}}</span><select v-model="language"><option value="de">Deutsch</option><option value="en">English</option></select></label></template>
        <template v-else-if="screen==='settings' && section===4">
          <h2>{{tr('Sicherheit & Diagnose', 'Security & diagnostics')}}</h2>
          <div class="group diagnostics">
            <p>{{tr('Signierte Manifeste (Ed25519) · SHA-256-Datenprüfung', 'Signed manifests (Ed25519) · SHA-256 data verification')}}</p>
            <p>{{tr('Daten werden nur in MarketLens_Data installiert.', 'Data is installed only in MarketLens_Data.')}}</p>
          </div>
        </template>
      </section><footer v-if="screen==='setup'" class="wizard-footer"><span class="spacer"/><button :disabled="step===0||busy||detecting" @click="back">{{tr('Zurück','Back')}}</button><button class="primary" :disabled="!canContinue" @click="step===3?finish():next()">{{step===3?tr('Einrichtung abschließen','Finish setup'):tr('Weiter','Continue')}} <span aria-hidden="true">›</span></button></footer>
      <footer v-else class="settings-footer"><p v-if="!canSave&&!busy&&!externalBusy" class="hint">{{tr('Wähle mindestens eine Spielversion mit Installationsordner und gültigen Marktdaten.','Select at least one game version with an installation folder and valid market data.')}}</p><span class="spacer"/><button :disabled="busy||detecting" @click="cancelEdit">{{tr('Abbrechen','Cancel')}}</button><button class="primary" :disabled="!canSave" @click="saveChanges">{{tr('Speichern','Save')}}</button></footer></div>
    </template>
    <template v-else-if="screen==='dashboard'">
      <div>
        <div role="status">
          <Transition name="update-notice">
            <div v-if="updateNotice" class="update-notice">
              <div class="update-notice-body">
                <p class="notice success">{{updateNotice}}</p>
              </div>
            </div>
          </Transition>
        </div>
        <div class="dashboard-heading"><div><h2>{{tr('Übersicht','Overview')}}</h2><p class="intro">{{tr('Deine installierten Marktdaten.','Your installed market data.')}}</p></div><div class="actions"><button class="primary" :disabled="busy||externalBusy" @click="update()">{{tr('Alle aktualisieren','Update all')}}</button></div></div>
      </div>
      <section v-for="p in configured" :key="p" class="product-card"><div class="group-heading"><h3>{{name(p)}}</h3><span class="status" :class="lastError(p)?'bad':installed(p)?'valid':'muted'"><i/>{{lastError(p)?tr('Update fehlgeschlagen','Update failed'):installed(p)?tr('Installiert','Installed'):tr('Noch nicht installiert','Not installed yet')}}</span></div><div class="metrics">
        <div v-if="p==='retail' && retailSources.length">
          <small>{{tr('Datenstand je Markt','Source timestamp by market')}}</small>
          <dl class="market-sources">
            <div v-for="entry in retailSources" :key="entry.market">
              <dt :title="entry.label">{{entry.label}}</dt>
              <dd><strong>{{fmt(entry.timestamp)}}</strong></dd>
            </div>
          </dl>
        </div>
        <div v-else><small>{{tr('Datenstand','Source timestamp')}}</small><strong>{{fmt(source(p))}}</strong></div>
        <div><small>{{tr('Letzte Aktualisierung','Last update')}}</small><strong>{{fmt(last(p))}}</strong></div><div><small>{{tr('Automatische Updates','Automatic updates')}}</small><strong>{{auto(p)?`${interval(p)} min`:tr('Aus','Off')}}</strong></div></div><div class="product-detail"><small>{{tr('Installation','Installation')}}</small><span>{{paths[p]?displayPath(paths[p]!):'—'}}</span><small>{{tr('Marktdaten','Market data')}}</small><span>{{p==='forever'?forever?.markets.map(marketLabel).join(' · '):`${retail?.region.toUpperCase()} · ${retail?.includeCommodities?tr('Waren','Commodities')+' · ':''}${retail?.selectedRealms.length??0} Connected Realms`}}</span></div><p v-if="lastError(p)" role="alert" class="notice error">{{lastError(p)}}</p><div class="actions"><button :disabled="busy||externalBusy" @click="update(p)">{{tr('Jetzt aktualisieren','Update now')}}</button><button :disabled="busy||externalBusy" @click="openFolder(p)">{{tr('Datenordner öffnen','Open data folder')}}</button></div></section></template>
    <div v-if="busy||externalBusy" class="progress" role="status"><span class="spinner"/>{{progress||tr('Aktualisierung läuft…','Updating…')}}</div>
    <footer class="app-footer">
      <span>MarketLens Companion by <a href="https://wow-codex.de/" draggable="false" @click.prevent="openProjectWebsite">WoW Codex</a></span>
      <span>{{version}}</span>
    </footer>
  </main>
</template>
