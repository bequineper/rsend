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
export function validTuning(value: unknown): value is Tuning {
  if (!value || typeof value !== "object") return false;
  const v = value as Tuning;
  return (
    Object.keys(v).length === Object.keys(defaults.tuning).length &&
    integer(v.streams, 1, 32) &&
    integer(v.checkers, 1, 64) &&
    integer(v.retries, 1, 10) &&
    power(v.buffer, 1, 64) &&
    power(v.uploadChunk, 1, 128) &&
    power(v.downloadChunk, 4, 128) &&
    power(v.cutoff, 8, 1024) &&
    power(v.memory, 128, 8192) &&
    typeof v.fastList === "boolean" &&
    typeof v.resume === "boolean"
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
