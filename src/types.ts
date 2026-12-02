export type FeatureSettings = {
  current: boolean;
  history: boolean;
};

export type InstalledDataset = {
  id: string;
  version: number;
  feature: string;
  remoteSha256: string;
  localFile: string;
  sourceUpdatedAt: number;
  itemCount: number;
};

export type Settings = {
  wowPath: string | null;
  region: string;
  selectedRealms: number[];
  includeCommodities: boolean;
  features: FeatureSettings;
  autoUpdates: boolean;
  updateIntervalMinutes: number;
  startWithWindows: boolean;
  notifications: boolean;
  launchMinimized: boolean;
  language: 'de' | 'en';
  setupCompleted: boolean;
  installed: Record<string, InstalledDataset>;
  lastUpdateAt: number | null;
  lastSourceUpdateAt: number | null;
  lastError: string | null;
};

export type DatasetDescriptor = {
  id: string;
  feature: 'current' | 'history';
  schema: number;
  version: number;
  generatedAt: number;
  sourceUpdatedAt: number;
  itemCount: number;
  size: number;
  sha256: string;
  format: 'lua' | string;
  compression: 'gzip' | string;
  url: string;
};

export type CatalogRealm = {
  id: number;
  name: string;
  slug: string | null;
  locale: string | null;
};

export type CatalogConnectedRealm = {
  id: number;
  name: string | null;
  realms: CatalogRealm[];
  available: boolean;
  datasets: DatasetDescriptor[];
};

export type CatalogCommodity = {
  sourceId: number;
  available: boolean;
  sourceUpdatedAt: number;
  datasets: DatasetDescriptor[];
};

export type CatalogRegion = {
  commodities: CatalogCommodity | null;
  connectedRealms: CatalogConnectedRealm[];
};

export type Catalog = {
  schema: number;
  generatedAt: number;
  regions: Record<string, CatalogRegion>;
};

export type AppState = {
  settings: Settings;
  apiBaseUrl: string;
  embeddedPublicKey: string;
  publicKeyFingerprint: string;
  wowPathValid: boolean;
  wowRunning: boolean;
  updateRunning: boolean;
};

export type DetectedRealm = {
  id: number | null;
  name: string;
};

export type UpdateReport = {
  changed: boolean;
  downloadedDatasets: number;
  reusedDatasets: number;
  removedDatasets: number;
  bytesDownloaded: number;
  installedDatasets: number;
  installedPath: string;
  generatedAt: number;
  sourceUpdatedAt: number;
  wowRunning: boolean;
};

export type UpdateEvent = {
  phase: 'manifest' | 'download' | 'install' | 'done' | 'error';
  message: string;
  datasetId: string | null;
  completed: number;
  total: number;
  changed?: boolean | null;
  wowRunning?: boolean | null;
};
