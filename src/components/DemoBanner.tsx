import { FlaskConical } from "lucide-react";
import { useAppStore } from "../store/useAppStore";

export function DemoBanner() {
  const showDemoBanner = useAppStore((s) => s.settings.showDemoBanner);
  if (!showDemoBanner) return (
    <div data-tauri-drag-region className="bg-[#111318] py-1 text-center text-[11px] text-lime-400">
      Demonstração · nenhuma cópia real
    </div>
  );

  return (
    <div
      data-tauri-drag-region
      className="flex h-8 items-center justify-between border-b border-[#232730] bg-[#111318] px-4 text-[11px]"
    >
      <div className="flex items-center gap-2 text-zinc-400">
        <FlaskConical size={13} className="text-lime-400" />
        <span>
          <strong className="font-medium text-zinc-200">Modo Demonstração (Fase 1)</strong> —
          Dados simulados da produtora RIVE. Nenhuma conta real conectada.
        </span>
      </div>
      <span className="rounded bg-lime-400/10 px-2 py-0.5 text-[10px] font-medium text-lime-400">
        SIMULAÇÃO ATIVA
      </span>
    </div>
  );
}
