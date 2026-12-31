import {
  ArrowLeftRight,
  CloudCog,
  FolderKanban,
  HardDrive,
  PanelLeftClose,
  PanelLeftOpen,
  Settings,
  Users,
} from "lucide-react";
import { useAppStore } from "../store/useAppStore";
import type { NavTab } from "../types";

const NAV_ITEMS: { id: NavTab; label: string; icon: typeof FolderKanban }[] = [
  { id: "explorer", label: "Explorador", icon: FolderKanban },
  { id: "transfers", label: "Transferências", icon: ArrowLeftRight },
  { id: "clone", label: "Clonar Drive", icon: CloudCog },
  { id: "accounts", label: "Contas", icon: Users },
  { id: "settings", label: "Configurações", icon: Settings },
];

export function Sidebar({ liveCount }: { liveCount?: number }) {
  const {
    activeTab,
    setActiveTab,
    sidebarCollapsed,
    toggleSidebar,
    transfers,
    systemInfo,
  } = useAppStore();

  const activeCount =
    liveCount ??
    transfers.filter((t) => t.status === "running" || t.status === "queued")
      .length;
  const isDev = Boolean(systemInfo?.isDev ?? import.meta.env.DEV);

  return (
    <aside
      className={`flex flex-col border-r border-[#232730] bg-[#0d0f13] transition-all duration-200 ${
        sidebarCollapsed ? "w-14" : "w-52"
      }`}
    >
      {/* Top macOS traffic-light spacer + brand */}
      <div
        data-tauri-drag-region
        className="flex h-11 items-center justify-between border-b border-[#232730] px-3 pt-1"
      >
        {!sidebarCollapsed && (
          <div className="flex items-center gap-2" aria-label="RSend">
            <div
              aria-hidden="true"
              className="flex h-5 w-5 items-center justify-center rounded-md bg-lime-400 text-[12px] font-extrabold text-black"
            >
              R
            </div>
            <span className="text-sm font-bold tracking-tight text-zinc-100">
              R<span className="text-lime-400">Send</span>
            </span>
          </div>
        )}
        <button
          onClick={toggleSidebar}
          title={
            sidebarCollapsed
              ? "Expandir barra lateral"
              : "Recolher barra lateral"
          }
          className="rounded p-1 text-zinc-400 hover:bg-[#1a1d24] hover:text-zinc-100"
        >
          {sidebarCollapsed ? (
            <PanelLeftOpen size={15} />
          ) : (
            <PanelLeftClose size={15} />
          )}
        </button>
      </div>

      {/* Navigation */}
      <nav className="flex-1 space-y-0.5 p-2">
        {NAV_ITEMS.filter(
          (item) => liveCount === undefined || item.id !== "clone",
        ).map((item) => {
          const Icon = item.icon;
          const isActive = activeTab === item.id;
          return (
            <button
              key={item.id}
              aria-label={item.label}
              title={item.label}
              onClick={() => setActiveTab(item.id)}
              className={`flex w-full items-center justify-between rounded-md px-2.5 py-2 text-left text-xs font-medium transition-colors ${
                isActive
                  ? "bg-[#1a1e26] text-lime-400"
                  : "text-zinc-400 hover:bg-[#14171d] hover:text-zinc-200"
              }`}
            >
              <span className="flex items-center gap-2.5">
                <Icon
                  size={16}
                  className={isActive ? "text-lime-400" : "text-zinc-400"}
                />
                {!sidebarCollapsed && <span>{item.label}</span>}
              </span>
              {!sidebarCollapsed &&
                item.id === "transfers" &&
                activeCount > 0 && (
                  <span className="tabular-nums rounded-full bg-lime-400/15 px-1.5 py-0.5 text-[10px] font-semibold text-lime-400">
                    {activeCount}
                  </span>
                )}
            </button>
          );
        })}
      </nav>

      {/* Bottom status */}
      <div className="border-t border-[#232730] p-2.5 text-[11px] text-zinc-500">
        {sidebarCollapsed ? (
          <div className="flex justify-center" title="RSend conectado">
            <HardDrive size={14} className="text-lime-400" />
          </div>
        ) : (
          <div className="flex items-center justify-between">
            <span className="flex items-center gap-1.5">
              <span className="h-1.5 w-1.5 rounded-full bg-lime-400" />
              <span className="text-zinc-400">
                {systemInfo
                  ? `${systemInfo.os}/${systemInfo.arch}`
                  : "Nativo"}
              </span>
            </span>
            <span className="tabular-nums text-zinc-500">
              v{systemInfo?.version ?? "0.9.1"}
              {isDev ? " · DEV" : ""}
            </span>
          </div>
        )}
      </div>
    </aside>
  );
}
