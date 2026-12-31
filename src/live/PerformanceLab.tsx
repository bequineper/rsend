import { invoke } from "@tauri-apps/api/core";
import { Download, FlaskConical, Play, Square } from "lucide-react";
import { useEffect, useState } from "react";
import type { HttpProtocol } from "./tuning";

export interface LabScenarioResult {
  id: string;
  label: string;
  measurementClass: string;
  direction: string;
  engine: string;
  protocol: string;
  profileLabel: string;
  simulatedBandwidthMbps: number | null;
  simulatedPerStreamMbps: number | null;
  simulatedRttMs: number | null;
  sizeBytes: number;
  streamsRequested: number;
  maxStreamsUsed: number;
  chunkMib: number;
  adaptive: boolean;
  durationMs: number;
  goodputMbps: number;
  perceivedMbps: number;
  medianMbps: number;
  peakMbps: number;
  utilizationPct: number | null;
  ttfbMs: number | null;
  verifyMs: number;
  retries: number;
  rateLimitHits: number;
  peakMemoryMib: number;
  integrityOk: boolean;
  notes: string;
}

export interface LabReport {
  runId: number;
  createdUnixSecs: number;
  suite: "quick" | "full" | "custom";
  os: string;
  arch: string;
  totalRamGib: number;
  rcloneVersion: string | null;
  results: LabScenarioResult[];
  summary: string;
}

export interface LabStatus {
  active: boolean;
  step: number;
  totalSteps: number;
  currentLabel: string;
  error: string | null;
  currentResults: LabScenarioResult[];
  latestReport: LabReport | null;
  history: LabReport[];
}

function downloadBlob(filename: string, content: string, mime: string) {
  const blob = new Blob([content], { type: mime });
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = filename;
  document.body.appendChild(a);
  a.click();
  a.remove();
  URL.revokeObjectURL(url);
}

export function PerformanceLab() {
  const [status, setStatus] = useState<LabStatus>();
  const [consent, setConsent] = useState(false);
  const [showCustom, setShowCustom] = useState(false);
  const [customBw, setCustomBw] = useState(100);
  const [customPer, setCustomPer] = useState(20);
  const [customRtt, setCustomRtt] = useState(50);
  const [customSize, setCustomSize] = useState(16);
  const [customStreams, setCustomStreams] = useState(8);
  const [customChunk, setCustomChunk] = useState(4);
  const [customProto, setCustomProto] = useState<HttpProtocol>("http1_only");
  const [customDir, setCustomDir] = useState<"both" | "download" | "upload">("both");
  const [uiError, setUiError] = useState("");
  const [exportNotice, setExportNotice] = useState("");

  useEffect(() => {
    let mounted = true;
    let timer: number | undefined;
    async function poll() {
      try {
        const next = await invoke<LabStatus>("perf_lab_status");
        if (!mounted) return;
        setStatus(next);
        if (next.active) {
          timer = window.setTimeout(poll, 550);
        }
      } catch {
        // Fora do runtime Tauri (ex.: testes Vitest), permanece silencioso.
      }
    }
    void poll();
    return () => {
      mounted = false;
      if (timer) window.clearTimeout(timer);
    };
  }, [status?.active]);

  async function runSuite(suite: "quick" | "full" | "custom") {
    setUiError("");
    setExportNotice("");
    try {
      const next = await invoke<LabStatus>("start_perf_lab", {
        request: {
          suite,
          consent,
          ...(suite === "custom"
            ? {
                customBandwidthMbps: customBw,
                customPerStreamMbps: customPer,
                customRttMs: customRtt,
                customSizeMib: customSize,
                customStreams,
                customChunkMib: customChunk,
                customProtocol: customProto,
                customDirection: customDir,
              }
            : {}),
        },
      });
      setStatus(next);
    } catch (e) {
      setUiError(String(e));
    }
  }

  async function cancel() {
    try {
      await invoke("cancel_perf_lab");
    } catch (e) {
      setUiError(String(e));
    }
  }

  async function exportReport(format: "json" | "csv") {
    setUiError("");
    try {
      const data = await invoke<string>("export_perf_lab", { format });
      const ts = new Date().toISOString().slice(0, 19).replace(/[:T]/g, "-");
      downloadBlob(
        `rsend-perf-lab-${ts}.${format}`,
        data,
        format === "json" ? "application/json" : "text/csv;charset=utf-8",
      );
      setExportNotice(`Relatório sanitizado (${format.toUpperCase()}) exportado.`);
    } catch (e) {
      setUiError(String(e));
    }
  }

  const active = !!status?.active;
  const rows = active
    ? (status?.currentResults ?? [])
    : (status?.latestReport?.results ?? []);
  const pct =
    status && status.totalSteps > 0
      ? Math.min(100, Math.round((status.step / status.totalSteps) * 100))
      : 0;

  return (
    <section className="rs-card rs-lab" aria-label="Performance Lab">
      <div className="rs-line">
        <FlaskConical size={18} />
        <h2>Performance Lab</h2>
        <span className="rs-dest-tag rs-right">Ambiente sintético isolado</span>
      </div>
      <p>
        Execute testes reproduzíveis de velocidade, protocolos (HTTP/1.1 vs HTTP/2),
        controlador adaptativo e comparação rclone padrão vs otimizado usando apenas
        arquivos sintéticos temporários e servidor local em <code>127.0.0.1</code>.
        Nenhum arquivo pessoal ou conta real do Google Drive é acessado.
      </p>

      <label className="rs-qcheck">
        <input
          type="checkbox"
          checked={consent}
          disabled={active}
          onChange={(e) => setConsent(e.target.checked)}
        />
        Autorizo criar e remover arquivos sintéticos temporários neste computador para benchmark local
      </label>

      <div className="rs-presets">
        <button
          className="rs-action"
          disabled={!consent || active}
          onClick={() => void runSuite("quick")}
        >
          <Play size={14} /> Teste Rápido
        </button>
        <button
          className="rs-secondary"
          disabled={!consent || active}
          onClick={() => void runSuite("full")}
        >
          Teste Completo (50 Mbps–1 Gbps)
        </button>
        <button
          className="rs-secondary"
          disabled={active}
          onClick={() => setShowCustom((v) => !v)}
        >
          {showCustom ? "Ocultar Personalizado" : "Teste Personalizado"}
        </button>
        {active && (
          <button className="rs-secondary rs-right" onClick={() => void cancel()}>
            <Square size={13} /> Cancelar
          </button>
        )}
      </div>

      {showCustom && (
        <div className="rs-lab-custom">
          <label className="rs-band">
            Banda simulada
            <input
              aria-label="Banda simulada"
              type="number"
              min={10}
              max={2000}
              value={customBw}
              onChange={(e) => setCustomBw(Math.max(10, Number(e.target.value)))}
            />{" "}
            Mbps
          </label>
          <label className="rs-band">
            Teto por fluxo
            <input
              aria-label="Teto por fluxo"
              type="number"
              min={5}
              max={2000}
              value={customPer}
              onChange={(e) => setCustomPer(Math.max(5, Number(e.target.value)))}
            />{" "}
            Mbps
          </label>
          <label className="rs-band">
            Latência RTT
            <input
              aria-label="Latência RTT"
              type="number"
              min={0}
              max={500}
              value={customRtt}
              onChange={(e) => setCustomRtt(Math.max(0, Number(e.target.value)))}
            />{" "}
            ms
          </label>
          <label className="rs-band">
            Tamanho sintético
            <input
              aria-label="Tamanho sintético"
              type="number"
              min={1}
              max={128}
              value={customSize}
              onChange={(e) => setCustomSize(Math.max(1, Math.min(128, Number(e.target.value))))}
            />{" "}
            MiB
          </label>
          <label className="rs-band">
            Conexões
            <input
              aria-label="Conexões do teste"
              type="number"
              min={1}
              max={32}
              value={customStreams}
              onChange={(e) => setCustomStreams(Math.max(1, Math.min(32, Number(e.target.value))))}
            />
          </label>
          <label className="rs-band">
            Bloco
            <input
              aria-label="Bloco do teste"
              type="number"
              min={1}
              max={64}
              value={customChunk}
              onChange={(e) => setCustomChunk(Math.max(1, Math.min(64, Number(e.target.value))))}
            />{" "}
            MiB
          </label>
          <label className="rs-line">
            Protocolo
            <select
              aria-label="Protocolo do teste"
              className="rs-right"
              value={customProto}
              onChange={(e) => setCustomProto(e.target.value as HttpProtocol)}
            >
              <option value="http1_only">HTTP/1.1</option>
              <option value="http2_prior_knowledge">HTTP/2</option>
              <option value="auto">Automático</option>
            </select>
          </label>
          <label className="rs-line">
            Direção
            <select
              aria-label="Direção do teste"
              className="rs-right"
              value={customDir}
              onChange={(e) =>
                setCustomDir(e.target.value as "both" | "download" | "upload")
              }
            >
              <option value="both">Download e Upload</option>
              <option value="download">Somente Download</option>
              <option value="upload">Somente Upload</option>
            </select>
          </label>
          <button
            className="rs-action"
            disabled={!consent || active}
            onClick={() => void runSuite("custom")}
          >
            <Play size={14} /> Executar Personalizado
          </button>
        </div>
      )}

      {(uiError || status?.error) && (
        <div className="rs-warning" role="alert">
          {uiError || status?.error}
        </div>
      )}

      {active && status && (
        <div className="rs-qnext">
          <div className="rs-line">
            <strong>
              Etapa {status.step} de {status.totalSteps}
            </strong>
            <span className="rs-right">{pct}%</span>
          </div>
          <progress value={pct} max={100} />
          <span className="rs-note">{status.currentLabel}</span>
        </div>
      )}

      {status?.latestReport && !active && (
        <div className="rs-qnotice" role="status">
          <span>{status.latestReport.summary}</span>
          <div className="rs-line">
            <button
              className="rs-secondary"
              onClick={() => void exportReport("json")}
            >
              <Download size={13} /> Exportar JSON
            </button>
            <button
              className="rs-secondary"
              onClick={() => void exportReport("csv")}
            >
              <Download size={13} /> Exportar CSV
            </button>
          </div>
        </div>
      )}

      {exportNotice && <span className="rs-note">{exportNotice}</span>}

      {rows.length > 0 && (
        <div className="rs-lab-table-wrap">
          <table className="rs-lab-table">
            <thead>
              <tr>
                <th>Cenário</th>
                <th>Origem da medição</th>
                <th>Motor / Proto</th>
                <th>Goodput</th>
                <th>Percebido</th>
                <th>Uso</th>
                <th>Fluxos</th>
                <th>RAM pico</th>
                <th>Integridade</th>
              </tr>
            </thead>
            <tbody>
              {rows.map((r) => (
                <tr key={r.id}>
                  <td>{r.label}</td>
                  <td>
                    <span className="rs-qbadge rs-qbadge-queued">
                      {r.measurementClass}
                    </span>
                  </td>
                  <td>
                    {r.engine} · {r.protocol}
                  </td>
                  <td className="rs-num">{r.goodputMbps.toFixed(1)} Mbps</td>
                  <td className="rs-num">{r.perceivedMbps.toFixed(1)} Mbps</td>
                  <td className="rs-num">
                    {r.utilizationPct != null
                      ? `${r.utilizationPct.toFixed(0)}%`
                      : "—"}
                  </td>
                  <td className="rs-num">{r.maxStreamsUsed}</td>
                  <td className="rs-num">{r.peakMemoryMib.toFixed(1)} MiB</td>
                  <td>
                    <span
                      className={`rs-qbadge ${
                        r.integrityOk ? "rs-qbadge-done" : "rs-qbadge-failed"
                      }`}
                    >
                      {r.integrityOk ? "OK" : "Falha"}
                    </span>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </section>
  );
}
