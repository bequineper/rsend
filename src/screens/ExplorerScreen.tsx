import {
  ArrowLeft,
  ArrowRight,
  ArrowUpDown,
  ChevronRight,
  FileAudio,
  FileCode2,
  FileVideo,
  Folder,
  FolderOpen,
  LayoutGrid,
  List,
  Search,
} from "lucide-react";
import { pickLocalFolder } from "../ipc/tauriClient";
import { storageService } from "../services/storageService";
import { useAppStore } from "../store/useAppStore";
import type { FileItem, SortField } from "../types";
import { formatBytes } from "../utils/format";

function FileIcon({ item }: { item: FileItem }) {
  if (item.isFolder) return <Folder size={15} className="shrink-0 text-lime-400" />;
  if (item.kind === "wav") return <FileAudio size={15} className="shrink-0 text-amber-400" />;
  if (item.kind === "drp" || item.kind === "prproj")
    return <FileCode2 size={15} className="shrink-0 text-sky-400" />;
  return <FileVideo size={15} className="shrink-0 text-zinc-400" />;
}

function ExplorerPane({ side }: { side: "left" | "right" }) {
  const {
    accounts,
    leftPane,
    rightPane,
    updatePane,
    toggleSelectItem,
    setPaneSort,
    enqueueTransfer,
    setActiveTab,
  } = useAppStore();

  const pane = side === "left" ? leftPane : rightPane;
  const otherPane = side === "left" ? rightPane : leftPane;

  const rawItems = storageService.listFolder(pane.accountId, pane.currentFolderId);
  const items = storageService.sortAndFilter(
    rawItems,
    pane.searchQuery,
    pane.sortField,
    pane.sortDirection,
  );
  const breadcrumbs = storageService.getBreadcrumbs(pane.accountId, pane.currentFolderId);
  const selectedItems = items.filter((i) => pane.selectedIds.includes(i.id));
  const currentAccount = accounts.find((a) => a.id === pane.accountId);

  const handleTransferToOther = () => {
    if (selectedItems.length === 0) return;
    const isLocalSrc = currentAccount?.provider === "local";
    const otherAcc = accounts.find((a) => a.id === otherPane.accountId);
    const isLocalDest = otherAcc?.provider === "local";
    const direction =
      isLocalSrc && !isLocalDest
        ? "upload"
        : !isLocalSrc && isLocalDest
          ? "download"
          : !isLocalSrc && !isLocalDest
            ? "cloud-copy"
            : "local-copy";

    if (!currentAccount || !otherAcc) return;
    const folder = storageService.getBreadcrumbs(otherPane.accountId, otherPane.currentFolderId);
    const base = (isLocalDest ? otherPane.localBasePath ?? "" : "").replace(/\/+$/, "");
    const destDir = [base, ...folder.slice(1).map((part) => part.name)].join("/") || "/";
    const sourceBase = (isLocalSrc ? pane.localBasePath ?? "" : "").replace(/\/+$/, "");
    const selected = selectedItems.map((item) => ({ ...item, path: sourceBase + item.path }));
    enqueueTransfer(selected, pane.accountId, otherPane.accountId, direction, { destDir });
    updatePane(side, { selectedIds: [] });
    setActiveTab("transfers");
  };

  const handlePickLocal = async () => {
    const folder = await pickLocalFolder();
    if (folder) {
      updatePane(side, {
        localBasePath: folder, currentFolderId: "root", selectedIds: [], searchQuery: "",
      });
    }
  };

  const sortOptions: { field: SortField; label: string }[] = [
    { field: "name", label: "Nome" },
    { field: "size", label: "Tamanho" },
    { field: "kind", label: "Tipo" },
    { field: "date", label: "Data" },
  ];

  return (
    <div className="flex flex-1 flex-col overflow-hidden rounded-lg border border-[#232730] bg-[#111317]">
      {/* Pane Header */}
      <div className="flex items-center justify-between gap-2 border-b border-[#232730] bg-[#14171d] px-3 py-2">
        <div className="flex items-center gap-2">
          <span className="text-[10px] font-semibold uppercase tracking-wider text-zinc-500">
            {side === "left" ? "Origem" : "Destino"}
          </span>
          <select
            aria-label={side === "left" ? "Conta de origem" : "Conta de destino"}
            value={pane.accountId}
            onChange={(e) =>
              updatePane(side, {
                accountId: e.target.value,
                localBasePath: undefined, searchQuery: "",
                currentFolderId: "root",
                selectedIds: [],
              })
            }
            className="rounded border border-[#2a2f3a] bg-[#0d0f13] px-2 py-1 text-xs text-zinc-200 focus:border-lime-400 focus:outline-none"
          >
            {accounts.map((acc) => (
              <option key={acc.id} value={acc.id}>
                {acc.name}
              </option>
            ))}
          </select>
          {currentAccount?.provider === "local" && (
            <button
              onClick={handlePickLocal}
              title="Selecionar pasta local nativa"
              className="rounded border border-[#2a2f3a] bg-[#0d0f13] p-1 text-zinc-400 hover:border-lime-400/50 hover:text-lime-400"
            >
              <FolderOpen size={14} />
            </button>
          )}
        </div>

        <div className="flex items-center gap-1.5">
          <button
            onClick={() =>
              updatePane(side, { viewMode: pane.viewMode === "list" ? "grid" : "list" })
            }
            title={pane.viewMode === "list" ? "Visualização em grade" : "Visualização em lista"}
            className="rounded p-1 text-zinc-400 hover:bg-[#1f242d] hover:text-zinc-200"
          >
            {pane.viewMode === "list" ? <LayoutGrid size={14} /> : <List size={14} />}
          </button>
          <button
            onClick={handleTransferToOther}
            disabled={selectedItems.length === 0}
            className="flex items-center gap-1 rounded bg-lime-400 px-2.5 py-1 text-[11px] font-semibold text-black transition-opacity disabled:cursor-not-allowed disabled:opacity-35"
          >
            {side === "left" ? (
              <>
                <span>Enviar</span>
                <ArrowRight size={13} />
              </>
            ) : (
              <>
                <ArrowLeft size={13} />
                <span>Trazer</span>
              </>
            )}
          </button>
        </div>
      </div>

      {pane.localBasePath && (
        <div className="px-3 pt-2 text-[11px] text-amber-300">
          Simulação nesta pasta · arquivos fictícios, sem leitura ou gravação no disco.
        </div>
      )}
      {/* Breadcrumbs + Search */}
      <div className="flex items-center justify-between gap-2 border-b border-[#232730] px-3 py-1.5">
        <div className="flex items-center gap-1 overflow-x-auto text-xs">
          {breadcrumbs.map((crumb, idx) => (
            <div key={crumb.id} className="flex items-center gap-1">
              {idx > 0 && <ChevronRight size={12} className="text-zinc-600" />}
              <button
                onClick={() =>
                  updatePane(side, { currentFolderId: crumb.id, selectedIds: [] })
                }
                className={`rounded px-1.5 py-0.5 hover:bg-[#1a1e26] ${
                  idx === breadcrumbs.length - 1
                    ? "font-medium text-zinc-100"
                    : "text-zinc-400"
                }`}
              >
                {idx === 0 && pane.localBasePath ? pane.localBasePath : crumb.name}
              </button>
            </div>
          ))}
        </div>

        <div className="relative w-44 shrink-0">
          <Search size={12} className="absolute top-1/2 left-2 -translate-y-1/2 text-zinc-500" />
          <input
            type="text"
            value={pane.searchQuery}
            onChange={(e) => updatePane(side, { searchQuery: e.target.value })}
            placeholder="Buscar..."
            className="w-full rounded border border-[#232730] bg-[#0d0f13] py-1 pr-2 pl-6 text-xs text-zinc-200 placeholder-zinc-600 focus:border-lime-400 focus:outline-none"
          />
        </div>
      </div>

      {/* Sort Bar */}
      <div className="flex items-center justify-between border-b border-[#1c2028] bg-[#0f1115] px-3 py-1 text-[11px] text-zinc-500">
        <div className="flex items-center gap-3">
          {sortOptions.map((opt) => (
            <button
              key={opt.field}
              onClick={() => setPaneSort(side, opt.field)}
              className={`flex items-center gap-1 hover:text-zinc-200 ${
                pane.sortField === opt.field ? "font-medium text-lime-400" : ""
              }`}
            >
              <span>{opt.label}</span>
              {pane.sortField === opt.field && <ArrowUpDown size={10} />}
            </button>
          ))}
        </div>
        <span className="tabular-nums">
          {selectedItems.length > 0
            ? `${selectedItems.length} selecionado(s)`
            : `${items.length} itens`}
        </span>
      </div>

      {/* File List / Grid */}
      <div className="flex-1 overflow-y-auto p-1.5">
        {items.length === 0 ? (
          <div className="flex h-full items-center justify-center text-xs text-zinc-600">
            Pasta vazia ou nenhum resultado encontrado.
          </div>
        ) : pane.viewMode === "list" ? (
          <div className="space-y-0.5">
            {items.map((item) => {
              const selected = pane.selectedIds.includes(item.id);
              return (
                <div
                  key={item.id}
                  onClick={(e) => toggleSelectItem(side, item.id, e.metaKey || e.ctrlKey || e.shiftKey)}
                  onDoubleClick={() => {
                    if (item.isFolder) {
                      updatePane(side, { currentFolderId: item.id, selectedIds: [] });
                    }
                  }}
                  className={`flex cursor-pointer items-center justify-between rounded px-2.5 py-1.5 text-xs transition-colors ${
                    selected
                      ? "bg-lime-400/15 text-zinc-100 ring-1 ring-lime-400/40"
                      : "text-zinc-300 hover:bg-[#171a21]"
                  }`}
                >
                  <div className="flex min-w-0 items-center gap-2">
                    <FileIcon item={item} />
                    <span className="truncate">{item.name}</span>
                  </div>
                  <div className="tabular-nums flex shrink-0 items-center gap-4 text-[11px] text-zinc-500">
                    <span className="w-12 text-right uppercase">{item.kind}</span>
                    <span className="w-20 text-right">{formatBytes(item.sizeBytes)}</span>
                    <span className="hidden w-28 text-right xl:inline">{item.modifiedAt}</span>
                  </div>
                </div>
              );
            })}
          </div>
        ) : (
          <div className="grid grid-cols-3 gap-2 p-1">
            {items.map((item) => {
              const selected = pane.selectedIds.includes(item.id);
              return (
                <div
                  key={item.id}
                  onClick={(e) => toggleSelectItem(side, item.id, e.metaKey || e.ctrlKey || e.shiftKey)}
                  onDoubleClick={() => {
                    if (item.isFolder) {
                      updatePane(side, { currentFolderId: item.id, selectedIds: [] });
                    }
                  }}
                  className={`flex cursor-pointer flex-col gap-1.5 rounded-md border p-2.5 text-xs transition-colors ${
                    selected
                      ? "border-lime-400/50 bg-lime-400/10 text-zinc-100"
                      : "border-[#232730] bg-[#14171d] text-zinc-300 hover:border-[#323846]"
                  }`}
                >
                  <div className="flex items-center justify-between">
                    <FileIcon item={item} />
                    <span className="text-[10px] uppercase text-zinc-500">{item.kind}</span>
                  </div>
                  <span className="truncate font-medium">{item.name}</span>
                  <span className="tabular-nums text-[11px] text-zinc-500">
                    {formatBytes(item.sizeBytes)}
                  </span>
                </div>
              );
            })}
          </div>
        )}
      </div>
    </div>
  );
}

export function ExplorerScreen() {
  return (
    <div className="flex h-full flex-col gap-3 p-4">
      <div className="flex items-center justify-between">
        <div>
          <h1 className="text-sm font-semibold text-zinc-100">Explorador Duplo</h1>
          <p className="text-xs text-zinc-500">
            Selecione arquivos em um painel e envie diretamente para o outro. Use ⌘+Clique para seleção múltipla.
          </p>
        </div>
      </div>

      <div className="flex flex-1 gap-3 overflow-hidden">
        <ExplorerPane side="left" />
        <ExplorerPane side="right" />
      </div>
    </div>
  );
}
