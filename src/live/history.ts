import { validateRequest } from "./queue";
import type { Job, Request } from "./browser";

export const HISTORY_KEY = "rsend.live.history.v1";
export const MAX_HISTORY = 100;

export type HistoryStatus = "done" | "failed" | "canceled" | "saved";

export interface HistoryRecord {
  id: string;
  kind: "copy" | "clone";
  finishedAt: string;
  status: HistoryStatus;
  title: string;
  label: string;
  source: string;
  destination: string;
  detail: string;
  /** Bytes realmente transferidos nesta execução (sem reaproveitamento). */
  transferredBytes: number;
  totalBytes: number;
  files: number;
  elapsedSeconds: number;
  averageBps: number;
  peakBps: number;
  upload: boolean;
  engine?: string;
  protocol?: string;
  /** Cópia Mac ↔ Drive: permite refazer o lote com o mesmo pedido. */
  request?: Request;
}

export function transferredBytes(job: Job) {
  return Math.max(0, job.completedBytes + job.bytes - (job.resumedBytes ?? 0));
}

export function recordFromJob(
  job: Job,
  kind: "copy" | "clone",
  request?: Request,
): HistoryRecord {
  const status: HistoryStatus =
    job.status === "saved" ? "saved" : job.status === "done" ? "done" : job.status === "failed" ? "failed" : "canceled";
  const transferred = transferredBytes(job);
  const elapsed = job.elapsedSeconds ?? 0;
  return {
    id: `${job.id}-${Date.now()}`,
    kind,
    finishedAt: new Date().toISOString(),
    status,
    title: kind === "clone" ? "Clonar Drive → Drive" : job.source.startsWith("/") ? "Enviar para o Drive" : "Baixar para o Mac",
    label: job.label,
    source: job.source,
    destination: job.destination,
    detail: job.detail,
    transferredBytes: transferred,
    totalBytes: job.total,
    files: job.completedFiles + job.files,
    elapsedSeconds: elapsed,
    averageBps: elapsed > 0 ? transferred / elapsed : 0,
    peakBps: job.peakSpeed ?? 0,
    upload: !!request?.upload,
    engine: job.engine || undefined,
    protocol: job.protocol || undefined,
    request: kind === "copy" ? request : undefined,
  };
}

function isRecord(value: unknown): value is HistoryRecord {
  if (!value || typeof value !== "object") return false;
  const r = value as Record<string, unknown>;
  return (
    typeof r.id === "string" &&
    (r.kind === "copy" || r.kind === "clone") &&
    typeof r.finishedAt === "string" &&
    !Number.isNaN(Date.parse(r.finishedAt)) &&
    (r.status === "done" || r.status === "failed" || r.status === "canceled" || r.status === "saved") &&
    typeof r.title === "string" &&
    typeof r.source === "string" &&
    typeof r.destination === "string" &&
    typeof r.label === "string" &&
    typeof r.detail === "string" &&
    typeof r.upload === "boolean" &&
    [r.transferredBytes, r.totalBytes, r.files, r.elapsedSeconds, r.averageBps, r.peakBps]
      .every((n) => typeof n === "number" && Number.isFinite(n) && n >= 0)
  );
}

export function loadHistory(): HistoryRecord[] {
  try {
    const raw = localStorage.getItem(HISTORY_KEY);
    if (!raw) return [];
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return parsed.filter(isRecord).slice(0, MAX_HISTORY).map((record) => {
      // O registro pode ser exibido mesmo quando o pedido antigo é inválido.
      const request = record.kind === "copy" ? validateRequest(record.request) : null;
      return { ...record, request: request ?? undefined };
    });
  } catch {
    return [];
  }
}

export function pushHistory(
  list: HistoryRecord[],
  record: HistoryRecord,
): HistoryRecord[] {
  const next = [record, ...list.filter((r) => r.id !== record.id)].slice(0, MAX_HISTORY);
  saveHistory(next);
  return next;
}

export function clearHistory(): HistoryRecord[] {
  try {
    localStorage.removeItem(HISTORY_KEY);
  } catch {
    /* sem armazenamento */
  }
  return [];
}

function saveHistory(list: HistoryRecord[]) {
  try {
    localStorage.setItem(HISTORY_KEY, JSON.stringify(list));
  } catch {
    /* histórico continua apenas nesta sessão */
  }
}
