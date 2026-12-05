import { invoke } from '@tauri-apps/api/core';
import type {
  AppState,
  Catalog,
  DetectedRealm,
  Settings,
  UpdateReport,
} from './types';

export interface CompanionUpdate {
  version: string;
  downloadUrl: string;
}

export const backend = {
  getState: () => invoke<AppState>('get_app_state'),
  saveSettings: (settings: Settings) => invoke<AppState>('save_settings', { incoming: settings }),
  detectWowPaths: () => invoke<string[]>('detect_wow_paths'),
  normalizeWowPath: (path: string) => invoke<string>('normalize_wow_path', { path }),
  detectSavedRealms: () => invoke<DetectedRealm[]>('detect_saved_realms'),
  fetchCatalog: (region: string) => invoke<Catalog>('fetch_catalog', { region }),
  updateNow: () => invoke<UpdateReport>('update_now'),
  openDataFolder: () => invoke<void>('open_data_folder'),
  checkCompanionUpdate: () => invoke<CompanionUpdate | null>('check_companion_update'),
  openCompanionDownloads: () => invoke<void>('open_companion_downloads'),
};
