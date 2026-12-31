import {
  AlertTriangle,
  CheckCircle2,
  Pause,
  Play,
  RotateCcw,
  ShieldCheck,
  X,
} from "lucide-react";
import { useAppStore } from "../store/useAppStore";
import type { TransferStatus } from "../types";
import { formatBytes, formatEta, formatSpeed } from "../utils/format";

const STATUS_LABEL: Record<TransferStatus, string> = {
  running: "Em andamento",
  queued: "Na fila",
  paused: "Pausado",
  completed: "Concluído",
  failed: "Falhou",
  canceled: "Cancelado",
};

export function TransfersScreen() {
  const { transfers, pauseTransfer, resumeTransfer, cancelTransfer, retryTransfer } =
    useAppStore();

  const totalBytes = transfers.reduce((acc, j) => acc + j.totalBytes, 0);
  const transferredBytes = transfers.reduce((acc, j) => acc + j.transferredBytes, 0);
  const globalPct = totalBytes > 0 ? Math.round((transferredBytes / totalBytes) * 100) : 0;
  const activeSpeedMbps = transfers
    .filter((j) => j.status === "running")
    .reduce((acc, j) => acc + j.speedMbps, 0);
  const speed = formatSpeed(activeSpeedMbps);

  return (
    <div className="flex h-full flex-col gap-4 overflow-hidden p-4">
      <div className="flex items-center justify-between">
        <div>
          <h1 className="text-sm font-semibold text-zinc-100">Fila de Transferências</h1>
          <p className="text-xs text-zinc-500">
            Simulação de fila e velocidades. Nenhum arquivo real é copiado ou verificado.
          </p>
        </div>

        <div className="tabular-nums flex items-center gap-4 rounded-md border border-[#232730] bg-[#111317] px-3 py-1.5 text-xs">
          <div>
            <span className="text-zinc-500">Velocidade Global: </span>
            <span className="font-semibold text-lime-400">{speed.mbs}</span>
            <span className="ml-1 text-zinc-500">({speed.mbps})</span>
          </div>
          <div className="h-3 w-px bg-[#232730]" />
          <div>
            <span className="text-zinc-500">Progresso Total: </span>
            <span className="font-semibold text-zinc-100">{globalPct}%</span>
          </div>
        </div>
      </div>

      {/* Global progress bar */}
      <div className="h-1.5 w-full overflow-hidden rounded-full bg-[#1a1d24]">
        <div
          className="h-full bg-lime-400 transition-all duration-300"
          style={{ width: `${globalPct}%` }}
        />
      </div>

      {/* Jobs list */}
      <div className="flex-1 space-y-2 overflow-y-auto pr-1">
        {transfers.map((job) => {
          const pct =
            job.totalBytes > 0
              ? Math.min(100, Math.round((job.transferredBytes / job.totalBytes) * 100))
              : job.status === "completed" ? 100 : 0;
          const jobSpeed = formatSpeed(job.speedMbps);

          return (
            <div
              key={job.id}
              className="rounded-lg border border-[#232730] bg-[#111317] p-3 transition-colors hover:border-[#2e3340]"
            >
              <div className="flex items-start justify-between gap-3">
                <div className="min-w-0 flex-1">
                  <div className="flex items-center gap-2">
                    <span className="truncate text-xs font-semibold text-zinc-100">
                      {job.name}
                    </span>
                    <span
                      className={`rounded px-1.5 py-0.5 text-[10px] font-medium ${
                        job.status === "running"
                          ? "bg-lime-400/15 text-lime-400"
                          : job.status === "completed"
                            ? "bg-emerald-500/15 text-emerald-400"
                            : job.status === "failed"
                              ? "bg-red-500/15 text-red-400"
                              : "bg-zinc-800 text-zinc-400"
                      }`}
                    >
                      {STATUS_LABEL[job.status]}
                    </span>
                    {job.integrityVerified && (
                      <span className="flex items-center gap-1 text-[10px] text-emerald-400">
                        <ShieldCheck size={12} /> Integridade OK
                      </span>
                    )}
                  </div>
                  <div className="mt-1 truncate text-[11px] text-zinc-500">
                    {job.sourcePath} → {job.destPath}
                  </div>
                </div>

                <div className="flex items-center gap-1">
                  {job.status === "running" && (
                    <button
                      onClick={() => pauseTransfer(job.id)}
                      title="Pausar"
                      className="rounded p-1.5 text-zinc-400 hover:bg-[#1c2028] hover:text-zinc-100"
                    >
                      <Pause size={14} />
                    </button>
                  )}
                  {(job.status === "paused" || job.status === "queued") && (
                    <button
                      onClick={() => resumeTransfer(job.id)}
                      title="Retomar"
                      className="rounded p-1.5 text-lime-400 hover:bg-[#1c2028]"
                    >
                      <Play size={14} />
                    </button>
                  )}
                  {(job.status === "failed" || job.status === "canceled") && (
                    <button
                      onClick={() => retryTransfer(job.id)}
                      title="Tentar novamente"
                      className="rounded p-1.5 text-lime-400 hover:bg-[#1c2028]"
                    >
                      <RotateCcw size={14} />
                    </button>
                  )}
                  {(job.status === "running" ||
                    job.status === "paused" ||
                    job.status === "queued") && (
                    <button
                      onClick={() => cancelTransfer(job.id)}
                      title="Cancelar"
                      className="rounded p-1.5 text-zinc-400 hover:bg-red-500/15 hover:text-red-400"
                    >
                      <X size={14} />
                    </button>
                  )}
                </div>
              </div>

              {/* Progress bar */}
              <div className="mt-2.5 h-1.5 w-full overflow-hidden rounded-full bg-[#1a1d24]">
                <div
                  className={`h-full transition-all duration-300 ${
                    job.status === "failed"
                      ? "bg-red-500"
                      : job.status === "completed"
                        ? "bg-emerald-500"
                        : "bg-lime-400"
                  }`}
                  style={{ width: `${pct}%` }}
                />
              </div>

              {/* Metrics */}
              <div className="tabular-nums mt-2 flex items-center justify-between text-[11px] text-zinc-500">
                <div className="flex items-center gap-3">
                  <span>
                    {formatBytes(job.transferredBytes)} / {formatBytes(job.totalBytes)} ({pct}%)
                  </span>
                  <span>
                    Arquivos: {job.filesProcessed}/{job.filesTotal}
                  </span>
                </div>
                <div className="flex items-center gap-3">
                  {job.status === "running" && (
                    <>
                      <span className="text-zinc-300">
                        {jobSpeed.mbs} ({jobSpeed.mbps})
                      </span>
                      <span>ETA: {formatEta(job.etaSeconds)}</span>
                    </>
                  )}
                  {job.status === "completed" && (
                    <span className="flex items-center gap-1 text-emerald-400">
                      <CheckCircle2 size={12} /> Finalizado
                    </span>
                  )}
                </div>
              </div>

              {job.errorMessage && (
                <div className="mt-2 flex items-center gap-1.5 rounded bg-red-500/10 px-2.5 py-1.5 text-[11px] text-red-400">
                  <AlertTriangle size={13} />
                  <span>{job.errorMessage}</span>
                </div>
              )}
            </div>
          );
        })}
      </div>
    </div>
  );
}
