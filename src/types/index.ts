export type NavTab = "explorer" | "transfers" | "clone" | "accounts" | "settings";

export type StorageProviderType = "local" | "gdrive" | "s3" | "onedrive" | "dropbox";

export type ConnectionStatus = "connected" | "syncing" | "error" | "disconnected";

export interface Account {
  id: string;
  name: string;
  email: string;
  provider: StorageProviderType;
  status: ConnectionStatus;
  usedBytes: number;
  totalBytes: number;
  isDefault?: boolean;
}

export type FileKind =
  | "folder"
  | "braw"
  | "mov"
  | "mp4"
  | "mxf"
  | "wav"
  | "drp"
  | "prproj"
  | "other";

export interface FileItem {
  id: string;
  name: string;
  path: string;
  parentId: string;
  isFolder: boolean;
  sizeBytes: number;
  modifiedAt: string;
  kind: FileKind;
  checksum?: string;
}

export type TransferDirection = "upload" | "download" | "cloud-copy" | "local-copy";

export type TransferStatus =
  | "queued"
  | "running"
  | "paused"
  | "completed"
  | "failed"
  | "canceled";

export interface TransferJob {
  id: string;
  name: string;
  sourceAccountId: string;
  destAccountId: string;
  sourcePath: string;
  destPath: string;
  direction: TransferDirection;
  serverSideOnly?: boolean;
  conflictPolicy?: ConflictPolicy;
  status: TransferStatus;
  totalBytes: number;
  transferredBytes: number;
  filesTotal: number;
  filesProcessed: number;
  speedMbps: number;
  etaSeconds: number;
  integrityVerified: boolean;
  errorMessage?: string;
  createdAt: string;
}

export type ConflictPolicy = "skip" | "overwrite" | "rename";

export interface CloneEstimate {
  fileCount: number;
  totalBytes: number;
  serverSideEligible: boolean;
  warningMessage?: string;
}

export interface AppSettings {
  parallelMode: "auto" | "manual";
  simultaneousFiles: number;
  downloadSegments: number;
  uploadChunkSizeMb: number;
  bandwidthLimitMbps: number | null;
  verifyIntegrity: boolean;
  defaultLocalDir: string;
  compactDensity: boolean;
  showDemoBanner: boolean;
}

export interface SystemInfo {
  appName: string;
  version: string;
  os: string;
  arch: string;
  demoMode: boolean;
  isDev?: boolean;
  backendStatus: string;
  timestampMs: number;
}

export type SortField = "name" | "size" | "kind" | "date";
export type SortDirection = "asc" | "desc";
export type ViewMode = "list" | "grid";

export interface ExplorerPaneState {
  accountId: string;
  currentFolderId: string;
  localBasePath?: string;
  searchQuery: string;
  selectedIds: string[];
  sortField: SortField;
  sortDirection: SortDirection;
  viewMode: ViewMode;
}
