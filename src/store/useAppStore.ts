import { create } from "zustand";
import { INITIAL_ACCOUNTS, INITIAL_TRANSFERS } from "../data/mockData";
import { getSystemInfo, pingBackend } from "../ipc/tauriClient";
import type {
  Account,
  AppSettings,
  ExplorerPaneState,
  FileItem,
  NavTab,
  SortField,
  StorageProviderType,
  SystemInfo,
  TransferDirection,
  TransferJob,
} from "../types";

interface AppState {
  activeTab: NavTab;
  sidebarCollapsed: boolean;
  systemInfo: SystemInfo | null;
  lastPingResult: string | null;

  accounts: Account[];
  leftPane: ExplorerPaneState;
  rightPane: ExplorerPaneState;
  transfers: TransferJob[];
  settings: AppSettings;

  setActiveTab: (tab: NavTab) => void;
  toggleSidebar: () => void;
  initSystemInfo: () => Promise<void>;
  testBackendPing: () => Promise<void>;

  updatePane: (side: "left" | "right", patch: Partial<ExplorerPaneState>) => void;
  toggleSelectItem: (side: "left" | "right", id: string, multi: boolean) => void;
  setPaneSort: (side: "left" | "right", field: SortField) => void;

  enqueueTransfer: (
    items: FileItem[],
    sourceAccountId: string,
    destAccountId: string,
    direction: TransferDirection,
    options?: Pick<TransferJob, "serverSideOnly" | "conflictPolicy"> & { destDir: string; clone?: boolean },
  ) => void;
  pauseTransfer: (id: string) => void;
  resumeTransfer: (id: string) => void;
  cancelTransfer: (id: string) => void;
  retryTransfer: (id: string) => void;
  tickTransfers: () => void;

  addAccount: (name: string, email: string, provider: StorageProviderType) => void;
  removeAccount: (id: string) => void;
  updateSettings: (patch: Partial<AppSettings>) => void;
}

let serial = 0;

// Uma única função concede vagas e reparte a banda global da demonstração.
function schedule(jobs: TransferJob[], settings: AppSettings): TransferJob[] {
  const cap = settings.parallelMode === "auto" ? 4 : Math.max(1, settings.simultaneousFiles);
  const active = new Set([...jobs.filter(j => j.status === "running"),
    ...jobs.filter(j => j.status === "queued")].slice(0, cap).map(j => j.id));
  const limit = settings.bandwidthLimitMbps;
  const share = (limit != null && limit > 0 ? limit : 800) / Math.max(1, active.size);
  return jobs.map(job => {
    if (active.has(job.id)) {
      return { ...job, status: "running", speedMbps: share,
        etaSeconds: (job.totalBytes - job.transferredBytes) * 8 / (share * 1_000_000) };
    }
    return { ...job, speedMbps: 0, etaSeconds: 0,
      status: job.status === "running" ? "queued" : job.status };
  });
}

export const useAppStore = create<AppState>((set, get) => ({
  activeTab: "explorer",
  sidebarCollapsed: false,
  systemInfo: null,
  lastPingResult: null,

  accounts: INITIAL_ACCOUNTS,
  leftPane: {
    accountId: "acc-local",
    currentFolderId: "root",
    searchQuery: "",
    selectedIds: [],
    sortField: "name",
    sortDirection: "asc",
    viewMode: "list",
  },
  rightPane: {
    accountId: "acc-gdrive-prod",
    currentFolderId: "root",
    searchQuery: "",
    selectedIds: [],
    sortField: "name",
    sortDirection: "asc",
    viewMode: "list",
  },
  transfers: INITIAL_TRANSFERS,
  settings: {
    parallelMode: "auto",
    simultaneousFiles: 6,
    downloadSegments: 8,
    uploadChunkSizeMb: 64,
    bandwidthLimitMbps: null,
    verifyIntegrity: true,
    defaultLocalDir: "/Volumes/RIVE_RAID_01/Ingest",
    compactDensity: true,
    showDemoBanner: true,
  },

  setActiveTab: (activeTab) => set({ activeTab }),
  toggleSidebar: () => set((s) => ({ sidebarCollapsed: !s.sidebarCollapsed })),

  initSystemInfo: async () => {
    const info = await getSystemInfo();
    set({ systemInfo: info });
  },

  testBackendPing: async () => {
    const res = await pingBackend();
    set({ lastPingResult: `${res} (${new Date().toLocaleTimeString("pt-BR")})` });
  },

  updatePane: (side, patch) =>
    set((s) => ({
      [side === "left" ? "leftPane" : "rightPane"]: {
        ...(side === "left" ? s.leftPane : s.rightPane),
        ...patch,
      },
    })),

  toggleSelectItem: (side, id, multi) =>
    set((s) => {
      const pane = side === "left" ? s.leftPane : s.rightPane;
      const exists = pane.selectedIds.includes(id);
      let nextIds: string[];
      if (multi) {
        nextIds = exists
          ? pane.selectedIds.filter((x) => x !== id)
          : [...pane.selectedIds, id];
      } else {
        nextIds = exists && pane.selectedIds.length === 1 ? [] : [id];
      }
      return {
        [side === "left" ? "leftPane" : "rightPane"]: {
          ...pane,
          selectedIds: nextIds,
        },
      };
    }),

  setPaneSort: (side, field) =>
    set((s) => {
      const pane = side === "left" ? s.leftPane : s.rightPane;
      const sortDirection =
        pane.sortField === field && pane.sortDirection === "asc" ? "desc" : "asc";
      return {
        [side === "left" ? "leftPane" : "rightPane"]: {
          ...pane,
          sortField: field,
          sortDirection,
        },
      };
    }),

  enqueueTransfer: (items, sourceAccountId, destAccountId, direction, options) => {
    if (items.length === 0) return;
    const now = new Date().toLocaleTimeString("pt-BR", { hour: "2-digit", minute: "2-digit" });
    const newJobs: TransferJob[] = items.map((item) => ({
      id: `job-${Date.now()}-${++serial}`,
      name: item.name,
      sourceAccountId,
      destAccountId,
      sourcePath: item.path,
      destPath: options?.clone ? options.destDir
        : (options?.destDir ?? "/").replace(/\/+$/, "") + "/" + item.name,
      serverSideOnly: options?.serverSideOnly,
      conflictPolicy: options?.conflictPolicy,
      direction,
      status: "queued",
      totalBytes: item.sizeBytes,
      transferredBytes: 0,
      filesTotal: item.isFolder ? 12 : 1,
      filesProcessed: 0,
      speedMbps: 0,
      etaSeconds: 0,
      integrityVerified: false,
      createdAt: `Hoje ${now}`,
    }));
    set((s) => ({
      transfers: schedule([...s.transfers, ...newJobs], s.settings),
    }));
  },

  pauseTransfer: (id) => set(s => ({
    transfers: schedule(s.transfers.map(j => j.id === id && j.status === "running"
      ? { ...j, status: "paused" } : j), s.settings),
  })),
  resumeTransfer: (id) => set(s => ({
    transfers: schedule(s.transfers.map(j => j.id === id && j.status === "paused"
      ? { ...j, status: "queued" } : j), s.settings),
  })),
  cancelTransfer: (id) => set(s => ({
    transfers: schedule(s.transfers.map(j => j.id === id && ["running","queued","paused"].includes(j.status)
      ? { ...j, status: "canceled" } : j), s.settings),
  })),
  retryTransfer: (id) => set(s => ({
    transfers: schedule(s.transfers.map(j => j.id === id && ["failed","canceled"].includes(j.status)
      ? { ...j, status: "queued", errorMessage: undefined } : j), s.settings),
  })),

  tickTransfers: () => {
    const { transfers, settings } = get();
    if (!transfers.some(j => j.status === "running" || j.status === "queued")) return;
    const next = schedule(transfers, settings).map((job): TransferJob => {
      if (job.status !== "running") return job;
      // App.tsx avança a simulação a cada 1 s. Mbps usa unidades decimais.
      const transferredBytes = Math.min(job.totalBytes,
        job.transferredBytes + job.speedMbps * 1_000_000 / 8);
      const done = transferredBytes >= job.totalBytes;
      return { ...job, transferredBytes, status: done ? "completed" : "running",
        filesProcessed: done ? job.filesTotal : job.filesProcessed,
        integrityVerified: false };
    });
    set({ transfers: schedule(next, settings) });
  },

  addAccount: (name, email, provider) =>
    set((s) => ({
      accounts: [
        ...s.accounts,
        {
          id: `acc-${Date.now()}`,
          name,
          email,
          provider,
          status: "connected",
          usedBytes: 0,
          totalBytes: 2 * 1024 ** 4,
        },
      ],
    })),

  removeAccount: (id) =>
    set((s) => ({
      accounts: s.accounts.filter((a) => a.id !== id),
    })),

  updateSettings: (patch) =>
    set((s) => {
      const settings = { ...s.settings, ...patch };
      return { settings, transfers: schedule(s.transfers, settings) };
    }),
}));
