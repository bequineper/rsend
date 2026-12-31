import { defaults, limits, type Preferences, type Tuning } from "./tuning";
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
            O RSend ajusta os buffers e as conexões ao lote. Para um download
            individual a partir de 64 MiB com MD5, prioriza a retomada por byte.
            Para usar várias conexões nesse caso, desative a retomada no modo
            avançado.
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
            Priorizar retomada por byte em transferências individuais
          </label>
          <p>
            {t.resume
              ? "Um arquivo avulso de 64 MiB ou mais com MD5 usa uma conexão e mantém o parcial ao cancelar."
              : "O download paralelo recomeça do início após cancelamento. Parciais de sessões anteriores permanecem no disco."}{" "}
            O envio retomável usa a sessão do Google para arquivos avulsos a partir de 64 MiB, com banda livre e retomada ativa. O cancelamento aguarda a resposta do bloco em curso.
          </p>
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
