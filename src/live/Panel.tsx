import {
  ArrowDown,
  ArrowLeft,
  ArrowRight,
  ArrowUp,
  ChevronRight,
  Cloud,
  File,
  FileVideo,
  Folder,
  FolderOpen,
  HardDrive,
  RefreshCw,
  Search,
} from "lucide-react";
import { useState } from "react";
import { formatBytes } from "../utils/format";
import type { Pane } from "./browser";

interface Props {
  pane: Pane;
  drives?: string[];
  excludedDrive?: string;
  side?: "source" | "destination";
  actionLabel?: string;
  choose: () => void;
  copy?: () => void;
  locked: boolean;
  canCopy: boolean;
}
export function Panel({
  pane: p,
  drives,
  excludedDrive,
  side,
  actionLabel,
  choose,
  copy,
  locked,
  canCopy,
}: Props) {
  const cloud = !!drives;
  const isDestination = side === "destination";
  const panelLabel = !cloud
    ? "Neste Mac"
    : side === "source"
      ? "Google Drive de origem"
      : isDestination
        ? "Google Drive de destino"
        : "Google Drive";
  const selectLabel =
    side === "source"
      ? "Conexão de origem do Google Drive"
      : isDestination
        ? "Conexão de destino do Google Drive"
        : "Conexão do Google Drive";
  const searchLabel = !cloud
    ? "Buscar no Mac"
    : side === "source"
      ? "Buscar na origem"
      : isDestination
        ? "Buscar no destino"
        : "Buscar no Drive";
  const [page, setPage] = useState(0);
  const count = p.entries.length;
  const max = Math.max(0, Math.ceil(count / 200) - 1);
  const current = Math.min(page, max);
  const selected = new Set(p.selected);
  const rows = p.entries.slice(current * 200, current * 200 + 200);
  const toggle = (name: string) =>
    p.select(
      selected.has(name)
        ? p.selected.filter((n) => n !== name)
        : [...p.selected, name],
    );
  const navigate = (parts: string[]) => {
    setPage(0);
    p.navigate(parts);
  };
  return (
    <section className="rs-panel" aria-label={panelLabel}>
      <div className="rs-tools">
        {cloud ? <Cloud size={17} /> : <HardDrive size={17} />}
        {cloud ? (
          <select
            aria-label={selectLabel}
            value={p.base}
            disabled={locked || !drives.length}
            onChange={(e) => {
              p.choose(e.target.value);
              setPage(0);
            }}
          >
            <option value="">
              {side === "source"
                ? "Escolher Drive de origem"
                : isDestination
                  ? "Escolher Drive de destino"
                  : "Escolher Google Drive"}
            </option>
            {drives.map((d) => (
              <option key={d} value={d} disabled={d === excludedDrive}>
                {d === excludedDrive ? `${d} (em uso)` : d}
              </option>
            ))}
          </select>
        ) : (
          <button
            className="rs-location"
            title={p.base || "Escolher pasta"}
            onClick={choose}
            disabled={locked}
          >
            <span>{p.base.split("/").pop() || "Neste Mac"}</span>
            <FolderOpen size={15} />
          </button>
        )}
        <button
          className="rs-icon"
          title="Atualizar pasta"
          onClick={p.refresh}
          disabled={!p.base}
        >
          <RefreshCw size={14} />
        </button>
        {copy ? (
          <button
            className="rs-action"
            onClick={copy}
            disabled={!canCopy || !p.selected.length}
          >
            {actionLabel ? (
              <>
                {actionLabel}
                <ArrowRight size={14} />
              </>
            ) : cloud ? (
              <>
                <ArrowLeft size={14} />
                Baixar
              </>
            ) : (
              <>
                Enviar
                <ArrowRight size={14} />
              </>
            )}
          </button>
        ) : (
          <span className="rs-dest-tag">Destino</span>
        )}
      </div>
      {!p.base ? (
        <div className="rs-empty">
          {cloud ? <Cloud size={32} /> : <FolderOpen size={32} />}
          <strong>
            {!cloud
              ? "Escolha uma pasta do Mac"
              : side === "source"
                ? "Conecte o Drive de origem"
                : isDestination
                  ? "Conecte o Drive de destino"
                  : "Conecte o Google Drive"}
          </strong>
          <p>
            {cloud
              ? !drives.length
                ? "Nenhuma conexão Google Drive disponível. Confira as contas."
                : side && drives.length < 2
                  ? "Configure ao menos duas conexões Google Drive no rclone para clonar entre Drives."
                  : "Selecione uma conexão do rclone para navegar."
              : "Use uma pasta do computador ou de um SSD externo."}
          </p>
          <button className="rs-secondary" onClick={choose} disabled={locked}>
            {cloud ? "Ver contas" : "Escolher pasta"}
          </button>
        </div>
      ) : (
        <>
          <div className="rs-path" title={p.path}>
            <button
              onClick={() => navigate(p.parts.slice(0, -1))}
              disabled={!p.parts.length}
              title="Subir um nível"
            >
              <ArrowUp size={14} />
            </button>
            <button onClick={() => navigate([])}>Raiz</button>
            <span>{p.parts.length ? " / " + p.parts.join(" / ") : ""}</span>
            <label>
              <Search size={13} />
              <input
                aria-label={searchLabel}
                value={p.query}
                placeholder="Buscar na pasta"
                onChange={(e) => {
                  p.search(e.target.value);
                  p.select([]);
                  setPage(0);
                }}
              />
            </label>
          </div>
          <div
            className={
              "rs-cols rs-head" + (isDestination ? " rs-cols-nosel" : "")
            }
          >
            {!isDestination && (
              <input
                type="checkbox"
                aria-label="Selecionar itens desta página"
                disabled={!rows.length}
                checked={
                  !!rows.length && rows.every((e) => selected.has(e.Name))
                }
                onChange={(e) => {
                  for (const row of rows) {
                    if (e.target.checked) selected.add(row.Name);
                    else selected.delete(row.Name);
                  }
                  p.select([...selected]);
                }}
              />
            )}
            {(["Name", "Size", "ModTime"] as const).map((field, i) => (
              <button
                key={field}
                onClick={() => {
                  p.sort({
                    field,
                    reverse: p.order.field === field && !p.order.reverse,
                  });
                  setPage(0);
                }}
              >
                {["Nome", "Tamanho", "Data"][i]}
                {p.order.field === field &&
                  (p.order.reverse ? (
                    <ArrowDown size={11} />
                  ) : (
                    <ArrowUp size={11} />
                  ))}
              </button>
            ))}
          </div>
          <div className="rs-list">
            {p.error ? (
              <div className="rs-empty" role="alert">
                <p>{p.error}</p>
                <button className="rs-secondary" onClick={p.refresh}>
                  Tentar de novo
                </button>
              </div>
            ) : !p.ready ? (
              <div className="rs-empty">Carregando pasta…</div>
            ) : !count ? (
              <div className="rs-empty">
                {p.query ? "Nenhum resultado" : "Pasta vazia"}
              </div>
            ) : (
              rows.map((e) => {
                const Icon = e.IsDir
                  ? Folder
                  : /\.(mov|mp4|mxf|braw|avi|mkv)$/i.test(e.Name)
                    ? FileVideo
                    : File;
                return (
                  <div
                    key={e.Name}
                    className={
                      "rs-cols rs-item" +
                      (isDestination ? " rs-cols-nosel" : "") +
                      (!isDestination && selected.has(e.Name) ? " chosen" : "")
                    }
                  >
                    {!isDestination && (
                      <input
                        aria-label={"Selecionar " + e.Name}
                        type="checkbox"
                        checked={selected.has(e.Name)}
                        onChange={() => toggle(e.Name)}
                      />
                    )}
                    {isDestination && !e.IsDir ? (
                      <div className="rs-entry-label" title={e.Name}>
                        <Icon size={16} className="text-zinc-400" />
                        <span>{e.Name}</span>
                      </div>
                    ) : (
                      <button
                        title={e.Name}
                        onClick={() =>
                          e.IsDir
                            ? navigate([...p.parts, e.Name])
                            : toggle(e.Name)
                        }
                      >
                        <Icon
                          size={16}
                          className={
                            e.IsDir ? "text-lime-400" : "text-zinc-400"
                          }
                        />
                        <span>{e.Name}</span>
                        {e.IsDir && <ChevronRight size={12} />}
                      </button>
                    )}
                    <span>
                      {e.IsDir || e.Size < 0 ? "—" : formatBytes(e.Size)}
                    </span>
                    <span>
                      {e.ModTime
                        ? new Date(e.ModTime).toLocaleDateString("pt-BR")
                        : "—"}
                    </span>
                  </div>
                );
              })
            )}
          </div>
          <footer>
            {count} {count === 1 ? "item" : "itens"}
            {isDestination
              ? " · Pasta de destino"
              : ` · ${selected.size} selecionado(s)`}
            {max > 0 && (
              <>
                <button
                  disabled={!current}
                  onClick={() => setPage(current - 1)}
                >
                  ‹
                </button>
                {current + 1}/{max + 1}
                <button
                  disabled={current === max}
                  onClick={() => setPage(current + 1)}
                >
                  ›
                </button>
              </>
            )}
            {!isDestination && !!selected.size && (
              <button onClick={() => p.select([])}>Limpar</button>
            )}
          </footer>
        </>
      )}
    </section>
  );
}
