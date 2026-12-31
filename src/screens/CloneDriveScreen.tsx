import { CloudCog, Lock, Server, Sparkles } from "lucide-react";
import { useState } from "react";
import { useAppStore } from "../store/useAppStore";
import type { ConflictPolicy } from "../types";
import { formatBytes } from "../utils/format";

export function CloneDriveScreen() {
  const { accounts, enqueueTransfer, setActiveTab } = useAppStore();
  const gdriveAccounts = accounts.filter((a) => a.provider === "gdrive");

  const [sourceId, setSourceId] = useState(gdriveAccounts[0]?.id ?? "");
  const [destId, setDestId] = useState(gdriveAccounts[1]?.id ?? gdriveAccounts[0]?.id ?? "");
  const [sharedLink, setSharedLink] = useState("");
  const [sourceFolder, setSourceFolder] = useState("/ENTREGAS_CLIENTES");
  const [destFolder, setDestFolder] = useState("/BRUTOS_2026_Q4");
  const [serverSideOnly, setServerSideOnly] = useState(true);
  const [conflictPolicy, setConflictPolicy] = useState<ConflictPolicy>("skip");
  const [estimated, setEstimated] = useState<{ files: number; bytes: number } | null>(null);

  const handleEstimate = () => {
    setEstimated({
      files: 64,
      bytes: 284.5 * 1024 ** 3,
    });
  };

  const handleStartClone = () => {
    if (!sourceId || !destId) return;
    enqueueTransfer(
      [
        {
          id: `clone-${Date.now()}`,
          name: `Clonagem: ${sharedLink ? "Link Compartilhado" : sourceFolder}`,
          path: sharedLink || sourceFolder,
          parentId: "root",
          isFolder: true,
          sizeBytes: estimated?.bytes ?? 140 * 1024 ** 3,
          modifiedAt: "Agora",
          kind: "folder",
        },
      ],
      sourceId,
      destId,
      "cloud-copy",
      { destDir: destFolder.trim(), serverSideOnly, conflictPolicy, clone: true },
    );
    setActiveTab("transfers");
  };

  return (
    <div className="flex h-full flex-col gap-4 overflow-y-auto p-4">
      <div>
        <h1 className="text-sm font-semibold text-zinc-100">Clonar Google Drive</h1>
        <p className="text-xs text-zinc-500">
          Simulação de cópia entre contas Google Drive. Os valores são exemplos.
        </p>
      </div>

      <div className="grid max-w-4xl grid-cols-1 gap-4 lg:grid-cols-2">
        <div className="space-y-3 rounded-lg border border-[#232730] bg-[#111317] p-4">
          <h2 className="text-xs font-semibold uppercase tracking-wider text-zinc-400">
            Origem e Destino
          </h2>

          <div>
            <label className="mb-1 block text-xs text-zinc-400">Conta de Origem</label>
            <select
              value={sourceId}
              onChange={(e) => setSourceId(e.target.value)}
              className="w-full rounded border border-[#2a2f3a] bg-[#0d0f13] px-2.5 py-1.5 text-xs text-zinc-200 focus:border-lime-400 focus:outline-none"
            >
              {gdriveAccounts.map((acc) => (
                <option key={acc.id} value={acc.id}>
                  {acc.name} ({acc.email})
                </option>
              ))}
            </select>
          </div>

          <div>
            <label className="mb-1 block text-xs text-zinc-400">
              Link Compartilhado (opcional)
            </label>
            <input
              type="text"
              value={sharedLink}
              onChange={(e) => setSharedLink(e.target.value)}
              placeholder="https://drive.google.com/drive/folders/..."
              className="w-full rounded border border-[#2a2f3a] bg-[#0d0f13] px-2.5 py-1.5 text-xs text-zinc-200 placeholder-zinc-600 focus:border-lime-400 focus:outline-none"
            />
          </div>

          <div>
            <label className="mb-1 block text-xs text-zinc-400">Pasta de Origem</label>
            <input
              type="text"
              value={sourceFolder}
              onChange={(e) => setSourceFolder(e.target.value)}
              className="w-full rounded border border-[#2a2f3a] bg-[#0d0f13] px-2.5 py-1.5 text-xs text-zinc-200 focus:border-lime-400 focus:outline-none"
            />
          </div>

          <div className="border-t border-[#232730] pt-3">
            <label className="mb-1 block text-xs text-zinc-400">Conta de Destino</label>
            <select
              value={destId}
              onChange={(e) => setDestId(e.target.value)}
              className="w-full rounded border border-[#2a2f3a] bg-[#0d0f13] px-2.5 py-1.5 text-xs text-zinc-200 focus:border-lime-400 focus:outline-none"
            >
              {gdriveAccounts.map((acc) => (
                <option key={acc.id} value={acc.id}>
                  {acc.name} ({acc.email})
                </option>
              ))}
            </select>
          </div>

          <div>
            <label className="mb-1 block text-xs text-zinc-400">Pasta de Destino</label>
            <input
              type="text"
              value={destFolder}
              onChange={(e) => setDestFolder(e.target.value)}
              className="w-full rounded border border-[#2a2f3a] bg-[#0d0f13] px-2.5 py-1.5 text-xs text-zinc-200 focus:border-lime-400 focus:outline-none"
            />
          </div>
        </div>

        <div className="flex flex-col justify-between space-y-3 rounded-lg border border-[#232730] bg-[#111317] p-4">
          <div className="space-y-3">
            <h2 className="text-xs font-semibold uppercase tracking-wider text-zinc-400">
              Política de Execução
            </h2>

            <label className="flex cursor-pointer items-start gap-2.5 rounded-md border border-[#232730] bg-[#0d0f13] p-3">
              <input
                type="checkbox"
                checked={serverSideOnly}
                onChange={(e) => setServerSideOnly(e.target.checked)}
                className="mt-0.5 accent-lime-400"
              />
              <div>
                <div className="flex items-center gap-1.5 text-xs font-medium text-zinc-100">
                  <Server size={13} className="text-lime-400" />
                  <span>Somente no Google (Server-Side Estrito)</span>
                </div>
                <p className="mt-0.5 text-[11px] text-zinc-500">
                  Se o Google recusar a cópia server-side, a operação será interrompida com erro
                  explícito — nunca fará download/upload pelo Mac.
                </p>
              </div>
            </label>

            <div>
              <label className="mb-1 block text-xs text-zinc-400">Política de Conflitos</label>
              <select
                value={conflictPolicy}
                onChange={(e) => setConflictPolicy(e.target.value as ConflictPolicy)}
                className="w-full rounded border border-[#2a2f3a] bg-[#0d0f13] px-2.5 py-1.5 text-xs text-zinc-200 focus:border-lime-400 focus:outline-none"
              >
                <option value="skip">Pular arquivos existentes</option>
                <option value="overwrite">Sobrescrever no destino</option>
                <option value="rename">Renomear mantendo ambos</option>
              </select>
            </div>

            {estimated && (
              <div className="rounded-md border border-lime-400/30 bg-lime-400/5 p-3 text-xs">
                <div className="flex items-center justify-between text-zinc-300">
                  <span>Arquivos estimados:</span>
                  <span className="tabular-nums font-semibold text-zinc-100">
                    {estimated.files} arquivos
                  </span>
                </div>
                <div className="mt-1 flex items-center justify-between text-zinc-300">
                  <span>Volume total:</span>
                  <span className="tabular-nums font-semibold text-lime-400">
                    {formatBytes(estimated.bytes)}
                  </span>
                </div>
                <div className="mt-1 flex items-center gap-1 text-[11px] text-zinc-400">
                  <Lock size={11} /> {serverSideOnly ? "Simulação · sem trânsito da mídia pelo Mac" : "Simulação · o volume de rede depende da rota"}
                </div>
              </div>
            )}
          </div>

          <div className="flex items-center gap-2 pt-2">
            <button
              onClick={handleEstimate}
              className="flex flex-1 items-center justify-center gap-1.5 rounded border border-[#2a2f3a] bg-[#16191f] px-3 py-2 text-xs font-medium text-zinc-200 hover:bg-[#1e222a]"
            >
              <Sparkles size={14} />
              <span>Estimar Volume</span>
            </button>
            <button
              onClick={handleStartClone}
              disabled={!sourceId || !destId || sourceId === destId || !destFolder.trim() || !(sharedLink.trim() || sourceFolder.trim())}
              className="flex flex-1 items-center justify-center gap-1.5 rounded bg-lime-400 px-3 py-2 text-xs font-semibold text-black hover:bg-lime-300 disabled:cursor-not-allowed disabled:opacity-40"
            >
              <CloudCog size={14} />
              <span>Iniciar Clonagem</span>
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
