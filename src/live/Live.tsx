import { ConnectDrive } from "./ConnectDrive";
import { Accounts } from "./Accounts";
import { Onboarding, markOnboardingDone, onboardingDone, resetOnboarding } from "./Onboarding";
import { Settings } from "./Settings";
import { Transfers } from "./Transfers";
import {
  clearHistory,
  loadHistory,
  pushHistory,
  recordFromJob,
  type HistoryRecord,
} from "./history";
import { loadPreferences, storageKey } from "./tuning";
import type { CloneRequest, Pane } from "./browser";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { Keyboard, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { Sidebar } from "../components/Sidebar";
import { useAppStore } from "../store/useAppStore";
import { formatBytes, formatRate } from "../utils/format";
import { Panel } from "./Panel";
import { QueueConfirmModal } from "./QueueSection";
import { usePane, type Job, type Request, type Setup } from "./browser";
import {
  checkBatchEligibility,
  MAX_NAMES_PER_BATCH,
  clearCompletedQueueItems,
  createQueueItem,
  formatRequestPaths,
  loadQueue,
  moveQueueItem,
  removeQueueItem,
  MAX_QUEUE_ITEMS,
  saveQueue,
  type QueueItem,
} from "./queue";
import "./live.css";

const headings = {
  explorer: [
    "Explorador",
    "Marque os itens para copiar ou arraste entre os painéis. Shift seleciona um intervalo.",
  ],
  transfers: [
    "Transferências",
    "Acompanhe a transferência atual, a fila sequencial e o histórico.",
  ],
  accounts: [
    "Contas",
    "Contas Google Drive, espaço usado e volumes do Mac.",
  ],
  settings: [
    "Configurações",
    "Ajustes deste Mac. Valem para novos lotes; a fila mantém os ajustes originais.",
  ],
  clone: ["", ""],
};

type Login = false | { mode: "new" } | { mode: "reconnect"; drive: string };
const SHOW_HIDDEN_KEY = "rsend.show-hidden.v1";

function loadShowHidden(): boolean {
  try {
    return localStorage.getItem(SHOW_HIDDEN_KEY) === "true";
  } catch {
    return false;
  }
}

function ExplorerShortcuts() {
  const shortcuts = [
    ["↑  ↓", "Percorrer os itens"],
    ["Shift + ↑  ↓", "Ajustar o intervalo selecionado"],
    ["Espaço", "Marcar ou desmarcar um item"],
    ["Enter", "Abrir pasta ou marcar arquivo"],
    ["⌘ ↑", "Subir uma pasta"],
    ["⌥ ←  →", "Voltar ou avançar"],
    ["⌘ F", "Buscar na pasta"],
    ["⌘ A", "Selecionar todos os resultados"],
    ["⇧ ⌘ N", "Criar pasta"],
    ["Esc", "Limpar busca ou seleção"],
  ];
  return (
    <>
      <button className="rs-shortcut-trigger" popoverTarget="rs-shortcuts">
        <Keyboard size={15} /> Atalhos
      </button>
      <div id="rs-shortcuts" popover="auto" role="region" aria-label="Atalhos do Explorador">
        <strong>Atalhos do Explorador</strong>
        <p>Clique no painel do Mac ou do Drive para usar os atalhos nele.</p>
        <dl>
          {shortcuts.map(([keys, action]) => (
            <div key={keys}><dt>{action}</dt><dd><kbd>{keys}</kbd></dd></div>
          ))}
        </dl>
      </div>
    </>
  );
}

function selectionSummary(request: Request, pane: Pane, path: string) {
  if (!pane.ready || pane.path !== path) return null;
  const names = new Set(request.names);
  const items = pane.entries.filter((entry) => names.has(entry.Name));
  if (items.length !== names.size) return null;
  const folders = items.filter((entry) => entry.IsDir).length;
  const files = items.length - folders;
  const known = items.filter((entry) => !entry.IsDir && entry.Size >= 0);
  const size = formatBytes(known.reduce((total, entry) => total + entry.Size, 0));
  return [
    files && `${files} arquivo${files === 1 ? "" : "s"}`,
    folders && `${folders} pasta${folders === 1 ? "" : "s"}`,
    known.length === items.length ? size : known.length ? `${size} (parcial)` : null,
  ].filter(Boolean).join(" · ");
}

export function Live({ onDemo }: { onDemo: () => void }) {
  const { activeTab: tab, setActiveTab: go, systemInfo } = useAppStore();
  const [showHidden, setShowHidden] = useState<boolean>(loadShowHidden);
  const toggleShowHidden = () => setShowHidden((v) => !v);
  useEffect(() => {
    try {
      localStorage.setItem(SHOW_HIDDEN_KEY, showHidden ? "true" : "false");
    } catch {
      /* sem persistência */
    }
  }, [showHidden]);
  const mac = usePane(false, "", "mac", showHidden),
    cloud = usePane(true, "", "cloud", showHidden);
  const origin = usePane(true, "", "origin", showHidden),
    destination = usePane(true, "", "destination", showHidden);
  const [cloning, setCloning] = useState(false);
  const [clone, setClone] = useState<CloneRequest>();
  const [setup, setSetup] = useState<Setup>();
  const [loading, load] = useState(true);
  const [error, showError] = useState("");
  const [prefs, setPrefs] = useState(loadPreferences);
  const { parallel, mbps } = prefs;
  const [prefsError, setPrefsError] = useState(false);
  useEffect(() => {
    try {
      localStorage.setItem(storageKey, JSON.stringify(prefs));
      setPrefsError(false);
    } catch {
      setPrefsError(true);
    }
  }, [prefs]);
  const [pending, confirm] = useState<Request>();
  const [login, setLogin] = useState<Login>(false);
  const [connected, setConnected] = useState("");
  const [busy, setBusy] = useState(false);
  const [job, setJob] = useState<Job>();
  const [checked, check] = useState(false);
  const [revision, refresh] = useState(0);
  const [pollError, pollFailed] = useState("");
  const [history, setHistory] = useState<HistoryRecord[]>(() => loadHistory());
  const [intro, setIntro] = useState(() => !onboardingDone());
  const [showBadge, setShowBadge] = useState(true);

  const [storageFailed, setStorageFailed] = useState(false);
  // Uma cópia direta só aparece na fila se o app fechar ou o usuário pedir uma pausa.
  const [direct, setDirect] = useState<QueueItem>();
  const pauseJob = useRef<number | null>(null);
  const [initialQueue] = useState(() => loadQueue());
  const [queueItems, setQueueItems] = useState<QueueItem[]>(initialQueue.items);
  const [pauseAfterBatch, setPauseAfterBatch] = useState(
    initialQueue.pauseAfterBatch,
  );
  const [queueActiveId, setQueueActiveId] = useState<string | null>(null);
  const [queueAutoAdvance, setQueueAutoAdvance] = useState(false);
  const [queueWasPaused, setQueueWasPaused] = useState(false);
  const [queueNotice, setQueueNotice] = useState(() => {
    if (initialQueue.recoveredRunning > 0) {
      return `Fila recuperada sem autoexecução. ${initialQueue.recoveredRunning} lote(s) interrompido(s) exigem retomada manual (rclone --checksum --immutable).`;
    }
    if (initialQueue.invalidStorage || initialQueue.discarded > 0) {
      return "Entradas inválidas da fila persistida foram descartadas na validação.";
    }
    return "";
  });
  const [explorerNotice, setExplorerNotice] = useState("");
  const [queueConfirm, setQueueConfirm] = useState<{
    mode: "start-queue" | "reprocess";
    item: QueueItem;
  }>();

  const queueItemsRef = useRef(queueItems);
  queueItemsRef.current = queueItems;
  const pauseAfterBatchRef = useRef(pauseAfterBatch);
  pauseAfterBatchRef.current = pauseAfterBatch;
  const macBaseRef = useRef(mac.base);
  macBaseRef.current = mac.base;
  const cloudBaseRef = useRef(cloud.base);
  cloudBaseRef.current = cloud.base;
  const drivesRef = useRef<string[]>(setup?.drives ?? []);
  drivesRef.current = setup?.drives ?? [];
  const pollErrorRef = useRef(pollError);
  pollErrorRef.current = pollError;
  const launchingQueueRef = useRef(false);
  const handledJobRef = useRef<Job | undefined>(undefined);
  /** Pedido do último lote iniciado, usado no histórico e em "Refazer lote". */
  const lastRun = useRef<{ kind: "copy" | "clone"; request?: Request } | undefined>(undefined);

  const locked =
    login !== false ||
    busy ||
    !!job?.active ||
    !!queueActiveId ||
    !checked ||
    loading ||
    !!pollError ||
    intro;
  const canCopy = !locked && mac.ready && cloud.ready;
  const fail = (e: unknown) => showError(String(e));

  useEffect(() => {
    const saved = direct ? [...queueItems, direct] : queueItems;
    setStorageFailed(!saveQueue(saved, pauseAfterBatch));
  }, [queueItems, pauseAfterBatch, direct]);

  useEffect(() => {
    let current = true;
    load(true);
    showError("");
    invoke<Setup>("setup_rclone")
      .then((result) => {
        if (!current) return;
        setSetup(result);
        for (const pane of [origin, destination]) {
          if (pane.base && !result.drives.includes(pane.base)) pane.choose("");
        }
        if (result.root && mac.base !== result.root) mac.choose(result.root);
        if (cloud.base && !result.drives.includes(cloud.base)) cloud.choose("");
      })
      .catch((e) => {
        if (current) {
          setSetup(undefined);
          cloud.choose("");
          fail(e);
        }
      })
      .finally(() => {
        if (current) load(false);
      });
    return () => {
      current = false;
    };
  }, [revision]);

  useEffect(() => {
    let current = true,
      timer: number;
    async function poll() {
      try {
        const status = await invoke<Job>("copy_status");
        if (!current) return;
        check(true);
        pollFailed("");
        const saved = direct && pauseJob.current === status.id && !status.active && status.status === "canceled";
        const next = saved
          ? { ...status, status: "saved", detail: "Lote guardado na fila. Use Reprocessar para continuar." }
          : status;
        if (next.id) {
          setJob((previous) =>
            previous?.id === next.id && previous.status === "saved" && next.status === "canceled"
              ? previous : next,
          );
          if (!next.active && job?.active) {
            if (direct) {
              if (saved) {
                setQueueItems((items) => [...items, {
                  ...direct,
                  status: "interrupted",
                  updatedAt: new Date().toISOString(),
                  detail: "Guardado para depois. Use Reprocessar para conferir os caminhos e continuar.",
                }]);
                setQueueNotice("Lote guardado. Arquivos completos serão conferidos. Arquivos incompletos podem recomeçar.");
              }
              setDirect(undefined);
              pauseJob.current = null;
            }
            const run = lastRun.current;
            lastRun.current = undefined;
            if (run) {
              const record = recordFromJob(next, run.kind, run.request);
              setHistory((prev) => pushHistory(prev, record));
            }
            if (cloning) {
              origin.refresh();
              destination.refresh();
            } else {
              mac.refresh();
              cloud.refresh();
            }
          }
        }
        if (!next.active) return;
      } catch {
        if (!current) return;
        pollFailed("Não foi possível consultar a cópia. Reconectando…");
      }
      timer = window.setTimeout(poll, 850);
    }
    void poll();
    return () => {
      current = false;
      window.clearTimeout(timer);
    };
  }, [job?.id, job?.active, direct]);

  useEffect(() => {
    const stop = listen("copy-active", () => {
      go("transfers");
      showError(
        "Espere o lote terminar ou cancele a cópia antes de fechar a janela.",
      );
    });
    return () => {
      void stop.then((fn) => fn());
    };
  }, [go]);

  async function launchQueueItem(item: QueueItem, autoAdvance: boolean) {
    const eligibility = checkBatchEligibility(
      item.request,
      macBaseRef.current,
      cloudBaseRef.current,
      drivesRef.current,
    );
    if (!eligibility.ok) {
      setQueueActiveId(null);
      setQueueAutoAdvance(false);
      setQueueNotice(eligibility.reason ?? "Origem ou destino incompatível.");
      return;
    }
    launchingQueueRef.current = true;
    setBusy(true);
    showError("");
    setQueueNotice("");
    setQueueActiveId(item.id);
    setQueueAutoAdvance(autoAdvance);
    setQueueWasPaused(false);
    setQueueItems((prev) =>
      prev.map((entry) =>
        entry.id === item.id
          ? {
              ...entry,
              status: "running",
              updatedAt: new Date().toISOString(),
              detail: undefined,
            }
          : entry,
      ),
    );
    try {
      const next = await invoke<Job>("start_copy", { request: item.request });
      lastRun.current = { kind: "copy", request: item.request };
      setJob(next);
      go("transfers");
    } catch (e) {
      const message = String(e);
      setQueueItems((prev) =>
        prev.map((entry) =>
          entry.id === item.id
            ? {
                ...entry,
                status: "failed",
                updatedAt: new Date().toISOString(),
                detail: message,
              }
            : entry,
        ),
      );
      setQueueActiveId(null);
      setQueueAutoAdvance(false);
      setQueueNotice(
        "Fila parada por erro ao iniciar o lote. Reprocesse manualmente quando corrigido.",
      );
      fail(e);
    } finally {
      launchingQueueRef.current = false;
      setBusy(false);
    }
  }

  useEffect(() => {
    if (
      !job ||
      !job.id ||
      job.active ||
      !queueActiveId ||
      launchingQueueRef.current ||
      handledJobRef.current === job
    ) {
      return;
    }
    handledJobRef.current = job;
    const done = job.status === "done";
    const finalStatus: QueueItem["status"] = done
      ? "done"
      : job.status === "failed"
        ? "failed"
        : "canceled";
    const now = new Date().toISOString();
    const detail =
      job.detail ||
      (done
        ? "Concluído"
        : finalStatus === "failed"
          ? "Erro na cópia"
          : "Cancelado");

    const updatedItems = queueItemsRef.current.map((entry) =>
      entry.id === queueActiveId
        ? { ...entry, status: finalStatus, updatedAt: now, detail }
        : entry,
    );
    setQueueItems(updatedItems);

    if (!done) {
      setQueueActiveId(null);
      setQueueAutoAdvance(false);
      setQueueWasPaused(false);
      setQueueNotice(
        finalStatus === "failed"
          ? "Fila parada por erro no lote. Use Reprocessar para retomar manualmente (--checksum --immutable)."
          : "Fila parada após cancelamento. Use Reprocessar para retomar manualmente (--checksum --immutable).",
      );
      return;
    }

    if (!queueAutoAdvance) {
      setQueueActiveId(null);
      setQueueAutoAdvance(false);
      setQueueNotice("Lote reprocessado com sucesso.");
      return;
    }

    if (pauseAfterBatchRef.current) {
      setQueueActiveId(null);
      setQueueAutoAdvance(false);
      const remaining = updatedItems.some((entry) => entry.status === "queued");
      setQueueWasPaused(remaining);
      setQueueNotice(
        remaining
          ? "Fila pausada após concluir o lote. Clique em Retomar fila para continuar."
          : "Lote concluído. Todos os itens da fila foram finalizados.",
      );
      return;
    }

    if (pollErrorRef.current) {
      setQueueActiveId(null);
      setQueueAutoAdvance(false);
      setQueueWasPaused(true);
      setQueueNotice(
        "Fila pausada por falha de consulta. Reconecte antes de retomar.",
      );
      return;
    }

    const nextItem = updatedItems.find((entry) => entry.status === "queued");
    if (!nextItem) {
      setQueueActiveId(null);
      setQueueAutoAdvance(false);
      setQueueWasPaused(false);
      setQueueNotice("Todos os lotes da fila foram concluídos.");
      return;
    }

    void launchQueueItem(nextItem, true);
  }, [job, queueActiveId, queueAutoAdvance]);

  async function pickFolder(stayOnTab: boolean) {
    setBusy(true);
    showError("");
    try {
      const root = await invoke<string | null>("select_folder");
      if (root) setCloning(false);
      if (root) {
        mac.choose(root);
        if (!stayOnTab) go("explorer");
      }
    } catch (e) {
      fail(e);
    } finally {
      setBusy(false);
    }
  }
  const pick = () => void pickFolder(false);
  const pickOnTransfers = () => void pickFolder(true);

  const cloneVersionSupported =
    setup?.version === "rclone v1.75.2" || setup?.version === "rclone v1.76.0";
  const cloneReady =
    !locked &&
    origin.ready &&
    destination.ready &&
    origin.base !== destination.base &&
    cloneVersionSupported;
  async function startClone() {
    if (!clone || !cloneReady) return;
    setBusy(true);
    showError("");
    try {
      const next = await invoke<Job>("start_clone", { request: clone });
      lastRun.current = { kind: "clone" };
      setJob(next);
      origin.select([]);
      go("transfers");
    } catch (e) {
      fail(e);
    } finally {
      setClone(undefined);
      setBusy(false);
    }
  }
  function prepare(
    upload: boolean,
    names = upload ? mac.selected : cloud.selected,
    source?: string,
    folder?: string,
  ) {
    if (!canCopy) return;
    if (!names.length) return;
    if (names.length > MAX_NAMES_PER_BATCH) {
      showError("Selecione até 5.000 itens por lote ou envie a pasta inteira.");
      return;
    }
    const from = upload ? mac : cloud;
    if (source !== undefined && from.path !== source) {
      showError("A pasta de origem mudou. Selecione os itens novamente.");
      return;
    }
    showError("");
    confirm({
      root: mac.base,
      local: !upload && folder ? [...mac.parts, folder] : mac.parts,
      drive: cloud.base,
      remote: upload && folder ? [...cloud.parts, folder] : cloud.parts,
      upload,
      names,
      parallel: !upload && prefs.advanced ? prefs.downloads : parallel,
      mbps: !upload && prefs.advanced ? prefs.downMbps : mbps,
      ...(prefs.advanced || (prefs.tuning.mode && prefs.tuning.mode !== "automatic")
        ? { tuning: prefs.tuning }
        : {}),
    });
  }
  async function start() {
    if (!pending || locked) return;
    setBusy(true);
    showError("");
    try {
      if (queueItems.length >= MAX_QUEUE_ITEMS) {
        throw new Error("Fila cheia. Remova um lote antes de iniciar para permitir a recuperação.");
      }
      const checkpoint: QueueItem = { ...createQueueItem(pending), status: "running" };
      if (!saveQueue([...queueItems, checkpoint], pauseAfterBatch)) {
        throw new Error("Não foi possível guardar o lote para recuperação. Confira o armazenamento antes de tentar novamente.");
      }
      setDirect(checkpoint);
      const next = await invoke<Job>("start_copy", { request: pending });
      lastRun.current = { kind: "copy", request: pending };
      setJob(next);
      mac.select([]);
      cloud.select([]);
      go("transfers");
    } catch (e) {
      setDirect(undefined);
      setStorageFailed(!saveQueue(queueItems, pauseAfterBatch));
      fail(e instanceof Error ? e.message : e);
    } finally {
      confirm(undefined);
      setBusy(false);
    }
  }
  function enqueuePending() {
    if (!pending || locked) return;
    if (queueItems.length >= MAX_QUEUE_ITEMS) {
      confirm(undefined);
      showError(
        `Limite de ${MAX_QUEUE_ITEMS} lotes. Remova itens antes de adicionar outro lote.`,
      );
      return;
    }
    try {
      const item = createQueueItem(pending);
      setQueueItems((prev) => [...prev, item]);
      mac.select([]);
      cloud.select([]);
      confirm(undefined);
      setExplorerNotice("Lote adicionado à fila sequencial.");
    } catch (e) {
      fail(e);
    }
  }
  function requestStartQueue() {
    if (locked) return;
    const nextItem = queueItems.find((entry) => entry.status === "queued");
    if (!nextItem) return;
    const eligibility = checkBatchEligibility(
      nextItem.request,
      mac.base,
      cloud.base,
      setup?.drives ?? [],
    );
    if (!eligibility.ok) {
      setQueueNotice(eligibility.reason ?? "Origem ou destino incompatível.");
      return;
    }
    setQueueConfirm({ mode: "start-queue", item: nextItem });
  }
  function requestReprocess(item: QueueItem) {
    if (locked) return;
    const eligibility = checkBatchEligibility(
      item.request,
      mac.base,
      cloud.base,
      setup?.drives ?? [],
    );
    if (!eligibility.ok) {
      setQueueNotice(eligibility.reason ?? "Origem ou destino incompatível.");
      return;
    }
    setQueueConfirm({ mode: "reprocess", item });
  }
  function confirmQueueAction() {
    if (!queueConfirm || locked) return;
    const { mode, item } = queueConfirm;
    setQueueConfirm(undefined);
    void launchQueueItem(item, mode === "start-queue");
  }
  async function cancel(keep = false) {
    if (!job?.active || pauseJob.current !== null) return;
    if (keep) pauseJob.current = job.id;
    try {
      await invoke("cancel_copy", { id: job.id });
    } catch (e) {
      pauseJob.current = null;
      fail(e);
    }
  }
  function retry(request: Request) {
    if (locked) return;
    const eligibility = checkBatchEligibility(
      request, mac.base, cloud.base, setup?.drives ?? [],
    );
    if (!eligibility.ok) {
      if (eligibility.missingRemote) {
        showError(`A conta original “${request.drive}” está indisponível. Confira a tela Contas.`);
      } else {
        const steps = [];
        if (eligibility.needsMacRoot) steps.push(`selecione a pasta original “${request.root}”`);
        if (eligibility.needsRemoteSelect) steps.push(`escolha a conta “${request.drive}”`);
        showError(`No Explorador, ${steps.join(" e ")}. Depois volte para refazer o lote.`);
      }
      return;
    }
    showError("");
    confirm(request);
  }
  const queuedItems = queueItems.filter((entry) => entry.status === "queued");
  const queueLiveCount = queueItems.filter(
    (entry) => entry.status === "queued" || entry.status === "running",
  ).length;
  const sidebarCount = queueLiveCount + queueItems.filter((i) => i.status === "interrupted").length + (job?.active && !queueActiveId ? 1 : 0);
  const [title, help] = headings[tab];
  const isDev = Boolean(systemInfo?.isDev ?? import.meta.env.DEV);
  const connection = loading
    ? "Preparando motor…"
    : setup?.version || "Motor indisponível";
  const pendingPaths = pending ? formatRequestPaths(pending) : null;
  const summary = pending && pendingPaths
    ? selectionSummary(pending, pending.upload ? mac : cloud, pendingPaths.source)
    : null;
  const modalOpen =
    login !== false || !!pending || !!queueConfirm || !!clone || intro;
  return (
    <div className="rs-live">
      <div
        data-tauri-drag-region
        className="rive-titlebar"
        aria-hidden="true"
      />
      <div className="rs-body" inert={modalOpen}>
        <Sidebar liveCount={showBadge ? sidebarCount : 0} />
        <div className="rs-work">
          <div className="rs-bar" data-tauri-drag-region>
            <span>
              <i />
              RSend
              {isDev && (
                <b className="rs-dev-badge" title="Build de desenvolvimento">
                  DEV
                </b>
              )}
            </span>
            <button onClick={() => go("accounts")}>{connection}</button>
            <button className="rs-right" onClick={() => go("transfers")}>
              {job?.active
                ? "Copiando · " + (job.speed > 0 ? formatRate(job.speed) : "Calculando…")
                : !checked
                  ? "Consultando transferências…"
                  : queuedItems.length > 0
                    ? `Fila: ${queuedItems.length} lote(s)`
                    : "Sem cópias em andamento"}
            </button>
            {import.meta.env.DEV && (
              <button disabled={locked} onClick={onDemo}>
                Abrir demonstração
              </button>
            )}
          </div>
          <main>
            <header>
              <div>
                <h1>{title}</h1>
                <p>{help}</p>
              </div>
              {tab === "explorer" && (
                <button className="rs-secondary" onClick={() => go("settings")}>
                  {cloning
                    ? Math.min(16, parallel) + " simultâneos · Google Drive"
                    : prefs.advanced
                      ? "↑ " +
                        parallel +
                        "  ↓ " +
                        prefs.downloads +
                        " · Avançado"
                      : parallel +
                        " simultâneos · " +
                        (mbps ? mbps + " Mbps" : "Sem limite")}
                </button>
              )}
            </header>
            {storageFailed && (
              <div className="rs-warning" role="alert">
                Não foi possível salvar a fila. Ao reabrir o app, confira os
                lotes antes de iniciar.
              </div>
            )}
            {pollError && (
              <div className="rs-warning" role="alert">
                {pollError}
              </div>
            )}
            {error && (
              <div className="rs-warning" role="alert">
                {error}
                <button title="Fechar aviso" onClick={() => showError("")}>
                  <X size={14} />
                </button>
              </div>
            )}
            {tab === "explorer" && (
              <>
                <div className="rs-mode-bar">
                  <div
                    className="rs-mode-switch"
                    aria-label="Modo de transferência"
                    role="group"
                  >
                    {["Mac ↔ Drive", "Drive → Drive"].map((label, i) => (
                      <button
                        key={label}
                        className={cloning === !!i ? "active" : ""}
                        disabled={locked}
                        aria-pressed={cloning === !!i}
                        onClick={() => {
                          setCloning(!!i);
                          showError("");
                        }}
                      >
                        {label}
                      </button>
                    ))}
                  </div>
                  {cloning && (
                    <span className="rs-note">
                      {!cloneVersionSupported
                        ? "Clonagem disponível com rclone v1.75.2 ou v1.76.0."
                        : (setup?.drives.length ?? 0) < 2
                          ? "Configure duas conexões Google Drive para clonar."
                          : "Escolha a origem à esquerda e o destino à direita."}
                    </span>
                  )}
                </div>
                {cloning ? (
                  <>
                    <div className="rs-panels" key="clone">
                      <Panel
                        pane={origin}
                        drives={setup?.drives ?? []}
                        side="source"
                        excludedDrive={destination.base}
                        choose={() => go("accounts")}
                        locked={locked}
                        canCopy={cloneReady}
                        showHidden={showHidden}
                        onToggleHidden={toggleShowHidden}
                        actionLabel="Clonar"
                        copy={() =>
                          setClone({
                            sourceDrive: origin.base,
                            sourceParts: origin.parts,
                            destinationDrive: destination.base,
                            destinationParts: destination.parts,
                            names: origin.selected,
                            parallel: Math.min(16, parallel),
                          })
                        }
                      />
                      <Panel
                        pane={destination}
                        drives={setup?.drives ?? []}
                        side="destination"
                        excludedDrive={origin.base}
                        choose={() => go("accounts")}
                        locked={locked}
                        canCopy={false}
                        showHidden={showHidden}
                        onToggleHidden={toggleShowHidden}
                      />
                    </div>
                    <div className="rs-note">
                      Cópia no Google Drive, sem passar pelo Mac · Itens existentes são preservados
                    </div>
                  </>
                ) : (
                  <>
                    {explorerNotice && (
                      <div className="rs-qnotice" role="status">
                        <span>{explorerNotice}</span>
                        <div className="rs-line">
                          <button
                            className="rs-link"
                            onClick={() => {
                              setExplorerNotice("");
                              go("transfers");
                            }}
                          >
                            Abrir fila em Transferências
                          </button>
                          <button
                            title="Fechar aviso"
                            onClick={() => setExplorerNotice("")}
                          >
                            <X size={14} />
                          </button>
                        </div>
                      </div>
                    )}
                    <div className="rs-panels">
                      <Panel
                        pane={mac}
                        choose={pick}
                        copy={() => prepare(true)}
                        notice={setExplorerNotice}
                        onDrop={(names, source, folder) => prepare(false, names, source, folder)}
                        dropHint="Solte para baixar para esta pasta"
                        canCopy={canCopy}
                        locked={locked || !setup}
                        showHidden={showHidden}
                        onToggleHidden={toggleShowHidden}
                      />
                      <Panel
                        pane={cloud}
                        drives={setup?.drives ?? []}
                        choose={() => go("accounts")}
                        copy={() => prepare(false)}
                        notice={setExplorerNotice}
                        onDrop={(names, source, folder) => prepare(true, names, source, folder)}
                        dropHint="Solte para enviar para esta pasta"
                        canCopy={canCopy}
                        locked={locked}
                        showHidden={showHidden}
                        onToggleHidden={toggleShowHidden}
                      />
                    </div>
                    <div className="rs-note rs-explorer-help">
                      <span>Arraste itens entre os painéis · Arquivos existentes são preservados</span>
                      <ExplorerShortcuts />
                    </div>
                  </>
                )}
              </>
            )}
            {tab === "accounts" && (
              <Accounts
                setup={setup}
                loading={loading}
                locked={locked}
                revision={revision}
                macBase={mac.base}
                connected={connected}
                onRefresh={() => refresh((v) => v + 1)}
                onConnectDrive={() => {
                  setConnected("");
                  setLogin({ mode: "new" });
                }}
                onReconnect={(drive) => setLogin({ mode: "reconnect", drive })}
                onOpenDrive={(d) => {
                  setCloning(false);
                  cloud.choose(d);
                  go("explorer");
                }}
                onPickFolder={pick}
              />
            )}
            {tab === "settings" && (
              <Settings
                prefs={prefs}
                change={setPrefs}
                prefsError={prefsError}
                macBase={mac.base}
                rcloneVersion={setup?.version}
                appVersion={systemInfo?.version}
                isDev={isDev}
                locked={locked}
                showBadge={showBadge}
                onShowBadge={setShowBadge}
                showHidden={showHidden}
                onShowHidden={setShowHidden}
                onPickFolder={pickOnTransfers}
                onReopenIntro={() => {
                  resetOnboarding();
                  setIntro(true);
                }}
                onOpenAccounts={() => go("accounts")}
                onError={fail}
              />
            )}
            {tab === "transfers" && (
              <Transfers
                job={job}
                onCancel={() => void cancel()}
                onKeep={direct ? () => void cancel(true) : undefined}
                onOpenExplorer={() => go("explorer")}
                history={history}
                onClearHistory={() => setHistory(clearHistory())}
                onRetry={retry}
                queue={{
                  items: queueItems,
                  pauseAfterBatch,
                  queueActiveId,
                  queueAutoAdvance,
                  queueWasPaused,
                  queueNotice,
                  locked,
                  busy,
                  macRoot: mac.base,
                  cloudDrive: cloud.base,
                  availableDrives: setup?.drives ?? [],
                  onTogglePauseAfterBatch: setPauseAfterBatch,
                  onRequestStartQueue: requestStartQueue,
                  onRequestReprocess: requestReprocess,
                  onMoveItem: (id, direction) =>
                    setQueueItems((prev) => moveQueueItem(prev, id, direction)),
                  onRemoveItem: (id) =>
                    setQueueItems((prev) => removeQueueItem(prev, id)),
                  onClearCompleted: () =>
                    setQueueItems((prev) => clearCompletedQueueItems(prev)),
                  onPickMacRoot: pickOnTransfers,
                  onSelectDrive: (drive) => cloud.choose(drive),
                  onDismissNotice: () => setQueueNotice(""),
                }}
              />
            )}
          </main>
        </div>
      </div>
      {intro && !loading && setup && (
        <Onboarding
          drives={setup.drives}
          selectedDrive={cloud.base}
          macBase={mac.base}
          locked={login !== false}
          onFinish={() => {
            markOnboardingDone();
            setIntro(false);
          }}
          onPickFolder={() => void pickFolder(true)}
          onConnectDrive={() => setLogin({ mode: "new" })}
          onSelectDrive={(drive) => cloud.choose(drive)}
        />
      )}
      {login !== false && (
        <ConnectDrive
          reconnect={login.mode === "reconnect" ? login.drive : undefined}
          close={(name) => {
            setLogin(false);
            if (name) {
              setConnected(name);
              if (!cloud.base || intro) cloud.choose(name);
            }
            refresh((v) => v + 1);
          }}
        />
      )}
      {clone && (
        <div
          className="rs-shade"
          onKeyDown={(e) => {
            if (e.key === "Escape" && !busy) setClone(undefined);
          }}
        >
          <section
            className="rs-card rs-confirm"
            role="dialog"
            aria-modal="true"
            aria-label="Confirmar clonagem"
          >
            <h2>Clonar no Google Drive?</h2>
            <div>
              <small>ORIGEM</small>
              <p>{origin.path}</p>
            </div>
            <div>
              <small>DESTINO</small>
              <p>{destination.path}</p>
            </div>
            <ul>
              {clone.names.map((name) => (
                <li key={name}>{name}</li>
              ))}
            </ul>
            <p>
              A conta de destino precisa ter permissão para ler e copiar a
              origem. A cópia inclui subpastas e exclui atalhos e documentos
              nativos do Google. Se houver conflito de nome, o lote será
              interrompido. Cancelar mantém os itens já criados.
            </p>
            <div className="rs-line">
              <button
                className="rs-secondary"
                autoFocus
                disabled={busy}
                onClick={() => setClone(undefined)}
              >
                Voltar
              </button>
              <button
                className="rs-action rs-right"
                disabled={!cloneReady}
                onClick={startClone}
              >
                Confirmar clonagem
              </button>
            </div>
          </section>
        </div>
      )}
      {pending && pendingPaths && (
        <div
          className="rs-shade"
          onKeyDown={(e) => {
            if (e.key === "Escape" && !busy) confirm(undefined);
          }}
        >
          <section
            className="rs-card rs-confirm"
            role="dialog"
            aria-modal="true"
            aria-label="Confirmar cópia"
          >
            <h2>
              {pending.upload
                ? "Enviar para o Google Drive?"
                : "Baixar para o Mac?"}
            </h2>
            <div>
              <small>DE</small>
              <p>{pendingPaths.source}</p>
            </div>
            <div>
              <small>PARA</small>
              <p>{pendingPaths.destination}</p>
            </div>
            <strong>{summary ?? `${pending.names.length} item(ns)`}</strong>
            <ul>
              {pending.names.map((n) => (
                <li key={n}>{n}</li>
              ))}
            </ul>
            <p>
              Até {pending.parallel} arquivos simultâneos. Pastas incluem as subpastas.
              Arquivos existentes serão preservados.
            </p>
            <div className="rs-line">
              <button
                className="rs-secondary"
                disabled={busy}
                autoFocus
                onClick={() => confirm(undefined)}
              >
                Voltar
              </button>
              <button
                className="rs-secondary"
                disabled={busy}
                onClick={enqueuePending}
              >
                Adicionar à fila
              </button>
              <button
                className="rs-action rs-right"
                disabled={busy}
                onClick={start}
              >
                {pending.upload ? "Confirmar envio" : "Confirmar download"}
              </button>
            </div>
          </section>
        </div>
      )}
      {queueConfirm && (
        <QueueConfirmModal
          mode={queueConfirm.mode}
          item={queueConfirm.item}
          queuedItems={queuedItems}
          pauseAfterBatch={pauseAfterBatch}
          queueWasPaused={queueWasPaused}
          busy={busy}
          onCancel={() => setQueueConfirm(undefined)}
          onConfirm={confirmQueueAction}
        />
      )}
    </div>
  );
}
