import { revealItemInDir } from "@tauri-apps/plugin-opener";
import {
  ArrowLeftRight,
  CircleCheck,
  CircleX,
  Clock,
  FolderOpen,
  Gauge,
  History,
  RotateCcw,
  Trash2,
} from "lucide-react";
import { useMemo, useState, type ComponentProps } from "react";
import { formatBytes, formatEta, formatRate, formatRatePair } from "../utils/format";
import { QueueSection } from "./QueueSection";
import { SpeedChart } from "./SpeedChart";
import { supportsByteResume, type Job, type Request } from "./browser";
import type { HistoryRecord, HistoryStatus } from "./history";

export const perSecond = (bps: number) => formatRatePair(bps);

const isLocal = (p?: string) => !!p && p.startsWith("/");

const STATUS: Record<HistoryStatus, string> = {
  done: "Concluído",
  failed: "Com erro",
  canceled: "Cancelado",
  saved: "Guardado",
};
const BADGE: Record<HistoryStatus, string> = {
  done: "rs-qbadge rs-qbadge-done",
  failed: "rs-qbadge rs-qbadge-failed",
  canceled: "rs-qbadge rs-qbadge-canceled",
  saved: "rs-qbadge rs-qbadge-interrupted",
};

function FinderButton({ path, label }: { path?: string; label: string }) {
  const [failed, setFailed] = useState(false);
  if (!isLocal(path) || !path) return null;
  return (
    <button
      className="rs-link"
      title={path}
      onClick={() =>
        void revealItemInDir(path)
          .then(() => setFailed(false))
          .catch(() => setFailed(true))
      }
    >
      <FolderOpen size={13} /> {failed ? "Pasta não encontrada" : label}
    </button>
  );
}

function Progress({ job: j, cancel, keep }: { job: Job; cancel?: () => void; keep?: () => void }) {
  const percent = j.total > 0 ? Math.min(100, Math.floor((100 * j.bytes) / j.total)) : 0;
  const done = j.status === "done";
  const transferred = Math.max(0, j.completedBytes + j.bytes - (j.resumedBytes ?? 0));
  const average = j.elapsedSeconds ? transferred / j.elapsedSeconds : 0;
  const title = j.active
    ? "Em andamento"
    : done
      ? "Concluído"
      : j.status === "failed"
        ? "Erro na cópia"
        : j.status === "saved" ? "Guardado na fila" : "Cancelado";
  return (
    <section
      className={"rs-card rs-now" + (j.active ? " rs-now-active" : "")}
      aria-label="Transferência atual"
    >
      <div className="rs-line">
        {done ? (
          <CircleCheck size={17} />
        ) : j.status === "failed" ? (
          <CircleX size={17} />
        ) : (
          <ArrowLeftRight size={17} />
        )}
        <h2>{title}</h2>
        {j.active && cancel && (
          <div className="rs-line rs-right">
            {keep && <button className="rs-secondary" onClick={keep}>Interromper e guardar</button>}
            <button className="rs-secondary" onClick={cancel}>Cancelar cópia</button>
          </div>
        )}
      </div>
      {j.active && keep && (
        <p className="rs-note">Ao guardar, o lote fica na fila para reprocessar depois. Arquivos incompletos podem recomeçar.</p>
      )}
      <p className="rs-route">
        <span title={j.source}>{j.source || "—"}</span>
        <span aria-hidden="true">→</span>
        <span title={j.destination}>{j.destination || "—"}</span>
      </p>
      <strong>
        {j.groups > 0 && `Grupo ${j.group} de ${j.groups} · `}
        {j.label}
      </strong>
      <progress
        aria-label="Progresso da transferência"
        value={done ? 100 : j.total ? percent : !j.active ? 0 : undefined}
        max={100}
      />
      <div className="rs-line rs-now-line">
        <span>
          {formatBytes(transferred)} de {j.total ? formatBytes(j.total) : "?"} ·{" "}
          {j.completedFiles + j.files} arquivo(s)
        </span>
        {j.active && (
          <span className="rs-right rs-live-rate">
            {j.total ? percent + "% · " : ""}
            {j.speed > 0 ? formatRate(j.speed) : "Calculando…"}
            {j.eta != null ? " · " + formatEta(j.eta) : ""}
          </span>
        )}
      </div>
      <div className="rs-rates">
        <span>
          Velocidade{" "}
          <b>
            {j.active ? (j.speed > 0 ? perSecond(j.speed) : "Calculando…") : "—"}
          </b>
        </span>
        {!!j.elapsedSeconds && (
          <>
            <span>
              Tempo <b>{j.elapsedSeconds.toFixed(1)} s</b>
            </span>
            <span>
              Média{" "}
              <b>{transferred > 0 && average > 0 ? perSecond(average) : "Sem amostra"}</b>
            </span>
            <span>
              Máxima{" "}
              <b>{j.peakSpeed && j.peakSpeed > 0 ? perSecond(j.peakSpeed) : "Sem amostra"}</b>
            </span>
          </>
        )}
      </div>
      {supportsByteResume(j.engine) && !!j.resumedBytes && (
        <p>{formatBytes(j.resumedBytes)} reaproveitados da tentativa anterior.</p>
      )}
      <div className="rs-line rs-now-actions">
        <FinderButton path={j.destination} label="Abrir destino no Finder" />
        <FinderButton path={j.source} label="Abrir origem no Finder" />
      </div>
      {!!(j.speedSamples?.length) && <SpeedChart samples={j.speedSamples} />}
      {j.engine || j.protocol ? (
        <details className="rs-tech">
          <summary>Detalhes técnicos</summary>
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
            {!!j.active && (
              <span>
                Conexões ativas <b>{j.activeConnections ?? 0}</b>
              </span>
            )}
            {!!j.peakMemoryBytes && (
              <span>
                Memória buffers{" "}
                <b>
                  {formatBytes(j.bufferMemoryBytes ?? 0)} (pico {formatBytes(j.peakMemoryBytes)})
                </b>
              </span>
            )}
            {!!j.active && (
              <span>
                Retentativas / 429{" "}
                <b>
                  {j.retries ?? 0} / {j.rateLimitHits ?? 0}
                </b>
              </span>
            )}
          </div>
        </details>
      ) : null}
      <p role="status" className={j.status === "failed" ? "rs-warning" : "rs-note"}>
        {j.detail}
      </p>
    </section>
  );
}

function HistoryItem({
  record,
  onRetry,
  locked,
}: {
  record: HistoryRecord;
  onRetry: (request: Request) => void;
  locked: boolean;
}) {
  const when = new Date(record.finishedAt);
  return (
    <article className="rs-hitem">
      <div className="rs-line">
        <span className={BADGE[record.status]}>{STATUS[record.status]}</span>
        <strong>{record.title}</strong>
        <span className="rs-hwhen rs-right" title={when.toLocaleString("pt-BR")}>
          <Clock size={12} />{" "}
          {when.toLocaleDateString("pt-BR", { day: "2-digit", month: "short" })} ·{" "}
          {when.toLocaleTimeString("pt-BR", { hour: "2-digit", minute: "2-digit" })}
        </span>
      </div>
      <div className="rs-route rs-small">
        <span title={record.source}>{record.source}</span>
        <span aria-hidden="true">→</span>
        <span title={record.destination}>{record.destination}</span>
      </div>
      {record.label && <div className="rs-hlabel">{record.label}</div>}
      <div className="rs-hstats">
        <span>
          <Gauge size={12} /> {formatBytes(record.transferredBytes)}
        </span>
        <span>{record.files} arquivo(s)</span>
        {!!record.elapsedSeconds && <span>{record.elapsedSeconds.toFixed(1)} s</span>}
        {!!record.averageBps && <span>Média {perSecond(record.averageBps)}</span>}
        {!!record.peakBps && <span>Máxima {perSecond(record.peakBps)}</span>}
      </div>
      {record.status !== "done" && record.detail && (
        <div className="rs-hdetail">{record.detail}</div>
      )}
      <div className="rs-line">
        <FinderButton path={record.destination} label="Abrir destino no Finder" />
        {record.request && (
          <button
            className="rs-link rs-right"
            disabled={locked}
            title="Repete o mesmo lote. Arquivos existentes são preservados."
            onClick={() => onRetry(record.request!)}
          >
            <RotateCcw size={13} /> Refazer lote
          </button>
        )}
      </div>
    </article>
  );
}

type Filter = "all" | HistoryStatus;
const FILTERS: { id: Filter; label: string }[] = [
  { id: "all", label: "Todas" },
  { id: "done", label: "Concluídas" },
  { id: "failed", label: "Com erro" },
  { id: "canceled", label: "Canceladas" },
  { id: "saved", label: "Guardadas" },
];

interface Props {
  job?: Job;
  onCancel: () => void;
  onKeep?: () => void;
  onOpenExplorer: () => void;
  history: HistoryRecord[];
  onClearHistory: () => void;
  onRetry: (request: Request) => void;
  queue: ComponentProps<typeof QueueSection>;
}

export function Transfers({
  job,
  onCancel,
  onKeep,
  onOpenExplorer,
  history,
  onClearHistory,
  onRetry,
  queue,
}: Props) {
  const [filter, setFilter] = useState<Filter>("all");
  const [confirmClear, setConfirmClear] = useState(false);
  const [clearing, setClearing] = useState(false);
  const shown = useMemo(
    () => (filter === "all" ? history : history.filter((r) => r.status === filter)),
    [filter, history],
  );
  const counts = useMemo(() => {
    const c: Record<HistoryStatus, number> = { done: 0, failed: 0, canceled: 0, saved: 0 };
    for (const r of history) c[r.status] += 1;
    return c;
  }, [history]);
  const queueLive = queue.items.filter((i) => i.status === "queued" || i.status === "running");
  const queueTotal = queueLive.length + (job?.active && !queue.queueActiveId ? 1 : 0);
  const batches = queue.items.filter((i) => i.status !== "interrupted");
  const batchesDone = batches.filter(
    (i) => i.status === "done" || i.status === "failed" || i.status === "canceled",
  ).length;
  const globalPct = batches.length ? Math.round((100 * batchesDone) / batches.length) : 0;
  const locked = queue.locked;
  const empty = !job && !queue.items.length && !history.length;

  return (
    <div className="rs-transfers">
      {empty ? (
        <section className="rs-card rs-empty rs-first">
          <ArrowLeftRight size={28} />
          <strong>Nenhuma transferência ainda</strong>
          <p>
            Escolha o que enviar ou baixar no Explorador. Cada cópia aparece aqui com
            progresso, velocidade e histórico.
          </p>
          <button className="rs-secondary" onClick={onOpenExplorer}>
            Abrir explorador
          </button>
        </section>
      ) : (
        <div className="rs-transfers-top">
          {job ? (
            <Progress job={job} keep={onKeep} cancel={job.active ? onCancel : undefined} />
          ) : (
            <section className="rs-card rs-empty" aria-label="Transferência atual">
              <strong>Nenhuma transferência em andamento</strong>
              <p>
                {queueLive.length
                  ? "Use Iniciar fila na fila sequencial para começar."
                  : "As próximas cópias aparecem aqui."}
              </p>
            </section>
          )}
          {!!queueTotal && (
            <div className="rs-card rs-global" aria-label="Resumo da fila">
              <div>
                <span>
                  {queueLive.some((i) => i.status === "running") || job?.active
                    ? "Transferindo lote"
                    : "Fila"}
                </span>
                <strong>
                  {queueLive.length} lote(s) na fila
                  {queue.pauseAfterBatch ? " · pausa entre lotes" : ""}
                </strong>
              </div>
              {batches.length > 0 && (
                <div className="rs-global-progress">
                  <progress aria-label="Progresso da fila" value={globalPct} max={100} />
                  <small>
                    {batchesDone} de {batches.length} lotes · {globalPct}%
                  </small>
                </div>
              )}
            </div>
          )}
        </div>
      )}
      {!empty && <QueueSection {...queue} />}
      {!empty && (
        <section className="rs-card rs-history" aria-label="Histórico de transferências">
          <div className="rs-line">
            <History size={17} />
            <h2>Histórico</h2>
            <div className="rs-right">
              {!!history.length && !confirmClear && (
                <button className="rs-link" onClick={() => setConfirmClear(true)}>
                  <Trash2 size={13} /> Limpar histórico
                </button>
              )}
            </div>
          </div>
          {confirmClear && (
            <div className="rs-qnotice" role="alertdialog" aria-label="Limpar histórico">
              <span>
                Remover {history.length} registro(s) do histórico? Os arquivos copiados não
                são apagados.
              </span>
              <div className="rs-line">
                <button className="rs-secondary" onClick={() => setConfirmClear(false)}>
                  Cancelar
                </button>
                <button
                  className="rs-secondary"
                  disabled={clearing}
                  onClick={() => {
                    setClearing(true);
                    onClearHistory();
                    setConfirmClear(false);
                    setClearing(false);
                  }}
                >
                  Limpar histórico
                </button>
              </div>
            </div>
          )}
          {history.length > 0 && (
            <div className="rs-filters" role="group" aria-label="Filtrar histórico">
              {FILTERS.map((f) => (
                <button
                  key={f.id}
                  aria-pressed={filter === f.id}
                  className={filter === f.id ? "active" : ""}
                  onClick={() => setFilter(f.id)}
                >
                  {f.label}
                  <span className="rs-count">
                    {f.id === "all" ? history.length : counts[f.id]}
                  </span>
                </button>
              ))}
            </div>
          )}
          {!history.length ? (
            <p className="rs-note">
              As transferências concluídas, canceladas e com erro ficam registradas aqui
              neste Mac.
            </p>
          ) : !shown.length ? (
            <p className="rs-note">Nenhum registro neste filtro.</p>
          ) : (
            <div className="rs-hlist">
              {shown.map((r) => (
                <HistoryItem key={r.id} record={r} onRetry={onRetry} locked={locked} />
              ))}
            </div>
          )}
        </section>
      )}
    </div>
  );
}
