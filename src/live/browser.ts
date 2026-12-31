import type { Tuning } from "./tuning";
import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";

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
export interface AccountInfo {
  drive: string;
  email: string | null;
  displayName: string | null;
  totalBytes: number | null;
  usedBytes: number | null;
  freeBytes: number | null;
  status: "connected" | "reauth" | "unavailable" | string;
  message: string | null;
}
export interface Volume {
  name: string;
  path: string;
  totalBytes: number | null;
  freeBytes: number | null;
  external: boolean;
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

/** Motores que retomam arquivos parciais por byte entre tentativas. */
export function supportsByteResume(engine?: string) {
  const e = (engine ?? "").toLowerCase();
  return e.includes("rust") || e.includes("legacy") || e.includes("legado");
}

export type SortField = "Name" | "Size" | "ModTime";
export interface PaneLocation {
  parts: string[];
}

const locationKey = (id: string) => `rsend.live.pane.${id}.v1`;

function loadLocation(id: string): string[] {
  if (!id) return [];
  try {
    const raw = localStorage.getItem(locationKey(id));
    const parts: unknown = raw ? JSON.parse(raw) : [];
    if (
      Array.isArray(parts) &&
      parts.length <= 64 &&
      parts.every(
        (p) =>
          typeof p === "string" &&
          p !== "" &&
          p !== "." &&
          p !== ".." &&
          !/[\\/\u0000-\u001f]/.test(p),
      )
    ) {
      return parts as string[];
    }
  } catch {
    /* armazenamento indisponível: começa na raiz */
  }
  return [];
}

function saveLocation(id: string, parts: string[]) {
  if (!id) return;
  try {
    localStorage.setItem(locationKey(id), JSON.stringify(parts));
  } catch {
    /* sem persistência: a navegação continua funcionando */
  }
}

const INVALID_PATH = /caminho inv[áa]lido/i;

/** Arquivos ocultos/metadados do sistema filtrados apenas na visualização do Explorador. */
export function isHiddenSystemEntry(name: string): boolean {
  if (!name) return false;
  if (name.startsWith(".")) return true;
  const lower = name.toLowerCase();
  return lower === "thumbs.db" || lower === "desktop.ini";
}

function searchText(text: string) {
  return text.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
}

export function usePane(
  remote: boolean,
  initial = "",
  id = "",
  showHidden = false,
) {
  const [base, setBase] = useState(initial);
  const [parts, setParts] = useState<string[]>(() => loadLocation(id));
  const [version, setVersion] = useState(0);
  const [data, setData] = useState<{
    key: string;
    entries: Entry[];
    error?: string;
  }>();
  const [selected, select] = useState<string[]>([]);
  const [query, search] = useState("");
  const [order, sort] = useState<{ field: SortField; reverse: boolean }>({
    field: "Name",
    reverse: false,
  });
  const trail = useRef<{ base: string; parts: string[] }[]>([]);
  const [cursor, setCursor] = useState(-1);
  const anchor = useRef<string | null>(null);
  const recovering = useRef(false);
  const key = JSON.stringify([base, parts, version]);
  const ready = !!base && key === data?.key && !data.error;
  const loading = !!base && key !== data?.key;
  const path =
    base + (remote ? ":" : "") + (parts.length ? "/" + parts.join("/") : "");

  function reset() {
    select([]);
    anchor.current = null;
    search("");
  }
  function commit(next: { base: string; parts: string[] }, record: boolean) {
    setBase(next.base);
    setParts(next.parts);
    if (record) {
      const history = trail.current.slice(0, cursor + 1);
      const last = history[history.length - 1];
      if (!last || JSON.stringify(last) !== JSON.stringify(next)) {
        history.push(next);
        if (history.length > 60) history.shift();
        trail.current = history;
      }
      setCursor(trail.current.length - 1);
    }
    if (next.base) saveLocation(id, next.parts);
    else {
      try {
        localStorage.removeItem(locationKey(id));
      } catch {
        /* sem persistência */
      }
    }
  }
  function navigate(next: string[]) {
    if (!base) return;
    commit({ base, parts: next }, true);
    reset();
  }
  function goTo(nextBase: string, nextParts: string[]) {
    commit({ base: nextBase, parts: nextParts }, true);
    reset();
  }
  function choose(value: string) {
    trail.current = [];
    setCursor(-1);
    commit({ base: value, parts: [] }, true);
    reset();
    setVersion((v) => v + 1);
  }
  function back() {
    if (cursor <= 0) return;
    setCursor(cursor - 1);
    commit(trail.current[cursor - 1], false);
    reset();
  }
  function forward() {
    if (cursor >= trail.current.length - 1) return;
    setCursor(cursor + 1);
    commit(trail.current[cursor + 1], false);
    reset();
  }
  function refresh() {
    setVersion((v) => v + 1);
    select([]);
    anchor.current = null;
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
        if (!current) return;
        recovering.current = false;
        setData({ key, entries });
      })
      .catch((err) => {
        if (!current) return;
        const message = String(err);
        // Pasta memorizada deixou de existir: volta à raiz em vez de travar.
        if (
          INVALID_PATH.test(message) &&
          parts.length > 0 &&
          !recovering.current
        ) {
          recovering.current = true;
          setParts([]);
          return;
        }
        recovering.current = false;
        setData({
          key,
          entries: [],
          error: message || "Não foi possível abrir esta pasta.",
        });
      });
    return () => {
      current = false;
    };
  }, [base, parts, key, remote]);

  const hiddenCount = useMemo(() => {
    if (!ready) return 0;
    return (data?.entries ?? []).filter((e) => isHiddenSystemEntry(e.Name)).length;
  }, [ready, data]);

  const entries = useMemo(() => {
    if (!ready) return [];
    const terms = searchText(query).split(/\s+/).filter(Boolean);
    return (data?.entries ?? [])
      .filter((e) => showHidden || !isHiddenSystemEntry(e.Name))
      .filter((e) => {
        if (!terms.length) return true;
        const name = searchText(e.Name);
        return terms.every((term) => name.includes(term));
      })
      .sort((a, b) => {
        if (a.IsDir !== b.IsDir) return a.IsDir ? -1 : 1;
        const diff =
          order.field === "Size"
            ? a.Size - b.Size
            : order.field === "ModTime"
              ? (Date.parse(a.ModTime) || 0) - (Date.parse(b.ModTime) || 0)
              : String(a[order.field]).localeCompare(String(b[order.field]), "pt-BR", {
                  numeric: true,
                  sensitivity: "base",
                });
        return order.reverse ? -diff : diff;
      });
  }, [ready, data, query, order, showHidden]);

  useEffect(() => {
    if (!showHidden) {
      select((prev) => prev.filter((name) => !isHiddenSystemEntry(name)));
    }
  }, [showHidden]);

  const visible = useMemo(() => entries.map((e) => e.Name), [entries]);

  const selectAll = useCallback(
    () => select((prev) => [...new Set([...prev, ...visible])]),
    [visible],
  );
  const selectNone = useCallback(() => {
    anchor.current = null;
    select([]);
  }, []);

  /** Clique simples alterna; Shift seleciona o intervalo; Cmd/Ctrl alterna sem âncora. */
  const click = useCallback(
    (name: string, mods: { shift?: boolean; toggle?: boolean }) => {
      const all = visible;
      if (mods.shift && anchor.current && all.includes(anchor.current)) {
        const from = all.indexOf(anchor.current);
        const to = all.indexOf(name);
        if (to >= 0) {
          const [lo, hi] = from < to ? [from, to] : [to, from];
          const range = all.slice(lo, hi + 1);
          select((prev) => [...new Set([...prev, ...range])]);
          return;
        }
      }
      select((prev) =>
        prev.includes(name) ? prev.filter((n) => n !== name) : [...prev, name],
      );
      anchor.current = name;
    },
    [visible],
  );

  const selectedEntries = useMemo(
    () => {
      const names = new Set(selected);
      return (data?.entries ?? []).filter((e) => names.has(e.Name));
    },
    [data, selected],
  );

  return {
    base,
    parts,
    path,
    choose,
    goTo,
    navigate,
    back,
    forward,
    canBack: cursor > 0,
    canForward: cursor >= 0 && cursor < trail.current.length - 1,
    refresh,
    ready,
    loading,
    entries,
    hiddenCount,
    visible,
    selected,
    selectedEntries,
    select,
    selectAll,
    selectNone,
    click,
    query,
    search,
    order,
    sort,
    error: data?.key === key ? data.error : undefined,
  };
}
export type Pane = ReturnType<typeof usePane>;
