import { validTuning } from "./tuning";
import type { Request } from "./browser";

export const QUEUE_STORAGE_KEY = "rsend.live.queue.v1";
export const MAX_QUEUE_ITEMS = 100;
export const MAX_NAMES_PER_BATCH = 5000;

export type QueueItemStatus =
  | "queued"
  | "running"
  | "done"
  | "failed"
  | "canceled"
  | "interrupted";

export interface QueueItem {
  id: string;
  request: Request;
  status: QueueItemStatus;
  createdAt: string;
  updatedAt: string;
  detail?: string;
}

export interface PersistedQueue {
  version: 1;
  pauseAfterBatch: boolean;
  items: QueueItem[];
}

export interface LoadQueueResult {
  items: QueueItem[];
  pauseAfterBatch: boolean;
  recoveredRunning: number;
  discarded: number;
  invalidStorage: boolean;
}

export interface BatchEligibility {
  ok: boolean;
  reason?: string;
  needsMacRoot?: boolean;
  needsRemoteSelect?: boolean;
  missingRemote?: boolean;
}

const VALID_STATUSES = new Set<QueueItemStatus>([
  "queued",
  "running",
  "done",
  "failed",
  "canceled",
  "interrupted",
]);

const INTERRUPTED_DETAIL =
  "Execução anterior interrompida. Retome manualmente para reprocessar com rclone (--checksum --immutable).";

let serial = 0;

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isSafeSegment(value: unknown): value is string {
  return (
    typeof value === "string" &&
    value.length > 0 &&
    value.length <= 512 &&
    !value.includes("/") &&
    !value.includes("\\") &&
    !value.includes("\0") &&
    value !== "." &&
    value !== ".."
  );
}

function isSafeMacRoot(value: unknown): value is string {
  if (typeof value !== "string" || value.length < 2 || value.length > 1024) {
    return false;
  }
  if (!value.startsWith("/") || value.includes("\0") || value.includes("\\")) {
    return false;
  }
  return !value.split("/").some((segment) => segment === "..");
}

function isSafeDriveName(value: unknown): value is string {
  return (
    typeof value === "string" &&
    value.length > 0 &&
    value.length <= 256 &&
    value.trim() === value &&
    !value.includes("/") &&
    !value.includes("\\") &&
    !value.includes(":") &&
    !value.includes("\0")
  );
}

function validateSegments(value: unknown, maxLength: number): string[] | null {
  if (!Array.isArray(value) || value.length > maxLength) return null;
  const result: string[] = [];
  for (const entry of value) {
    if (!isSafeSegment(entry)) return null;
    result.push(entry);
  }
  return result;
}

export function validateRequest(raw: unknown): Request | null {
  if (!isRecord(raw)) return null;
  if (!isSafeMacRoot(raw.root)) return null;
  if (!isSafeDriveName(raw.drive)) return null;
  if (typeof raw.upload !== "boolean") return null;

  const local = validateSegments(raw.local, 128);
  const remote = validateSegments(raw.remote, 128);
  const names = validateSegments(raw.names, MAX_NAMES_PER_BATCH);
  if (!local || !remote || !names || names.length === 0) return null;
  if (new Set(names).size !== names.length) return null;

  if (
    typeof raw.parallel !== "number" ||
    !Number.isInteger(raw.parallel) ||
    raw.parallel < 1 ||
    raw.parallel > 128
  ) {
    return null;
  }
  if (
    typeof raw.mbps !== "number" ||
    !Number.isInteger(raw.mbps) ||
    raw.mbps < 0 ||
    raw.mbps > 10000
  ) {
    return null;
  }

  if (raw.tuning !== undefined && !validTuning(raw.tuning)) return null;
  return {
    ...(raw.tuning ? { tuning: raw.tuning } : {}),
    root: raw.root,
    drive: raw.drive,
    local,
    remote,
    upload: raw.upload,
    names,
    parallel: raw.parallel,
    mbps: raw.mbps,
  };
}

function getStorage(storage?: Storage): Storage | null {
  if (storage) return storage;
  try {
    return typeof window !== "undefined" ? window.localStorage : null;
  } catch {
    return null;
  }
}

function nextId(): string {
  if (
    typeof crypto !== "undefined" &&
    typeof crypto.randomUUID === "function"
  ) {
    return crypto.randomUUID();
  }
  return `q-${Date.now()}-${++serial}`;
}

export function createQueueItem(request: Request): QueueItem {
  const validated = validateRequest(request);
  if (!validated) {
    throw new Error("Solicitação de lote inválida para a fila.");
  }
  const now = new Date().toISOString();
  return {
    id: nextId(),
    request: validated,
    status: "queued",
    createdAt: now,
    updatedAt: now,
  };
}

export function loadQueue(storage?: Storage): LoadQueueResult {
  const empty: LoadQueueResult = {
    items: [],
    pauseAfterBatch: false,
    recoveredRunning: 0,
    discarded: 0,
    invalidStorage: false,
  };
  const store = getStorage(storage);
  if (!store) return empty;

  let raw: string | null = null;
  try {
    raw = store.getItem(QUEUE_STORAGE_KEY);
  } catch {
    return empty;
  }
  if (!raw) return empty;

  let parsed: unknown;
  try {
    parsed = JSON.parse(raw);
  } catch {
    return { ...empty, invalidStorage: true };
  }

  if (
    !isRecord(parsed) ||
    parsed.version !== 1 ||
    !Array.isArray(parsed.items)
  ) {
    return { ...empty, invalidStorage: true };
  }

  const seenIds = new Set<string>();
  const items: QueueItem[] = [];
  let recoveredRunning = 0;
  let discarded = 0;
  const now = new Date().toISOString();

  for (const entry of parsed.items) {
    if (items.length >= MAX_QUEUE_ITEMS) {
      discarded += 1;
      continue;
    }
    if (!isRecord(entry)) {
      discarded += 1;
      continue;
    }
    const id = entry.id;
    const status = entry.status;
    if (
      typeof id !== "string" ||
      id.length === 0 ||
      id.length > 128 ||
      seenIds.has(id) ||
      typeof status !== "string" ||
      !VALID_STATUSES.has(status as QueueItemStatus)
    ) {
      discarded += 1;
      continue;
    }
    const request = validateRequest(entry.request);
    if (!request) {
      discarded += 1;
      continue;
    }

    const createdAt =
      typeof entry.createdAt === "string" &&
      !Number.isNaN(Date.parse(entry.createdAt))
        ? entry.createdAt
        : now;
    const updatedAt =
      typeof entry.updatedAt === "string" &&
      !Number.isNaN(Date.parse(entry.updatedAt))
        ? entry.updatedAt
        : createdAt;
    const rawDetail =
      typeof entry.detail === "string" ? entry.detail.slice(0, 500) : undefined;

    seenIds.add(id);
    if (status === "running") {
      recoveredRunning += 1;
      items.push({
        id,
        request,
        status: "interrupted",
        createdAt,
        updatedAt: now,
        detail: INTERRUPTED_DETAIL,
      });
    } else {
      items.push({
        id,
        request,
        status: status as QueueItemStatus,
        createdAt,
        updatedAt,
        ...(rawDetail ? { detail: rawDetail } : {}),
      });
    }
  }

  return {
    items,
    pauseAfterBatch:
      typeof parsed.pauseAfterBatch === "boolean"
        ? parsed.pauseAfterBatch
        : false,
    recoveredRunning,
    discarded,
    invalidStorage: false,
  };
}

export function saveQueue(
  items: QueueItem[],
  pauseAfterBatch: boolean,
  storage?: Storage,
): boolean {
  const store = getStorage(storage);
  if (!store || items.length > MAX_QUEUE_ITEMS) return false;
  const payload: PersistedQueue = {
    version: 1,
    pauseAfterBatch,
    items,
  };
  try {
    store.setItem(QUEUE_STORAGE_KEY, JSON.stringify(payload));
    return true;
  } catch {
    return false;
  }
}

export function moveQueueItem(
  items: QueueItem[],
  id: string,
  direction: -1 | 1,
): QueueItem[] {
  const index = items.findIndex((item) => item.id === id);
  if (index < 0) return items;
  const target = index + direction;
  if (target < 0 || target >= items.length) return items;
  if (items[index].status === "running" || items[target].status === "running") {
    return items;
  }
  const next = [...items];
  const current = next[index];
  next[index] = next[target];
  next[target] = current;
  return next;
}

export function removeQueueItem(items: QueueItem[], id: string): QueueItem[] {
  const item = items.find((entry) => entry.id === id);
  if (!item || item.status === "running") return items;
  return items.filter((entry) => entry.id !== id);
}

export function clearCompletedQueueItems(items: QueueItem[]): QueueItem[] {
  return items.filter((entry) => entry.status !== "done");
}

export function formatLocalPath(root: string, parts: string[]): string {
  return root + (parts.length ? "/" + parts.join("/") : "");
}

export function formatRemotePath(drive: string, parts: string[]): string {
  return drive + ":" + (parts.length ? "/" + parts.join("/") : "");
}

export function formatRequestPaths(request: Request): {
  source: string;
  destination: string;
} {
  const localPath = formatLocalPath(request.root, request.local);
  const remotePath = formatRemotePath(request.drive, request.remote);
  return request.upload
    ? { source: localPath, destination: remotePath }
    : { source: remotePath, destination: localPath };
}

export function checkBatchEligibility(
  request: Request,
  macRoot: string,
  cloudDrive: string,
  availableDrives: string[],
): BatchEligibility {
  if (!availableDrives.includes(request.drive)) {
    return {
      ok: false,
      missingRemote: true,
      reason: `O remote original "${request.drive}" não está disponível no rclone atual.`,
    };
  }
  const needsMacRoot = macRoot !== request.root;
  const needsRemoteSelect = cloudDrive !== request.drive;
  if (needsMacRoot && needsRemoteSelect) {
    return {
      ok: false,
      needsMacRoot: true,
      needsRemoteSelect: true,
      reason: `Exige a mesma raiz Mac aprovada (${request.root}) e o remote original (${request.drive}).`,
    };
  }
  if (needsMacRoot) {
    return {
      ok: false,
      needsMacRoot: true,
      reason: `Exige a mesma raiz Mac aprovada (${request.root}).`,
    };
  }
  if (needsRemoteSelect) {
    return {
      ok: false,
      needsRemoteSelect: true,
      reason: `Exige o remote original (${request.drive}) selecionado.`,
    };
  }
  return { ok: true };
}
