import { Activity, FolderOpen, ShieldCheck } from "lucide-react";
import { pickLocalFolder } from "../ipc/tauriClient";
import { useAppStore } from "../store/useAppStore";

export function SettingsScreen() {
  const { settings, updateSettings, systemInfo, lastPingResult, testBackendPing } = useAppStore();

  const handleChooseDefaultDir = async () => {
    const dir = await pickLocalFolder(settings.defaultLocalDir);
    if (dir) {
      updateSettings({ defaultLocalDir: dir });
    }
  };

  return (
    <div className="flex h-full flex-col gap-4 overflow-y-auto p-4">
      <div>
        <h1 className="text-sm font-semibold text-zinc-100">Configurações</h1>
        <p className="text-xs text-zinc-500">
          Parâmetros do motor de transferência, integridade e comunicação nativa Tauri/Rust.
        </p>
      </div>

      <div className="grid max-w-4xl grid-cols-1 gap-4 lg:grid-cols-2">
        {/* Motor de Transferências */}
        <div className="space-y-3 rounded-lg border border-[#232730] bg-[#111317] p-4">
          <h2 className="text-xs font-semibold uppercase tracking-wider text-zinc-400">
            Paralelismo e Rede
          </h2>

          <div>
            <label className="mb-1 block text-xs text-zinc-400">Modo de Paralelismo</label>
            <select
              value={settings.parallelMode}
              onChange={(e) =>
                updateSettings({ parallelMode: e.target.value as "auto" | "manual" })
              }
              className="w-full rounded border border-[#2a2f3a] bg-[#0d0f13] px-2.5 py-1.5 text-xs text-zinc-200 focus:border-lime-400 focus:outline-none"
            >
              <option value="auto">Automático (adaptativo)</option>
              <option value="manual">Manual</option>
            </select>
          </div>

          <div>
            <div className="mb-1 flex justify-between text-xs">
              <span className="text-zinc-400">Arquivos Simultâneos</span>
              <span className="tabular-nums font-semibold text-lime-400">
                {settings.simultaneousFiles}
              </span>
            </div>
            <input
              type="range"
              min={1}
              max={32}
              value={settings.simultaneousFiles}
              onChange={(e) => updateSettings({ simultaneousFiles: Number(e.target.value) })}
              className="w-full accent-lime-400"
            />
          </div>

          <div>
            <div className="mb-1 flex justify-between text-xs">
              <span className="text-zinc-400">Segmentos por Download</span>
              <span className="tabular-nums font-semibold text-lime-400">
                {settings.downloadSegments}
              </span>
            </div>
            <input
              type="range"
              min={1}
              max={32}
              value={settings.downloadSegments}
              onChange={(e) => updateSettings({ downloadSegments: Number(e.target.value) })}
              className="w-full accent-lime-400"
            />
          </div>

          <div className="grid grid-cols-2 gap-3">
            <div>
              <label className="mb-1 block text-xs text-zinc-400">Bloco de Upload (MB)</label>
              <select
                value={settings.uploadChunkSizeMb}
                onChange={(e) => updateSettings({ uploadChunkSizeMb: Number(e.target.value) })}
                className="w-full rounded border border-[#2a2f3a] bg-[#0d0f13] px-2.5 py-1.5 text-xs text-zinc-200 focus:border-lime-400 focus:outline-none"
              >
                <option value={16}>16 MB</option>
                <option value={32}>32 MB</option>
                <option value={64}>64 MB</option>
                <option value={128}>128 MB</option>
                <option value={256}>256 MB</option>
              </select>
            </div>
            <div>
              <label className="mb-1 block text-xs text-zinc-400">Limite de Banda (Mbps)</label>
              <input
                type="number"
                min={0}
                placeholder="Sem limite"
                value={settings.bandwidthLimitMbps ?? ""}
                onChange={(e) =>
                  updateSettings({
                    bandwidthLimitMbps: e.target.value ? Number(e.target.value) : null,
                  })
                }
                className="w-full rounded border border-[#2a2f3a] bg-[#0d0f13] px-2.5 py-1.5 text-xs text-zinc-200 placeholder-zinc-600 focus:border-lime-400 focus:outline-none"
              />
            </div>
          </div>
        </div>

        {/* Integridade, Diretório e IPC */}
        <div className="space-y-3 rounded-lg border border-[#232730] bg-[#111317] p-4">
          <h2 className="text-xs font-semibold uppercase tracking-wider text-zinc-400">
            Integridade, Diretório e Sistema
          </h2>

          <label className="flex cursor-pointer items-center justify-between rounded border border-[#232730] bg-[#0d0f13] p-2.5">
            <span className="flex items-center gap-2 text-xs text-zinc-200">
              <ShieldCheck size={15} className="text-lime-400" />
              Verificar integridade (MD5/SHA-256) após transferir
            </span>
            <input
              type="checkbox"
              checked={settings.verifyIntegrity}
              onChange={(e) => updateSettings({ verifyIntegrity: e.target.checked })}
              className="accent-lime-400"
            />
          </label>

          <label className="flex cursor-pointer items-center justify-between rounded border border-[#232730] bg-[#0d0f13] p-2.5">
            <span className="text-xs text-zinc-200">Exibir barra de Modo Demonstração</span>
            <input
              type="checkbox"
              checked={settings.showDemoBanner}
              onChange={(e) => updateSettings({ showDemoBanner: e.target.checked })}
              className="accent-lime-400"
            />
          </label>

          <div>
            <label className="mb-1 block text-xs text-zinc-400">Diretório Padrão Local</label>
            <div className="flex gap-2">
              <input
                type="text"
                readOnly
                value={settings.defaultLocalDir}
                className="flex-1 rounded border border-[#2a2f3a] bg-[#0d0f13] px-2.5 py-1.5 text-xs text-zinc-300"
              />
              <button
                onClick={handleChooseDefaultDir}
                className="flex items-center gap-1 rounded border border-[#2a2f3a] bg-[#16191f] px-2.5 py-1.5 text-xs text-zinc-200 hover:border-lime-400/50 hover:text-lime-400"
              >
                <FolderOpen size={14} />
                <span>Escolher</span>
              </button>
            </div>
          </div>

          <div className="border-t border-[#232730] pt-3">
            <div className="flex items-center justify-between">
              <div className="text-xs">
                <div className="font-medium text-zinc-200">Diagnóstico IPC Rust (Tauri 2)</div>
                <div className="text-[11px] text-zinc-500">
                  {systemInfo
                    ? `${systemInfo.appName} v${systemInfo.version} • ${systemInfo.os}/${systemInfo.arch}`
                    : "Aguardando backend..."}
                </div>
              </div>
              <button
                onClick={testBackendPing}
                className="flex items-center gap-1.5 rounded bg-[#181c24] px-2.5 py-1.5 text-xs font-medium text-lime-400 hover:bg-[#202530]"
              >
                <Activity size={13} />
                <span>Testar IPC</span>
              </button>
            </div>
            {lastPingResult && (
              <div className="mt-2 rounded bg-lime-400/10 px-2.5 py-1 text-[11px] text-lime-400">
                Resposta Rust: {lastPingResult}
              </div>
            )}
          </div>
        </div>
      </div>
    </div>
  );
}
