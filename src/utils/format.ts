export function formatBytes(bytes: number): string {
  if (bytes === 0) return "0 B";
  const k = 1024;
  const sizes = ["B", "KB", "MB", "GB", "TB"];
  const i = Math.floor(Math.log(bytes) / Math.log(k));
  const value = bytes / Math.pow(k, i);
  return `${value.toFixed(i >= 3 ? 2 : 1)} ${sizes[i]}`;
}

/** Formata velocidade em bytes/s usando unidades adaptativas (B/s, KB/s, MB/s, GB/s). */
export function formatRate(bytesPerSecond: number): string {
  const safe = Number.isFinite(bytesPerSecond) && bytesPerSecond > 0 ? bytesPerSecond : 0;
  if (safe === 0) return "0 B/s";
  if (safe < 1e3) {
    return `${Math.round(safe).toLocaleString("pt-BR")} B/s`;
  }
  if (safe < 1e6) {
    return `${(safe / 1e3).toLocaleString("pt-BR", { maximumFractionDigits: 1 })} KB/s`;
  }
  if (safe < 1e9) {
    return `${(safe / 1e6).toLocaleString("pt-BR", { maximumFractionDigits: 1 })} MB/s`;
  }
  return `${(safe / 1e9).toLocaleString("pt-BR", { maximumFractionDigits: 2 })} GB/s`;
}

/** Formata velocidade em bits/s usando unidades adaptativas (bps, Kbps, Mbps, Gbps). */
export function formatBitsRate(bytesPerSecond: number): string {
  const bits =
    Number.isFinite(bytesPerSecond) && bytesPerSecond > 0 ? bytesPerSecond * 8 : 0;
  if (bits === 0) return "0 bps";
  if (bits < 1e3) {
    return `${Math.round(bits).toLocaleString("pt-BR")} bps`;
  }
  if (bits < 1e6) {
    return `${(bits / 1e3).toLocaleString("pt-BR", { maximumFractionDigits: 1 })} Kbps`;
  }
  if (bits < 1e9) {
    return `${(bits / 1e6).toLocaleString("pt-BR", { maximumFractionDigits: 1 })} Mbps`;
  }
  return `${(bits / 1e9).toLocaleString("pt-BR", { maximumFractionDigits: 2 })} Gbps`;
}

/** Formata velocidade adaptativa em bytes/s e bits/s, evitando 0 Mbps em transferências pequenas. */
export function formatRatePair(bytesPerSecond: number): string {
  return `${formatRate(bytesPerSecond)} · ${formatBitsRate(bytesPerSecond)}`;
}

export function formatSpeed(mbps: number): { mbs: string; mbps: string } {
  const mbs = mbps / 8;
  return {
    mbs: `${mbs.toFixed(1)} MB/s`,
    mbps: `${mbps.toFixed(0)} Mbps`,
  };
}

export function formatEta(seconds: number): string {
  if (seconds <= 0) return "—";
  if (seconds < 60) return `${Math.ceil(seconds)}s`;
  const mins = Math.floor(seconds / 60);
  const secs = Math.ceil(seconds % 60);
  if (mins < 60) return `${mins}m ${secs}s`;
  const hours = Math.floor(mins / 60);
  const remMins = mins % 60;
  return `${hours}h ${remMins}m`;
}
