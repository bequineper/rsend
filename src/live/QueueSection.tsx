import {
  ArrowDown,
  ArrowUp,
  ListOrdered,
  Pause,
  Play,
  RotateCcw,
  Trash2,
  X,
} from "lucide-react";
import {
  checkBatchEligibility,
  formatRequestPaths,
  type QueueItem,
  type QueueItemStatus,
} from "./queue";

const STATUS_LABELS: Record<QueueItemStatus, string> = {
  queued: "Na fila",
  running: "Em andamento",
  done: "Concluído",
  failed: "Erro",
  canceled: "Cancelado",
  interrupted: "Interrompido",
};

interface QueueSectionProps {
  items: QueueItem[];
  pauseAfterBatch: boolean;
  queueActiveId: string | null;
  queueAutoAdvance: boolean;
  queueWasPaused: boolean;
  queueNotice: string;
  locked: boolean;
  busy: boolean;
  macRoot: string;
  cloudDrive: string;
  availableDrives: string[];
  onTogglePauseAfterBatch: (value: boolean) => void;
  onRequestStartQueue: () => void;
  onRequestReprocess: (item: QueueItem) => void;
  onMoveItem: (id: string, direction: -1 | 1) => void;
  onRemoveItem: (id: string) => void;
  onClearCompleted: () => void;
  onPickMacRoot: () => void;
  onSelectDrive: (drive: string) => void;
  onDismissNotice: () => void;
}

export function QueueSection({
  items,
  pauseAfterBatch,
  queueActiveId,
  queueAutoAdvance,
  queueWasPaused,
  queueNotice,
  locked,
  busy,
  macRoot,
  cloudDrive,
  availableDrives,
  onTogglePauseAfterBatch,
  onRequestStartQueue,
  onRequestReprocess,
  onMoveItem,
  onRemoveItem,
  onClearCompleted,
  onPickMacRoot,
  onSelectDrive,
  onDismissNotice,
}: QueueSectionProps) {
  const queuedItems = items.filter((item) => item.status === "queued");
  const doneCount = items.filter((item) => item.status === "done").length;
  const nextQueued = queuedItems[0];
  const nextEligibility = nextQueued
    ? checkBatchEligibility(
        nextQueued.request,
        macRoot,
        cloudDrive,
        availableDrives,
      )
    : null;

  return (
    <section className="rs-card rs-queue" aria-label="Fila de transferências">
      <div className="rs-line">
        <ListOrdered size={17} />
        <h2>Fila sequencial</h2>
        <span className="rs-qsummary">
          {queuedItems.length} na fila · {doneCount} concluído(s)
        </span>
        <div className="rs-line rs-right">
          {doneCount > 0 && !queueActiveId && (
            <button
              className="rs-secondary"
              disabled={busy}
              onClick={onClearCompleted}
            >
              Limpar concluídos
            </button>
          )}
          {queueActiveId && queueAutoAdvance ? (
            pauseAfterBatch ? (
              <span className="rs-qbadge rs-qbadge-interrupted">
                Pausará após este lote
              </span>
            ) : (
              <button
                className="rs-secondary"
                onClick={() => onTogglePauseAfterBatch(true)}
              >
                <Pause size={13} />
                Pausar após este lote
              </button>
            )
          ) : (
            <button
              className="rs-action"
              disabled={
                locked || queuedItems.length === 0 || !nextEligibility?.ok
              }
              onClick={onRequestStartQueue}
            >
              <Play size={13} />
              {queueWasPaused && queuedItems.length > 0
                ? "Retomar fila"
                : "Iniciar fila"}
            </button>
          )}
        </div>
      </div>

      <div className="rs-line rs-qoptions">
        <label className="rs-qcheck">
          <input
            type="checkbox"
            checked={pauseAfterBatch}
            onChange={(e) => onTogglePauseAfterBatch(e.target.checked)}
          />
          Pausar após cada lote
        </label>
        <span className="rs-note">
          Execução explícita · Um lote por vez · Para em erro ou cancelamento
        </span>
      </div>

      {queueNotice && (
        <div className="rs-qnotice" role="status">
          <span>{queueNotice}</span>
          <button title="Fechar aviso da fila" onClick={onDismissNotice}>
            <X size={14} />
          </button>
        </div>
      )}

      {nextQueued && nextEligibility && !nextEligibility.ok && (
        <div className="rs-warning rs-qalert" role="alert">
          <span>{nextEligibility.reason}</span>
          <div className="rs-line">
            {nextEligibility.needsMacRoot && (
              <button
                className="rs-secondary"
                disabled={locked || busy}
                onClick={onPickMacRoot}
              >
                Escolher pasta
              </button>
            )}
            {nextEligibility.needsRemoteSelect && (
              <button
                className="rs-secondary"
                disabled={locked || busy}
                onClick={() => onSelectDrive(nextQueued.request.drive)}
              >
                Selecionar {nextQueued.request.drive}
              </button>
            )}
          </div>
        </div>
      )}

      {items.length === 0 ? (
        <p>
          Nenhum lote na fila. No Explorador, selecione itens, clique em Enviar
          ou Baixar e escolha <strong>Adicionar à fila</strong>.
        </p>
      ) : (
        <div className="rs-qlist">
          {items.map((item, index) => {
            const { source, destination } = formatRequestPaths(item.request);
            const eligibility = checkBatchEligibility(
              item.request,
              macRoot,
              cloudDrive,
              availableDrives,
            );
            const isRunning = item.status === "running";
            const canReprocess =
              item.status === "failed" ||
              item.status === "canceled" ||
              item.status === "interrupted";
            const canMoveUp =
              !busy &&
              !isRunning &&
              index > 0 &&
              items[index - 1].status !== "running";
            const canMoveDown =
              !busy &&
              !isRunning &&
              index < items.length - 1 &&
              items[index + 1].status !== "running";

            return (
              <article key={item.id} className="rs-qitem">
                <div className="rs-line">
                  <strong className="rs-qorder">#{index + 1}</strong>
                  <span className={`rs-qbadge rs-qbadge-${item.status}`}>
                    {STATUS_LABELS[item.status]}
                  </span>
                  <span className="rs-qdir">
                    {item.request.upload ? "Enviar" : "Baixar"}
                  </span>
                  <span className="rs-qmeta">
                    {item.request.tuning ? "Avançado · " : ""}
                    {item.request.parallel} simultâneos ·{" "}
                    {item.request.mbps
                      ? item.request.mbps + " Mbps"
                      : "Sem limite"}
                  </span>
                  <div className="rs-line rs-right">
                    <button
                      className="rs-icon"
                      aria-label={`Subir lote ${index + 1}`}
                      title="Subir na fila"
                      disabled={!canMoveUp}
                      onClick={() => onMoveItem(item.id, -1)}
                    >
                      <ArrowUp size={13} />
                    </button>
                    <button
                      className="rs-icon"
                      aria-label={`Descer lote ${index + 1}`}
                      title="Descer na fila"
                      disabled={!canMoveDown}
                      onClick={() => onMoveItem(item.id, 1)}
                    >
                      <ArrowDown size={13} />
                    </button>
                    {canReprocess && (
                      <button
                        className="rs-secondary"
                        disabled={locked || !eligibility.ok}
                        title={
                          eligibility.ok
                            ? "Retomar manualmente com rclone --checksum --immutable"
                            : eligibility.reason
                        }
                        onClick={() => onRequestReprocess(item)}
                      >
                        <RotateCcw size={13} />
                        Reprocessar
                      </button>
                    )}
                    <button
                      className="rs-icon"
                      aria-label={`Remover lote ${index + 1}`}
                      title="Remover da fila"
                      disabled={busy || isRunning}
                      onClick={() => onRemoveItem(item.id)}
                    >
                      <Trash2 size={13} />
                    </button>
                  </div>
                </div>

                <div className="rs-qpaths">
                  <span>
                    {source} → {destination}
                  </span>
                </div>
                <div className="rs-qnames">
                  Itens ({item.request.names.length}):{" "}
                  {item.request.names.join(", ")}
                </div>
                <div className="rs-qorigin">
                  Raiz Mac: {item.request.root} · Remote: {item.request.drive}
                </div>

                {item.detail && (
                  <p
                    className={
                      item.status === "failed" || item.status === "interrupted"
                        ? "rs-qdetail rs-qdetail-warn"
                        : "rs-qdetail"
                    }
                  >
                    {item.detail}
                  </p>
                )}

                {canReprocess && !eligibility.ok && (
                  <div className="rs-qinline-warn">
                    <span>{eligibility.reason}</span>
                    {eligibility.needsMacRoot && (
                      <button
                        className="rs-link"
                        disabled={locked || busy}
                        onClick={onPickMacRoot}
                      >
                        Escolher pasta
                      </button>
                    )}
                    {eligibility.needsRemoteSelect && (
                      <button
                        className="rs-link"
                        disabled={locked || busy}
                        onClick={() => onSelectDrive(item.request.drive)}
                      >
                        Selecionar {item.request.drive}
                      </button>
                    )}
                  </div>
                )}
              </article>
            );
          })}
        </div>
      )}
    </section>
  );
}

interface QueueConfirmModalProps {
  mode: "start-queue" | "reprocess";
  item: QueueItem;
  queuedItems: QueueItem[];
  pauseAfterBatch: boolean;
  queueWasPaused: boolean;
  busy: boolean;
  onCancel: () => void;
  onConfirm: () => void;
}

export function QueueConfirmModal({
  mode,
  item,
  queuedItems,
  pauseAfterBatch,
  queueWasPaused,
  busy,
  onCancel,
  onConfirm,
}: QueueConfirmModalProps) {
  const { source, destination } = formatRequestPaths(item.request);
  const following =
    mode === "start-queue"
      ? queuedItems.filter((entry) => entry.id !== item.id)
      : [];

  return (
    <div
      className="rs-shade"
      onKeyDown={(e) => {
        if (e.key === "Escape" && !busy) onCancel();
      }}
    >
      <section
        className="rs-card rs-confirm"
        role="dialog"
        aria-modal="true"
        aria-label="Confirmar execução da fila"
      >
        <h2>
          {mode === "reprocess"
            ? "Reprocessar lote com rclone?"
            : queueWasPaused
              ? "Retomar fila sequencial?"
              : "Iniciar fila sequencial?"}
        </h2>
        <div>
          <small>RAIZ MAC APROVADA E REMOTE</small>
          <p>
            {item.request.root} · {item.request.drive}
          </p>
        </div>
        <div>
          <small>DE</small>
          <p>{source}</p>
        </div>
        <div>
          <small>PARA</small>
          <p>{destination}</p>
        </div>
        <ul>
          {item.request.names.map((name) => (
            <li key={name}>{name}</li>
          ))}
        </ul>
        {following.length > 0 && (
          <div className="rs-qnext">
            <small>PRÓXIMOS LOTES ({following.length})</small>
            <ul>
              {following.map((entry) => {
                const paths = formatRequestPaths(entry.request);
                return (
                  <li key={entry.id}>
                    {paths.source} → {paths.destination} (
                    {entry.request.names.join(", ")})
                  </li>
                );
              })}
            </ul>
          </div>
        )}
        <p>
          {mode === "reprocess"
            ? "Com a retomada ativa, arquivos avulsos a partir de 64 MiB podem continuar do último byte salvo. O envio precisa de banda livre e de uma sessão válida no Google. O download precisa do MD5 no Drive e do parcial no Mac. Nos demais casos, o rclone compara arquivos com --checksum e --immutable."
            : `Execução sequencial de ${queuedItems.length} lote(s). ${
                pauseAfterBatch
                  ? "A fila pausará após cada lote."
                  : "Para automaticamente em caso de erro ou cancelamento."
              }`}
        </p>
        <div className="rs-line">
          <button
            className="rs-secondary"
            disabled={busy}
            autoFocus
            onClick={onCancel}
          >
            Voltar
          </button>
          <button
            className="rs-action rs-right"
            disabled={busy}
            onClick={onConfirm}
          >
            {mode === "reprocess"
              ? "Confirmar reprocessamento"
              : queueWasPaused
                ? "Confirmar retomada"
                : "Confirmar início"}
          </button>
        </div>
      </section>
    </div>
  );
}
