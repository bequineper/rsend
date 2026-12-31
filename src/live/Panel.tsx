import {
  ArrowDown,
  ArrowLeft,
  ArrowRight,
  ArrowUp,
  ChevronLeft,
  ChevronRight,
  Cloud,
  File,
  FileVideo,
  Folder,
  FolderOpen,
  FolderPlus,
  HardDrive,
  RefreshCw,
  Search,
} from "lucide-react";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { formatBytes } from "../utils/format";
import type { Entry, Pane } from "./browser";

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
  /** Recebe os nomes soltos sobre este painel e, se houver, a pasta de destino. */
  onDrop?: (names: string[], source: string, folder?: string) => void;
  dropHint?: string;
  notice?: (text: string) => void;
  showHidden?: boolean;
  onToggleHidden?: () => void;
}

const FROM_MAC = "application/x-rsend-mac";
const FROM_DRIVE = "application/x-rsend-drive";
const PAGE = 200;
const isVideo = (name: string) => /\.(mov|mp4|mxf|braw|avi|mkv)$/i.test(name);

interface MenuItem {
  label: string;
  run?: () => void;
  disabled?: boolean;
  separator?: boolean;
}
function ContextMenu({
  x,
  y,
  items,
  close,
}: {
  x: number;
  y: number;
  items: MenuItem[];
  close: () => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState({ x, y });
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const r = el.getBoundingClientRect();
    setPos({
      x: Math.min(x, window.innerWidth - r.width - 8),
      y: Math.min(y, window.innerHeight - r.height - 8),
    });
    el.querySelector<HTMLButtonElement>("button:not([disabled])")?.focus();
  }, [x, y]);
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        close();
      }
    };
    window.addEventListener("keydown", key, true);
    return () => window.removeEventListener("keydown", key, true);
  }, [close]);
  return (
    <>
      <div
        className="rs-menu-backdrop"
        onMouseDown={close}
        onContextMenu={(e) => {
          e.preventDefault();
          close();
        }}
      />
      <div
        ref={ref}
        role="menu"
        className="rs-menu"
        style={{ left: pos.x, top: pos.y }}
      >
        {items.map((item, i) =>
          item.separator ? (
            <div key={"s" + i} className="rs-menu-sep" role="separator" />
          ) : (
            <button
              key={item.label}
              role="menuitem"
              disabled={item.disabled}
              onClick={() => {
                close();
                item.run?.();
              }}
            >
              {item.label}
            </button>
          ),
        )}
      </div>
    </>
  );
}

function NewFolder({
  title,
  create,
  close,
}: {
  title: string;
  create: (name: string) => Promise<void>;
  close: () => void;
}) {
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const invalid = !name.trim() || /[\\/]/.test(name) || name.trim().length > 200;
  return (
    <div
      className="rs-shade"
      onKeyDown={(e) => {
        if (e.key === "Escape" && !busy) close();
      }}
    >
      <form
        className="rs-card rs-confirm"
        role="dialog"
        aria-modal="true"
        aria-label="Nova pasta"
        onSubmit={(e) => {
          e.preventDefault();
          if (busy || invalid) return;
          setBusy(true);
          setError("");
          create(name.trim())
            .then(close)
            .catch((err) => setError(String(err)))
            .finally(() => setBusy(false));
        }}
      >
        <h2>Nova pasta</h2>
        <p>{title}</p>
        <label className="rs-login-label">
          Nome da pasta
          <input
            autoFocus
            required
            maxLength={200}
            value={name}
            disabled={busy}
            placeholder="Ex. Brutos Dia 01"
            autoComplete="off"
            onChange={(e) => setName(e.target.value)}
          />
        </label>
        {name && invalid && (
          <p role="alert">Use um nome sem / ou \.</p>
        )}
        {error && (
          <p role="alert" className="rs-warning">
            {error}
          </p>
        )}
        <p className="rs-note">
          Pastas existentes nunca são substituídas.
        </p>
        <div className="rs-line">
          <button
            type="button"
            className="rs-secondary"
            disabled={busy}
            onClick={close}
          >
            Cancelar
          </button>
          <button
            type="submit"
            className="rs-action rs-right"
            disabled={busy || invalid}
          >
            Criar pasta
          </button>
        </div>
      </form>
    </div>
  );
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
  onDrop,
  dropHint,
  notice,
  showHidden = false,
  onToggleHidden,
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
  const [menu, setMenu] = useState<{ x: number; y: number; items: MenuItem[] }>();
  const [folder, setFolder] = useState(false);
  const [dropFolder, setDropFolder] = useState<string | null>(null);
  const dropping = dropFolder !== null;
  const count = p.entries.length;
  const max = Math.max(0, Math.ceil(count / PAGE) - 1);
  const current = Math.min(page, max);
  const selected = new Set(p.selected);
  const rows = p.entries.slice(current * PAGE, current * PAGE + PAGE);
  const partialSize = p.selectedEntries.some((e) => e.IsDir || e.Size < 0);
  const selectedSize = p.selectedEntries.reduce(
    (sum, e) => sum + (e.IsDir || e.Size < 0 ? 0 : e.Size),
    0,
  );
  const rootName = cloud
    ? p.base || "Raiz"
    : p.base.split("/").filter(Boolean).pop() || "Raiz";
  const allSelected = !!count && p.entries.every((e) => selected.has(e.Name));

  const navigate = (parts: string[]) => {
    panel.current?.focus();
    setPage(0);
    p.navigate(parts);
  };
  const rowClick = (e: Entry, ev: React.MouseEvent) => {
    // O WebKit pode deixar o foco fora do painel após um clique no botão.
    if (ev.currentTarget instanceof HTMLButtonElement) ev.currentTarget.focus({ preventScroll: true });
    if (isDestination) {
      if (e.IsDir) navigate([...p.parts, e.Name]);
      return;
    }
    if (ev.shiftKey) {
      p.click(e.Name, { shift: true });
      return;
    }
    if (e.IsDir) {
      if (ev.metaKey || ev.ctrlKey) {
        p.click(e.Name, { toggle: true });
        return;
      }
      navigate([...p.parts, e.Name]);
      return;
    }
    p.click(e.Name, { toggle: !!(ev.metaKey || ev.ctrlKey) });
  };
  const selectOnly = (name: string) => {
    if (!selected.has(name)) p.select([name]);
  };
  const menuFor = (ev: React.MouseEvent, e?: Entry) => {
    ev.preventDefault();
    ev.stopPropagation();
    const items: MenuItem[] = [];
    if (e) {
      selectOnly(e.Name);
      if (e.IsDir) items.push({ label: "Abrir pasta", run: () => navigate([...p.parts, e.Name]) });
      items.push({
        label: selected.has(e.Name) || e.IsDir ? "Adicionar à seleção" : "Selecionar",
        run: () => p.select([...new Set([...p.selected, e.Name])]),
        disabled: p.selected.includes(e.Name),
      });
      if (p.selected.includes(e.Name) && p.selected.length > 1) {
        items.push({
          label: "Selecionar somente este",
          run: () => p.select([e.Name]),
        });
      }
      items.push({ label: "", separator: true });
    }
    items.push(
      {
        label: allSelected ? "Limpar seleção" : "Selecionar todos",
        run: () => (allSelected ? p.selectNone() : p.selectAll()),
        disabled: !count,
      },
      {
        label: "Nova pasta…",
        run: () => setFolder(true),
        disabled: locked,
      },
      { label: "Atualizar", run: p.refresh },
    );
    if (onToggleHidden) {
      items.push({
        label: showHidden ? "Ocultar arquivos de sistema" : "Mostrar arquivos ocultos",
        run: onToggleHidden,
      });
    }
    if (copy) {
      items.splice(2, 0, {
        label: cloud ? "Baixar para o Mac" : "Enviar para o Google Drive",
        run: copy,
        disabled: !canCopy,
      });
    }
    setMenu({ x: ev.clientX, y: ev.clientY, items });
  };
  const closeMenu = () => setMenu(undefined);
  const dragStart = (ev: React.DragEvent, e: Entry) => {
    const names = selected.has(e.Name) ? p.selected : [e.Name];
    ev.dataTransfer.setData(cloud ? FROM_DRIVE : FROM_MAC, JSON.stringify({ names, source: p.path }));
    ev.dataTransfer.effectAllowed = "copy";
  };
  const incoming = cloud ? FROM_MAC : FROM_DRIVE;
  const hasDrag = (ev: React.DragEvent) => canCopy && ev.dataTransfer.types.includes(incoming);
  const destinationFolder = (ev: React.DragEvent) =>
    ev.target instanceof Element
      ? ev.target.closest<HTMLElement>("[data-drop-folder]")?.dataset.dropFolder
      : undefined;
  const receiveDrop = (ev: React.DragEvent) => {
    setDropFolder(null);
    if (!onDrop || !hasDrag(ev)) return;
    ev.preventDefault();
    try {
      const { names, source } = JSON.parse(ev.dataTransfer.getData(incoming));
      if (typeof source !== "string" || !Array.isArray(names) || !names.length ||
          !names.every((n) => typeof n === "string" && n.length > 0)) return;
      onDrop(names, source, destinationFolder(ev));
    } catch {
      notice?.("Não foi possível ler a seleção. Arraste os itens novamente.");
    }
  };
  const create = async (name: string) => {
    await invoke<string>("create_folder", {
      root: cloud ? null : p.base,
      drive: cloud ? p.base : null,
      parts: p.parts,
      name,
    });
    p.refresh();
    notice?.(`Pasta “${name}” criada.`);
  };
  const panel = useRef<HTMLElement>(null);
  const searchBox = useRef<HTMLInputElement>(null);
  const crumbs = useRef<HTMLElement>(null);
  const pendingFocus = useRef<number | null>(null);
  const range = useRef<{ start: number; previous: string[] } | null>(null);

  useLayoutEffect(() => {
    setPage(0);
    range.current = null;
    pendingFocus.current = null;
    if (crumbs.current) crumbs.current.scrollLeft = crumbs.current.scrollWidth;
  }, [p.path, p.query, p.order, showHidden]);

  const focusItem = (index: number) => {
    const row = panel.current?.querySelector<HTMLElement>(`[data-entry-index="${index}"]`);
    (row?.querySelector("button") ?? row)?.focus();
  };
  useLayoutEffect(() => {
    if (pendingFocus.current === null) return;
    focusItem(pendingFocus.current);
    pendingFocus.current = null;
  }, [current]);

  const keyDown = (ev: React.KeyboardEvent) => {
    if (menu || folder || ev.nativeEvent.isComposing || ev.defaultPrevented) return;
    const target = ev.target as HTMLElement;
    const mod = ev.metaKey || ev.ctrlKey;
    const key = ev.key;
    const row = target.closest<HTMLElement>("[data-entry-index]");
    const index = row ? Number(row.dataset.entryIndex) : -1;
    const entry = p.entries[index];
    if (mod && key.toLowerCase() === "f" && searchBox.current) {
      ev.preventDefault();
      searchBox.current.focus();
      searchBox.current.select();
      return;
    }
    if (target === searchBox.current && key === "ArrowDown" && count && !mod && !ev.altKey) {
      ev.preventDefault();
      focusItem(current * PAGE);
      return;
    }
    if (target === searchBox.current && key === "Escape") {
      ev.preventDefault();
      p.search("");
      panel.current?.focus();
      return;
    }
    if (target.tagName === "SELECT" || target.tagName === "TEXTAREA" ||
        (target.tagName === "INPUT" && !row)) return;
    if (!ev.shiftKey) range.current = null;
    if (mod && key.toLowerCase() === "a" && !isDestination) {
      ev.preventDefault();
      p.selectAll();
    } else if (key === "Escape") {
      p.selectNone();
    } else if (ev.altKey && key === "ArrowLeft") {
      ev.preventDefault();
      panel.current?.focus();
      p.back();
    } else if (ev.altKey && key === "ArrowRight") {
      ev.preventDefault();
      panel.current?.focus();
      p.forward();
    } else if (mod && key === "ArrowUp") {
      ev.preventDefault();
      if (p.parts.length) {
        navigate(p.parts.slice(0, -1));
      }
    } else if (mod && ev.shiftKey && key.toLowerCase() === "n" && p.ready && !locked) {
      ev.preventDefault();
      setFolder(true);
    } else if (entry && (key === "Enter" || (mod && key === "ArrowDown"))) {
      ev.preventDefault();
      if (entry.IsDir) {
        navigate([...p.parts, entry.Name]);
      } else if (!isDestination && !ev.repeat) p.click(entry.Name, {});
    } else if (entry && key === " " && !isDestination) {
      ev.preventDefault();
      if (!ev.repeat) p.click(entry.Name, {});
    } else if (!mod && !ev.altKey && count &&
        ["ArrowUp", "ArrowDown", "Home", "End"].includes(key)) {
      ev.preventDefault();
      const next = key === "Home" ? 0 : key === "End" ? count - 1 :
        index < 0 ? current * PAGE : Math.max(0, Math.min(count - 1, index + (key === "ArrowDown" ? 1 : -1)));
      if (ev.shiftKey && !isDestination) {
        range.current ??= { start: index < 0 ? next : index, previous: p.selected };
        const { start, previous } = range.current;
        const names = p.visible.slice(Math.min(start, next), Math.max(start, next) + 1);
        p.select([...new Set([...previous, ...names])]);
      }
      if (Math.floor(next / PAGE) === current) focusItem(next);
      else {
        pendingFocus.current = next;
        setPage(Math.floor(next / PAGE));
      }
    }
  };
  const sortHeader = (field: "Name" | "Size" | "ModTime", label: string) => (
    <button
      key={field}
      aria-sort={
        p.order.field === field ? (p.order.reverse ? "descending" : "ascending") : "none"
      }
      onClick={() => {
        p.sort({ field, reverse: p.order.field === field && !p.order.reverse });
        setPage(0);
      }}
    >
      {label}
      {p.order.field === field &&
        (p.order.reverse ? <ArrowDown size={11} /> : <ArrowUp size={11} />)}
    </button>
  );

  return (
    <section
      className={
        "rs-panel" + (dropping && onDrop ? " rs-panel-dropping" : "")
      }
      ref={panel}
      tabIndex={0}
      onPointerDown={(event) => {
        range.current = null;
        if (menu || folder || !(event.target instanceof Element)) return;
        if (!event.target.closest("input, select, button, label")) panel.current?.focus({ preventScroll: true });
      }}
      aria-label={panelLabel}
      onKeyDown={keyDown}
      onDragOver={(e) => {
        if (!onDrop || !hasDrag(e)) return;
        e.preventDefault();
        e.dataTransfer.dropEffect = "copy";
        setDropFolder(destinationFolder(e) ?? "");
      }}
      onDragLeave={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget as Node)) setDropFolder(null);
      }}
      onDrop={receiveDrop}
    >
      {dropping && onDrop && (
        <div className="rs-drop-overlay" aria-hidden="true">
          {dropFolder ? `Solte para copiar em “${dropFolder}”` : dropHint ?? "Solte para copiar para esta pasta"}
        </div>
      )}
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
        <div className="rs-nav" role="group" aria-label="Navegação de pastas">
          <button
            className="rs-icon"
            aria-label="Voltar à pasta anterior"
            title="Voltar à pasta anterior (⌥←)"
            disabled={!p.canBack}
            onClick={p.back}
          >
            <ChevronLeft size={15} />
          </button>
          <button
            className="rs-icon"
            aria-label="Ir para a próxima pasta"
            title="Ir para a próxima pasta (⌥→)"
            disabled={!p.canForward}
            onClick={p.forward}
          >
            <ChevronRight size={15} />
          </button>
        </div>
        <button
          className="rs-icon"
          aria-label="Nova pasta"
          title="Nova pasta (⇧⌘N)"
          disabled={!p.base || locked}
          onClick={() => setFolder(true)}
        >
          <FolderPlus size={14} />
        </button>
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
                  ? "Conecte ao menos duas contas Google Drive para clonar entre Drives."
                  : "Selecione uma conta Google Drive para navegar."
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
              className="rs-icon"
              onClick={() => navigate(p.parts.slice(0, -1))}
              disabled={!p.parts.length}
              title="Subir um nível (⌘↑)"
              aria-label="Subir um nível"
            >
              <ArrowUp size={14} />
            </button>
            <nav ref={crumbs} className="rs-crumbs" aria-label="Caminho atual">
              <button onClick={() => navigate([])} title={p.path}>
                {rootName}
              </button>
              {p.parts.map((part, i) => (
                <span key={i}>
                  <span className="rs-crumb-sep">/</span>
                  <button
                    aria-current={i === p.parts.length - 1 ? "location" : undefined}
                    onClick={() => navigate(p.parts.slice(0, i + 1))}
                  >
                    {part}
                  </button>
                </span>
              ))}
            </nav>
            <label>
              <Search size={13} />
              <input
                ref={searchBox}
                aria-keyshortcuts="Meta+f Control+f"
                aria-label={searchLabel}
                value={p.query}
                placeholder="Buscar na pasta  ⌘F"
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
                checked={!!rows.length && rows.every((e) => selected.has(e.Name))}
                onChange={(e) => {
                  const next = new Set(p.selected);
                  for (const row of rows) {
                    if (e.target.checked) next.add(row.Name);
                    else next.delete(row.Name);
                  }
                  p.select([...next]);
                }}
              />
            )}
            {sortHeader("Name", "Nome")}
            {sortHeader("Size", "Tamanho")}
            {sortHeader("ModTime", "Data")}
          </div>
          <div
            className="rs-list"
            onContextMenu={(ev) => {
              if (ev.target === ev.currentTarget || (ev.target as HTMLElement).classList.contains("rs-empty")) menuFor(ev);
            }}
          >
            {p.error ? (
              <div className="rs-empty" role="alert">
                <strong>Não foi possível abrir esta pasta</strong>
                <p>{p.error}</p>
                <div className="rs-line">
                  {p.parts.length > 0 && (
                    <button className="rs-secondary" onClick={() => navigate([])}>
                      Voltar à raiz
                    </button>
                  )}
                  <button className="rs-secondary" onClick={p.refresh}>
                    Tentar de novo
                  </button>
                </div>
              </div>
            ) : !p.ready ? (
              <div className="rs-empty" role="status">
                <span className="rs-spinner" aria-hidden="true" />
                Carregando pasta…
              </div>
            ) : !count ? (
              <div className="rs-empty">
                <strong>{p.query ? "Nenhum resultado" : "Pasta vazia"}</strong>
                <p>
                  {p.query
                    ? `Nada com “${p.query}” nesta pasta.`
                    : isDestination
                      ? "Os itens copiados aparecerão aqui após a transferência."
                      : cloud
                        ? "Arraste arquivos do Mac para cá ou use Enviar."
                        : "Arraste arquivos do Drive para cá ou use Baixar."}
                </p>
                {!p.query && !locked && (
                  <button className="rs-secondary" onClick={() => setFolder(true)}>
                    Criar pasta
                  </button>
                )}
              </div>
            ) : (
              rows.map((e, i) => {
                const Icon = e.IsDir ? Folder : isVideo(e.Name) ? FileVideo : File;
                const chosen = !isDestination && selected.has(e.Name);
                return (
                  <div
                    key={e.Name}
                    className={
                      "rs-cols rs-item" +
                      (isDestination ? " rs-cols-nosel" : "") +
                      (chosen ? " chosen" : "") +
                      (dropFolder === e.Name && e.IsDir ? " rs-drop-target" : "")
                    }
                    onClick={(ev) => rowClick(e, ev)}
                    onContextMenu={(ev) => menuFor(ev, e)}
                    data-entry-index={current * PAGE + i}
                    tabIndex={-1}
                    data-drop-folder={e.IsDir ? e.Name : undefined}
                    draggable={!!onDrop && canCopy}
                    onDragStart={(ev) => dragStart(ev, e)}
                  >
                    {!isDestination && (
                      <input
                        aria-label={"Selecionar " + e.Name}
                        type="checkbox"
                        checked={chosen}
                        onChange={() => p.click(e.Name, {})}
                        onClick={(ev) => ev.stopPropagation()}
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
                        tabIndex={0}
                        onClick={(ev) => {
                          ev.stopPropagation();
                          rowClick(e, ev);
                        }}
                      >
                        <Icon
                          size={16}
                          className={e.IsDir ? "text-lime-400" : "text-zinc-400"}
                        />
                        <span>{e.Name}</span>
                        {e.IsDir && <ChevronRight size={12} />}
                      </button>
                    )}
                    <span>{e.IsDir || e.Size < 0 ? "—" : formatBytes(e.Size)}</span>
                    <span>
                      {e.ModTime ? new Date(e.ModTime).toLocaleDateString("pt-BR") : "—"}
                    </span>
                  </div>
                );
              })
            )}
          </div>
          <footer>
            <span>
              {count} {count === 1 ? "item" : "itens"}
              {isDestination
                ? " · Pasta de destino"
                : p.selected.length
                  ? ` · ${p.selected.length} selecionado${p.selected.length === 1 ? "" : "s"}${
                      selectedSize || !partialSize ? " · " + formatBytes(selectedSize) + (partialSize ? " parcial" : "") : ""
                    }`
                  : " · nada selecionado"}
            </span>
            {!isDestination && !!p.selected.length && (
              <button className="rs-link" onClick={p.selectNone}>
                Limpar
              </button>
            )}
            {onToggleHidden && (p.hiddenCount > 0 || showHidden) && (
              <button
                className="rs-link"
                onClick={onToggleHidden}
                title="Altera apenas a exibição no Explorador. O conteúdo de pastas copiadas não é modificado."
              >
                {showHidden
                  ? "Ocultar arquivos de sistema"
                  : `${p.hiddenCount} oculto(s) · Mostrar`}
              </button>
            )}
            {max > 0 && (
              <span className="rs-pager">
                <button
                  aria-label="Página anterior"
                  disabled={!current}
                  onClick={() => setPage(current - 1)}
                >
                  ‹
                </button>
                {current + 1}/{max + 1}
                <button
                  aria-label="Próxima página"
                  disabled={current === max}
                  onClick={() => setPage(current + 1)}
                >
                  ›
                </button>
              </span>
            )}
          </footer>
        </>
      )}
      {menu && (
        <ContextMenu x={menu.x} y={menu.y} items={menu.items} close={closeMenu} />
      )}
      {folder && (
        <NewFolder
          title={
            p.path +
            (cloud ? " · Google Drive" : " · Mac")
          }
          create={create}
          close={() => setFolder(false)}
        />
      )}
    </section>
  );
}
