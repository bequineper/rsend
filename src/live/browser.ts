import type { Tuning } from "./tuning";
import { invoke } from "@tauri-apps/api/core";
import { useEffect, useMemo, useState } from "react";

export interface Setup {
  version: string;
  root: string | null;
  drives: string[];
}
export interface Entry {
  Name: string;
  IsDir: boolean;
  Size: number;
  ModTime: string;
}
export interface Request {
  root: string;
  drive: string;
  local: string[];
  remote: string[];
  upload: boolean;
  names: string[];
  parallel: number;
  mbps: number;
  tuning?: Tuning;
}
export interface CloneRequest {
  sourceDrive: string;
  sourceParts: string[];
  destinationDrive: string;
  destinationParts: string[];
  names: string[];
  parallel: number;
}
export interface SpeedSample {
  elapsedMs: number;
  instantBps: number;
  ewmaBps: number;
  activeConnections: number;
  activeFiles: number;
  bufferMemoryBytes: number;
}
export interface EngineDiagnostics {
  memory: {
    totalBytes: number;
    availableBytes: number;
    pressureRatio: number;
    detected: boolean;
  };
  automaticBudgetMib: number;
  maxPerformanceBudgetMib: number;
  economicBudgetMib: number;
  rcloneVersion: string | null;
  learnedProfiles: number;
}
export interface Job {
  id: number;
  active: boolean;
  status: string;
  detail: string;
  source: string;
  destination: string;
  group: number;
  groups: number;
  label: string;
  bytes: number;
  total: number;
  files: number;
  speed: number;
  eta: number | null;
  completedFiles: number;
  elapsedSeconds?: number;
  peakSpeed?: number;
  resumedBytes?: number;
  cloudOnly?: boolean;
  completedBytes: number;
  engine?: string;
  protocol?: string;
  activeConnections?: number;
  bufferMemoryBytes?: number;
  peakMemoryBytes?: number;
  retries?: number;
  rateLimitHits?: number;
  goodputSpeed?: number;
  saturated?: boolean;
  speedSamples?: SpeedSample[];
}

export function usePane(remote: boolean, initial = "") {
  const [base, setBase] = useState(initial);
  const [parts, setParts] = useState<string[]>([]);
  const [version, setVersion] = useState(0);
  const [data, setData] = useState<{
    key: string;
    entries: Entry[];
    error?: string;
  }>();
  const [selected, select] = useState<string[]>([]);
  const [query, search] = useState("");
  const [order, sort] = useState<{ field: keyof Entry; reverse: boolean }>({
    field: "Name",
    reverse: false,
  });
  const key = JSON.stringify([base, parts, version]);
  const ready = !!base && key === data?.key && !data.error;
  const path =
    base + (remote ? ":" : "") + (parts.length ? "/" + parts.join("/") : "");
  function reset() {
    select([]);
    search("");
  }
  function navigate(next: string[]) {
    setParts(next);
    reset();
  }
  function choose(value: string) {
    setBase(value);
    navigate([]);
    setVersion((v) => v + 1);
  }
  function refresh() {
    setVersion((v) => v + 1);
    select([]);
  }

  useEffect(() => {
    if (!base) return;
    let current = true;
    invoke<Entry[]>("list_entries", {
      root: remote ? null : base,
      drive: remote ? base : null,
      parts,
    })
      .then((entries) => {
        if (current) setData({ key, entries });
      })
      .catch((err) => {
        if (current) setData({ key, entries: [], error: String(err) });
      });
    return () => {
      current = false;
    };
  }, [base, parts, key, remote]);

  const entries = useMemo(() => {
    if (!ready) return [];
    return (data?.entries ?? [])
      .filter((e) => e.Name.toLowerCase().includes(query.toLowerCase()))
      .sort((a, b) => {
        if (a.IsDir !== b.IsDir) return a.IsDir ? -1 : 1;
        const diff =
          order.field === "Size"
            ? a.Size - b.Size
            : String(a[order.field]).localeCompare(
                String(b[order.field]),
                "pt-BR",
                { numeric: true },
              );
        return order.reverse ? -diff : diff;
      });
  }, [ready, data, query, order]);
  return {
    base,
    parts,
    path,
    choose,
    navigate,
    refresh,
    ready,
    entries,
    selected,
    select,
    query,
    search,
    order,
    sort,
    error: data?.key === key ? data.error : undefined,
  };
}
export type Pane = ReturnType<typeof usePane>;
