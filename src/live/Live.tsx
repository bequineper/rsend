import { Performance } from "./Performance";
import { PerformanceLab } from "./PerformanceLab";
import { SpeedChart } from "./SpeedChart";
import { loadPreferences, storageKey } from "./tuning";
import { ConnectDrive } from "./ConnectDrive";
import type { CloneRequest } from "./browser";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";
import {
  ArrowLeftRight,
  CircleCheck,
  Cloud,
  FolderOpen,
  RefreshCw,
  X,
} from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { Sidebar } from "../components/Sidebar";
import { useAppStore } from "../store/useAppStore";
import { formatBytes, formatEta } from "../utils/format";
import { Panel } from "./Panel";
import { QueueConfirmModal, QueueSection } from "./QueueSection";
import { usePane, type Job, type Request, type Setup } from "./browser";
import {
  checkBatchEligibility,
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
    "Marque os itens para copiar. Clique no nome de uma pasta para abrir.",
  ],
  transfers: [
    "Transferências",
    "Acompanhe o lote atual, o último lote e a fila sequencial.",
  ],
  accounts: [
    "Contas e volumes",
    "Use uma conexão Google Drive já configurada no rclone deste Mac.",
  ],
  settings: [
    "Configurações",
    "Os ajustes ficam neste Mac e valem para novos lotes. A fila mantém os ajustes originais.",
  ],
  clone: ["", ""],
};
const guide = "https://rclone.org/drive/#making-your-own-client-id";

export function Live({ onDemo }: { onDemo: () => void }) {
  const { activeTab: tab, setActiveTab: go } = useAppStore();
  const mac = usePane(false),
    cloud = usePane(true);
  const origin = usePane(true),
    destination = usePane(true);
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
  const [login, setLogin] = useState(false);
  const [connected, setConnected] = useState("");
  const [busy, setBusy] = useState(false);
  const [job, setJob] = useState<Job>();
  const [checked, check] = useState(false);
  const [revision, refresh] = useState(0);
  const [pollError, pollFailed] = useState("");

  const [storageFailed, setStorageFailed] = useState(false);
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

  const locked =
    login ||
    busy ||
    !!job?.active ||
    !!queueActiveId ||
    !checked ||
    loading ||
    !!pollError;
  const canCopy = !locked && mac.ready && cloud.ready;
  const fail = (e: unknown) => showError(String(e));

  useEffect(() => {
    setStorageFailed(!saveQueue(queueItems, pauseAfterBatch));
  }, [queueItems, pauseAfterBatch]);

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
        const next = await invoke<Job>("copy_status");
        if (!current) return;
        check(true);
        pollFailed("");
        if (next.id) {
          setJob(next);
          if (!next.active && job?.active) {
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
  }, [job?.id, job?.active]);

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
  function prepare(upload: boolean) {
    if (!canCopy) return;
    const names = upload ? mac.selected : cloud.selected;
    if (!names.length) return;
    confirm({
      root: mac.base,
      local: mac.parts,
      drive: cloud.base,
      remote: cloud.parts,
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
      const next = await invoke<Job>("start_copy", { request: pending });
      setJob(next);
      mac.select([]);
      cloud.select([]);
      go("transfers");
    } catch (e) {
      fail(e);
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
  async function cancel() {
    if (!job?.active) return;
    try {
      await invoke("cancel_copy", { id: job.id });
    } catch (e) {
      fail(e);
    }
  }
  const queuedItems = queueItems.filter((entry) => entry.status === "queued");
  const queueLiveCount = queueItems.filter(
    (entry) => entry.status === "queued" || entry.status === "running",
  ).length;
  const sidebarCount = queueLiveCount + (job?.active && !queueActiveId ? 1 : 0);
  const [title, help] = headings[tab];
  const connection = loading
    ? "Procurando rclone…"
    : setup?.version || "Verifique o rclone";
  const pendingPaths = pending ? formatRequestPaths(pending) : null;
  return (
    <div className="rs-live">
      <div
        data-tauri-drag-region
        className="rive-titlebar"
        aria-hidden="true"
      />
      <div
        className="rs-body"
        inert={login || !!pending || !!queueConfirm || !!clone}
      >
        <Sidebar liveCount={sidebarCount} />
        <div className="rs-work">
          <div className="rs-bar" data-tauri-drag-region>
            <span>
              <i />
              Arquivos reais
            </span>
            <button onClick={() => go("accounts")}>{connection}</button>
            <button className="rs-right" onClick={() => go("transfers")}>
              {job?.active
                ? "Copiando · " +
                  formatBytes(Math.max(0, Math.round(job.speed))) +
                  "/s"
                : !checked
                  ? "Consultando transferências…"
                  : queuedItems.length > 0
                    ? `Fila: ${queuedItems.length} lote(s)`
                    : "Sem cópias em andamento"}
            </button>
            <button disabled={locked} onClick={onDemo}>
              Abrir demonstração
            </button>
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
                      />
                    </div>
                    <div className="rs-note">
                      Cópia no Google Drive · Sem ZIP · Sem substituir itens
                      existentes · Fora da fila do Mac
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
                        canCopy={canCopy}
                        locked={locked || !setup}
                      />
                      <Panel
                        pane={cloud}
                        drives={setup?.drives ?? []}
                        choose={() => go("accounts")}
                        copy={() => prepare(false)}
                        canCopy={canCopy}
                        locked={locked}
                      />
                    </div>
                    <div className="rs-note">
                      Cópia sem ZIP · Arquivos existentes são preservados ·
                      Atalhos, links simbólicos e documentos nativos do Google
                      ficam de fora.
                    </div>
                  </>
                )}
              </>
            )}
            {tab === "accounts" && (
              <div className="rs-stack">
                <section className="rs-card">
                  <div className="rs-line">
                    <Cloud size={18} />
                    <h2>Google Drive</h2>
                    <button
                      className="rs-secondary rs-right"
                      disabled={locked}
                      onClick={() => refresh((v) => v + 1)}
                    >
                      <RefreshCw size={14} />
                      Atualizar
                    </button>
                  </div>
                  <div className="rs-line">
                    <button
                      className="rs-action"
                      disabled={locked || !setup}
                      onClick={() => {
                        setConnected("");
                        setLogin(true);
                      }}
                    >
                      Conectar Google Drive
                    </button>
                    {connected && (
                      <span role="status">{connected} conectado.</span>
                    )}
                  </div>
                  {!loading && !setup?.drives.length && (
                    <p>
                      Nenhuma conexão disponível. Conecte uma conta ou atualize
                      a lista.
                    </p>
                  )}
                  {setup?.drives.map((d) => (
                    <div className="rs-line" key={d}>
                      <span>{d}</span>
                      <button
                        className="rs-action rs-right"
                        disabled={locked}
                        onClick={() => {
                          setCloning(false);
                          cloud.choose(d);
                          go("explorer");
                        }}
                      >
                        Abrir no explorador
                      </button>
                    </div>
                  ))}
                  <p>
                    Para configurar Drives compartilhados ou usar um cliente
                    OAuth próprio, use <code>rclone config</code> e atualize a
                    lista.
                  </p>
                  <button
                    className="rs-link"
                    onClick={() => void openUrl(guide).catch(fail)}
                  >
                    Guia oficial de configuração da API do Google ↗
                  </button>
                </section>
                <section className="rs-card">
                  <div className="rs-line">
                    <FolderOpen size={17} />
                    <h2>Mac e SSD externo</h2>
                    <button
                      className="rs-secondary rs-right"
                      onClick={pick}
                      disabled={locked || !setup}
                    >
                      Escolher pasta
                    </button>
                  </div>
                  <p>{mac.base || "Nenhuma pasta escolhida nesta sessão."}</p>
                </section>
              </div>
            )}
            {tab === "settings" && (
              <div className="rs-stack">
                {prefsError && (
                  <p role="alert" className="rs-warning">
                    Não foi possível salvar os ajustes. Eles valem apenas nesta
                    sessão.
                  </p>
                )}
                <Performance prefs={prefs} change={setPrefs} />
                <PerformanceLab />
                <section className="rs-card">
                  <h2>Proteção dos originais</h2>
                  <p>
                    O RSend só copia. O rclone compara tamanho e checksum quando
                    disponível com --checksum e --immutable. Um conflito gera um
                    aviso e pode deixar parte do lote já copiada. Lotes na fila
                    exigem a mesma raiz Mac aprovada, o remote original e
                    retomada manual por reprocessamento.
                  </p>
                  <p>
                    O modo Drive → Drive exige duas conexões diferentes e acesso
                    de leitura pela conta de destino.
                  </p>
                </section>
              </div>
            )}
            {tab === "transfers" && (
              <div className="rs-stack">
                {job ? (
                  <Progress job={job} cancel={cancel} />
                ) : (
                  <div className="rs-card rs-empty">
                    <ArrowLeftRight size={24} />
                    Nenhuma cópia nesta sessão.
                  </div>
                )}
                <QueueSection
                  items={queueItems}
                  pauseAfterBatch={pauseAfterBatch}
                  queueActiveId={queueActiveId}
                  queueAutoAdvance={queueAutoAdvance}
                  queueWasPaused={queueWasPaused}
                  queueNotice={queueNotice}
                  locked={locked}
                  busy={busy}
                  macRoot={mac.base}
                  cloudDrive={cloud.base}
                  availableDrives={setup?.drives ?? []}
                  onTogglePauseAfterBatch={setPauseAfterBatch}
                  onRequestStartQueue={requestStartQueue}
                  onRequestReprocess={requestReprocess}
                  onMoveItem={(id, direction) =>
                    setQueueItems((prev) => moveQueueItem(prev, id, direction))
                  }
                  onRemoveItem={(id) =>
                    setQueueItems((prev) => removeQueueItem(prev, id))
                  }
                  onClearCompleted={() =>
                    setQueueItems((prev) => clearCompletedQueueItems(prev))
                  }
                  onPickMacRoot={pickOnTransfers}
                  onSelectDrive={(drive) => cloud.choose(drive)}
                  onDismissNotice={() => setQueueNotice("")}
                />
                <button className="rs-secondary" onClick={() => go("explorer")}>
                  Voltar ao explorador
                </button>
              </div>
            )}
          </main>
        </div>
      </div>
      {login && (
        <ConnectDrive
          close={(name) => {
            setLogin(false);
            if (name) setConnected(name);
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
            <ul>
              {pending.names.map((n) => (
                <li key={n}>{n}</li>
              ))}
            </ul>
            <p>
              {pending.names.length} item(ns) · Até {pending.parallel} arquivos
              simultâneos. Pastas incluem as subpastas. A cópia é real e
              preserva arquivos existentes.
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

function Progress({ job: j, cancel }: { job: Job; cancel: () => void }) {
  const percent =
    j.total > 0 ? Math.min(100, Math.floor((100 * j.bytes) / j.total)) : 0;
  const done = j.status === "done";
  const transferred = Math.max(
    0,
    j.completedBytes + j.bytes - (j.resumedBytes ?? 0),
  );
  const mbits = (bytesPerSecond: number) =>
    ((bytesPerSecond * 8) / 1e6).toLocaleString("pt-BR", {
      maximumFractionDigits: 2,
    }) + " Mbps";

  return (
    <section className="rs-card">
      <div className="rs-line">
        {done ? <CircleCheck size={17} /> : <ArrowLeftRight size={17} />}
        <h2>
          {j.active
            ? "Em andamento"
            : done
              ? "Concluído"
              : j.status === "failed"
                ? "Erro na cópia"
                : "Cancelado"}
        </h2>
        {j.active && (
          <button className="rs-secondary rs-right" onClick={cancel}>
            Cancelar cópia
          </button>
        )}
      </div>
      <p>
        {j.source} → {j.destination}
      </p>
      <strong>
        {j.groups > 0 && "Grupo " + j.group + " de " + j.groups + " · "}
        {j.label}
      </strong>
      <progress
        value={done ? 100 : j.total ? percent : !j.active ? 0 : undefined}
        max={100}
      />
      <div className="rs-line">
        {formatBytes(transferred)} transferidos · {j.completedFiles + j.files}{" "}
        arquivo(s)
        {j.active && (
          <span className="rs-right">
            {j.total ? percent + "% · " : ""}
            {formatBytes(Math.max(0, Math.round(j.speed)))}/s ·{" "}
            {((j.speed * 8) / 1000000).toFixed(1)} Mbps{" "}
            {j.eta != null ? " · " + formatEta(j.eta) : ""}
          </span>
        )}
      </div>
      {!!j.resumedBytes && (
        <p>{formatBytes(j.resumedBytes)} reaproveitados da tentativa anterior.</p>
      )}
      {(j.engine || j.protocol || !!j.activeConnections || !!j.peakMemoryBytes) && (
        <div className="rs-telemetry-grid">
          {j.engine && (
            <span>
              Motor <b>{j.engine}</b>
            </span>
          )}
          {j.protocol && (
            <span>
              Protocolo <b>{j.protocol}</b>
            </span>
          )}
          <span>
            Conexões ativas <b>{j.activeConnections ?? 0}</b>
          </span>
          <span>
            Memória buffers{" "}
            <b>
              {formatBytes(j.bufferMemoryBytes ?? 0)}
              {j.peakMemoryBytes ? ` (pico ${formatBytes(j.peakMemoryBytes)})` : ""}
            </b>
          </span>
          <span>
            Retentativas / 429{" "}
            <b>
              {j.retries ?? 0} / {j.rateLimitHits ?? 0}
            </b>
          </span>
          <span>
            Saturação <b>{j.saturated ? "Atingida" : "Em ajuste"}</b>
          </span>
        </div>
      )}
      <SpeedChart samples={j.speedSamples} />
      {!!j.elapsedSeconds && !j.cloudOnly && (
        <div className="rs-rates">
          <span>
            Tempo total <b>{j.elapsedSeconds.toFixed(1)} s</b>
          </span>
          <span title="Inclui preparação e verificação">
            Média <b>{mbits(transferred / j.elapsedSeconds)}</b>
          </span>
          <span>
            Pico observado <b>{mbits(j.peakSpeed || 0)}</b>
          </span>
        </div>
      )}
      <p role="status" className={j.status === "failed" ? "rs-warning" : ""}>
        {j.detail}
      </p>
    </section>
  );
}
