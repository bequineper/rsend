export type PerformanceMode =
  | "automatic"
  | "max_performance"
  | "economic"
  | "custom";
export type EngineKind =
  | "auto"
  | "rclone_pure"
  | "native_rust"
  | "rclone_optimized"
  | "rclone_legacy";
export type HttpProtocol = "http1_only" | "http2_prior_knowledge" | "auto";

export interface Tuning {
  streams: number;
  checkers: number;
  buffer: number;
  uploadChunk: number;
  downloadChunk: number;
  cutoff: number;
  memory: number;
  retries: number;
  fastList: boolean;
  resume: boolean;
  mode?: PerformanceMode;
  engine?: EngineKind;
  protocol?: HttpProtocol;
  adaptive?: boolean;
}
export interface Preferences {
  parallel: number;
  mbps: number;
  advanced: boolean;
  downloads: number;
  downMbps: number;
  tuning: Tuning;
}
export const defaults: Preferences = {
  parallel: 8,
  mbps: 0,
  advanced: false,
  downloads: 8,
  downMbps: 0,
  tuning: {
    streams: 8,
    checkers: 8,
    buffer: 8,
    uploadChunk: 32,
    downloadChunk: 8,
    cutoff: 32,
    memory: 512,
    retries: 2,
    fastList: false,
    resume: true,
  },
};
export const storageKey = "rsend.performance.v1";
const integer = (v: unknown, min: number, max: number) =>
  typeof v === "number" && Number.isInteger(v) && v >= min && v <= max;
const power = (v: number, min: number, max: number) =>
  integer(v, min, max) && (v & (v - 1)) === 0;
const validModes = new Set<PerformanceMode>([
  "automatic",
  "max_performance",
  "economic",
  "custom",
]);
const validEngines = new Set<EngineKind>([
  "auto",
  "rclone_pure",
  "native_rust",
  "rclone_optimized",
  "rclone_legacy",
]);
const validProtocols = new Set<HttpProtocol>([
  "http1_only",
  "http2_prior_knowledge",
  "auto",
]);
const allowedTuningKeys = new Set([
  ...Object.keys(defaults.tuning),
  "mode",
  "engine",
  "protocol",
  "adaptive",
]);

export function validTuning(value: unknown): value is Tuning {
  if (!value || typeof value !== "object") return false;
  const v = value as Tuning;
  const keys = Object.keys(v);
  if (
    keys.length < Object.keys(defaults.tuning).length ||
    keys.some((k) => !allowedTuningKeys.has(k))
  ) {
    return false;
  }
  return (
    integer(v.streams, 1, 32) &&
    integer(v.checkers, 1, 64) &&
    integer(v.retries, 1, 10) &&
    power(v.buffer, 1, 64) &&
    power(v.uploadChunk, 1, 128) &&
    power(v.downloadChunk, 4, 128) &&
    power(v.cutoff, 8, 1024) &&
    power(v.memory, 128, 8192) &&
    typeof v.fastList === "boolean" &&
    typeof v.resume === "boolean" &&
    (v.mode === undefined || validModes.has(v.mode)) &&
    (v.engine === undefined || validEngines.has(v.engine)) &&
    (v.protocol === undefined || validProtocols.has(v.protocol)) &&
    (v.adaptive === undefined || typeof v.adaptive === "boolean")
  );
}
export function loadPreferences(): Preferences {
  try {
    const p = JSON.parse(localStorage.getItem(storageKey) ?? "null");
    if (
      p &&
      typeof p.advanced === "boolean" &&
      integer(p.parallel, 1, 128) &&
      integer(p.downloads, 1, 128) &&
      integer(p.mbps, 0, 10000) &&
      integer(p.downMbps, 0, 10000) &&
      validTuning(p.tuning)
    )
      return p;
  } catch {
    /* Preferências indisponíveis. */
  }
  return defaults;
}
export function limits(p: Preferences) {
  const t = p.tuning;
  const up = Math.floor(t.memory / p.parallel);
  const down = Math.floor(t.memory / p.downloads);
  const buffer = Math.min(t.buffer, Math.floor(up / 2));
  const chunk = Math.min(
    t.uploadChunk,
    2 ** Math.floor(Math.log2(up - buffer)),
  );
  const streams = Math.min(t.streams, Math.floor(128 / p.downloads), down);
  const downBuffer = Math.min(t.buffer, Math.floor(down / streams));
  return { buffer, chunk, streams, downBuffer };
}
