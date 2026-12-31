import {
  defaults,
  limits,
  type EngineKind,
  type HttpProtocol,
  type PerformanceMode,
  type Preferences,
  type Tuning,
} from "./tuning";
import type { EngineDiagnostics } from "./browser";
import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";
import { Gauge, ArrowUp, ArrowDown } from "lucide-react";

type ControlProps = {
  title: string;
  value: number;
  max: number;
  min?: number;
  unit?: string;
  set: (v: number) => void;
  power?: boolean;
};
function Control({
  title,
  value,
  max,
  min = 1,
  set,
  unit = "",
  power = false,
}: ControlProps) {
  const scale = power ? Math.log2 : (n: number) => n;
  return (
    <label className="rs-param">
      <span>{title}</span>
      <strong>{value === 0 ? "Livre" : value + unit}</strong>
      <input
        type="range"
        aria-label={title}
        min={scale(min)}
        max={scale(max)}
        value={scale(value)}
        aria-valuetext={value === 0 ? "Sem limite" : value + unit}
        onChange={(e) =>
          set(power ? 2 ** Number(e.target.value) : Number(e.target.value))
        }
      />
    </label>
  );
}
function Bandwidth({
  title,
  value,
  set,
}: {
  title: string;
  value: number;
  set: (v: number) => void;
}) {
  return (
    <label className="rs-band">
      {title}
      <input
        aria-label={title}
        type="number"
        min={0}
        max={10000}
        step={1}
        value={value || ""}
        placeholder="Livre"
        onChange={(e) =>
          set(Math.max(0, Math.min(10000, Math.floor(Number(e.target.value)))))
        }
      />{" "}
      Mbps
    </label>
  );
}
export function Performance({
  prefs: p,
  change,
}: {
  prefs: Preferences;
  change: (v: Preferences) => void;
}) {
  const t = p.tuning;
  const update = (patch: Partial<Preferences>) => change({ ...p, ...patch });
  const tune = (patch: Partial<Tuning>) =>
    update({ tuning: { ...t, ...patch } });
  const cap = limits(p);
  const currentMode: PerformanceMode = p.advanced
    ? "custom"
    : (t.mode ?? "automatic");
  const [diag, setDiag] = useState<EngineDiagnostics>();
  useEffect(() => {
    let active = true;
    invoke<EngineDiagnostics>("get_engine_diagnostics")
      .then((res) => {
        if (active) setDiag(res);
      })
      .catch(() => {
        /* Fora do runtime Tauri */
      });
    return () => {
      active = false;
    };
  }, []);

  function selectProfile(mode: Exclude<PerformanceMode, "custom">) {
    if (mode === "economic") {
      change({
        ...p,
        advanced: false,
        parallel: 4,
        downloads: 4,
        tuning: {
          ...t,
          mode: "economic",
          streams: 4,
          memory: 256,
          uploadChunk: 16,
          adaptive: true,
        },
      });
    } else if (mode === "max_performance") {
      change({
        ...p,
        advanced: false,
        parallel: 16,
        downloads: 16,
        tuning: {
          ...t,
          mode: "max_performance",
          streams: 16,
          memory: 512,
          uploadChunk: 64,
          adaptive: true,
        },
      });
    } else {
      change({
        ...p,
        advanced: false,
        parallel: 8,
        downloads: 8,
        tuning: {
          ...t,
          mode: "automatic",
          streams: 8,
          memory: 512,
          uploadChunk: 32,
          adaptive: true,
        },
      });
    }
  }
  return (
    <section className="rs-card rs-perf">
      <div className="rs-line">
        <Gauge size={18} />
        <h2>Desempenho</h2>
        <button className="rs-link rs-right" onClick={() => change(defaults)}>
          Restaurar padrões
        </button>
      </div>
      <div className="rs-mode-switch">
        <button
          className={!p.advanced ? "active" : ""}
          aria-pressed={!p.advanced}
          onClick={() => update({ advanced: false })}
        >
          Automático
        </button>
        <button
          className={p.advanced ? "active" : ""}
          aria-pressed={p.advanced}
          onClick={() => update({ advanced: true })}
        >
          Avançado
        </button>
      </div>
      {!p.advanced ? (
        <>
          <div className="rs-presets" role="group" aria-label="Perfil de desempenho">
            <button
              className={currentMode === "automatic" ? "rs-action" : "rs-secondary"}
              aria-pressed={currentMode === "automatic"}
              onClick={() => selectProfile("automatic")}
            >
              Automático (Recomendado)
            </button>
            <button
              className={
                currentMode === "max_performance" ? "rs-action" : "rs-secondary"
              }
              aria-pressed={currentMode === "max_performance"}
              onClick={() => selectProfile("max_performance")}
            >
              Desempenho Máximo
            </button>
            <button
              className={currentMode === "economic" ? "rs-action" : "rs-secondary"}
              aria-pressed={currentMode === "economic"}
              onClick={() => selectProfile("economic")}
            >
              Econômico (8 GB RAM)
            </button>
          </div>
          {diag && (
            <div className="rs-qnotice">
              <span>
                RAM detectada:{" "}
                {(diag.memory.totalBytes / 1024 ** 3).toFixed(1)} GiB · Orçamento
                seguro de buffers:{" "}
                {currentMode === "economic"
                  ? diag.economicBudgetMib
                  : currentMode === "max_performance"
                    ? diag.maxPerformanceBudgetMib
                    : diag.automaticBudgetMib}{" "}
                MiB
                {diag.rcloneVersion ? ` · rclone ${diag.rcloneVersion}` : ""}
              </span>
            </div>
          )}
          <Control
            title="Arquivos simultâneos"
            value={p.parallel}
            max={128}
            set={(parallel) => update({ parallel })}
          />
          <label className="rs-line">
            Limite de banda
            <select
              aria-label="Limite de banda"
              className="rs-right"
              value={p.mbps}
              onChange={(e) => update({ mbps: +e.target.value })}
            >
              {Array.from(
                new Set([
                  0,
                  10,
                  25,
                  50,
                  100,
                  200,
                  500,
                  1000,
                  2500,
                  5000,
                  10000,
                  p.mbps,
                ]),
              )
                .sort((a, b) => a - b)
                .map((v) => (
                  <option key={v} value={v}>
                    {v ? v + " Mbps" : "Sem limite"}
                  </option>
                ))}
            </select>
          </label>
          <p>
            O motor híbrido do RSend escolhe automaticamente entre o motor nativo
            Rust (downloads multi-stream com retomada e uploads com double-buffering
            + SHA-256 inline) e o rclone otimizado para lotes e pastas, respeitando
            o orçamento seguro de memória.
          </p>
        </>
      ) : (
        <>
          <div className="rs-presets">
            <button
              className="rs-secondary"
              onClick={() =>
                change({
                  ...defaults,
                  advanced: true,
                  parallel: 2,
                  downloads: 2,
                  tuning: {
                    ...defaults.tuning,
                    resume: false,
                    streams: 16,
                    uploadChunk: 64,
                  },
                })
              }
            >
              Vídeos grandes
            </button>
            <button
              className="rs-secondary"
              onClick={() =>
                change({
                  ...defaults,
                  advanced: true,
                  parallel: 64,
                  downloads: 64,
                  tuning: {
                    ...defaults.tuning,
                    streams: 1,
                    buffer: 2,
                    uploadChunk: 4,
                    memory: 512,
                    checkers: 8,
                  },
                })
              }
            >
              Muitos arquivos
            </button>
            <button
              className="rs-secondary"
              onClick={() =>
                change({
                  ...defaults,
                  advanced: true,
                  parallel: 4,
                  downloads: 4,
                  tuning: { ...defaults.tuning, retries: 5, resume: true },
                })
              }
            >
              Rede instável
            </button>
          </div>
          <p>
            Os perfis substituem os ajustes manuais e removem os limites de
            banda. Deixe o campo vazio para usar a banda disponível.
          </p>
          <div className="rs-perf-grid">
            <div>
              <h3>
                <ArrowUp size={15} /> Envio
              </h3>
              <Control
                title="Uploads simultâneos"
                value={p.parallel}
                max={128}
                set={(parallel) => update({ parallel })}
              />
              <Bandwidth
                title="Banda de envio"
                value={p.mbps}
                set={(mbps) => update({ mbps })}
              />
              <Control
                title="Bloco do Google Drive"
                min={1}
                max={128}
                unit=" MiB"
                power
                value={t.uploadChunk}
                set={(uploadChunk) => tune({ uploadChunk })}
              />
              <p>
                O Drive recebe os blocos de cada arquivo em sequência. Mais
                uploads simultâneos ajudam quando há vários arquivos.
              </p>
            </div>
            <div>
              <h3>
                <ArrowDown size={15} /> Download
              </h3>
              <Control
                title="Downloads simultâneos"
                value={p.downloads}
                max={128}
                set={(downloads) => update({ downloads })}
              />
              <Bandwidth
                title="Banda de download"
                value={p.downMbps}
                set={(downMbps) => update({ downMbps })}
              />
              <Control
                title="Conexões por arquivo"
                value={t.streams}
                max={32}
                set={(streams) => tune({ streams })}
              />
              <Control
                title="Bloco de download"
                value={t.downloadChunk}
                min={4}
                max={128}
                power
                unit=" MiB"
                set={(downloadChunk) => tune({ downloadChunk })}
              />
              <Control
                title="Paralelizar a partir de"
                value={t.cutoff}
                min={8}
                max={1024}
                power
                unit=" MiB"
                set={(cutoff) => tune({ cutoff })}
              />
            </div>
          </div>
          <label className="rs-line">
            <input
              type="checkbox"
              checked={t.resume}
              onChange={(e) => tune({ resume: e.target.checked })}
            />
            Priorizar retomada por byte (Legado ou Rust experimental)
          </label>
          <p>
            {t.resume
              ? "No motor nativo Rust, arquivos grandes avulsos no Drive mantêm retomada por mapa de intervalos mesmo em múltiplos fluxos e verificam SHA-256/MD5 antes de publicar."
              : "O download paralelo recomeça do início após cancelamento. Parciais de sessões anteriores permanecem no disco."}{" "}
            Automático, Puro e Otimizado usam rclone sem retomada própria por byte; selecione Legado ou Rust experimental para arquivos elegíveis. No Rust experimental, o envio retomável em pipeline usa double-buffering com cálculo de SHA-256 na primeira passagem e recuperação automática de sessões 308/410.
          </p>
          <div className="rs-perf-grid">
            <div>
              <h3>Motor e protocolo</h3>
              <label className="rs-line">
                Motor de transferência
                <select
                  aria-label="Motor de transferência"
                  className="rs-right"
                  value={t.engine ?? "auto"}
                  onChange={(e) =>
                    tune({ engine: e.target.value as EngineKind })
                  }
                >
                  <option value="auto">Automático (Rclone padrão)</option>
                  <option value="rclone_pure">Rclone Puro</option>
              <option value="native_rust">Motor Nativo Rust (experimental)</option>
                  <option value="rclone_optimized">rclone otimizado</option>
                  <option value="rclone_legacy">rclone legado (comparação)</option>
                </select>
              </label>
              <label className="rs-line">
                Protocolo HTTP
                <select
                  aria-label="Protocolo HTTP"
                  className="rs-right"
                  value={t.protocol ?? "http1_only"}
                  onChange={(e) =>
                    tune({ protocol: e.target.value as HttpProtocol })
                  }
                >
                  <option value="http1_only">HTTP/1.1 (Padrão Google Drive)</option>
                  <option value="http2_prior_knowledge">
                    HTTP/2 (Comparação A/B)
                  </option>
                  <option value="auto">Automático</option>
                </select>
              </label>
            </div>
            <div>
              <h3>Controle adaptativo</h3>
              <label className="rs-line">
                <input
                  type="checkbox"
                  checked={t.adaptive ?? true}
                  onChange={(e) => tune({ adaptive: e.target.checked })}
                />
                Ajuste adaptativo automático (EWMA + Hill Climbing + AIMD)
              </label>
              <p>
                Aumenta conexões apenas quando há ganho real &ge; 4%, detecta
                saturação e reduz carga automaticamente diante de HTTP 429, 5xx
                ou pressão de RAM.
              </p>
            </div>
          </div>
          <div className="rs-perf-grid">
            <div>
              <h3>Memória</h3>
              <Control
                title="Orçamento de buffers"
                min={128}
                max={8192}
                unit=" MiB"
                power
                value={t.memory}
                set={(memory) => tune({ memory })}
              />
              <Control
                title="Buffer por conexão"
                max={64}
                power
                unit=" MiB"
                value={t.buffer}
                set={(buffer) => tune({ buffer })}
              />
            </div>
            <div>
              <h3>Verificação e falhas</h3>
              <Control
                title="Verificações simultâneas"
                max={64}
                value={t.checkers}
                set={(checkers) => tune({ checkers })}
              />
              <Control
                title="Tentativas por grupo"
                max={10}
                value={t.retries}
                set={(retries) => tune({ retries })}
              />
              <label className="rs-line">
                <input
                  type="checkbox"
                  checked={t.fastList}
                  onChange={(e) => tune({ fastList: e.target.checked })}
                />
                Listagem rápida de pastas
              </label>
            </div>
          </div>
          <div className="rs-qnotice">
            Com todos os slots ocupados, até {cap.streams} conexão(ões) por
            download paralelo, buffer de {cap.downBuffer} MiB. Envio com blocos
            de até {cap.chunk} MiB e buffer de {cap.buffer} MiB.
          </div>
          <p>
            Até 128 fluxos de dados no lote. O orçamento limita buffers, não a
            memória total. Listagem rápida usa mais RAM e pode reduzir chamadas
            à API. Para clonagem entre Drives, vale apenas o limite de envios,
            até 16 arquivos.
          </p>
        </>
      )}
    </section>
  );
}
