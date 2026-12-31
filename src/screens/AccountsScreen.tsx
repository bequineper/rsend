import { CheckCircle2, Cloud, HardDrive, Plus, RefreshCw, Trash2 } from "lucide-react";
import { useState } from "react";
import { useAppStore } from "../store/useAppStore";
import type { StorageProviderType } from "../types";
import { formatBytes } from "../utils/format";

const PROVIDER_LABELS: Record<StorageProviderType, string> = {
  local: "Armazenamento Local",
  gdrive: "Google Drive",
  s3: "Amazon S3",
  onedrive: "OneDrive",
  dropbox: "Dropbox",
};

export function AccountsScreen() {
  const { accounts, addAccount, removeAccount } = useAppStore();
  const [name, setName] = useState("");
  const [email, setEmail] = useState("");
  const [provider, setProvider] = useState<StorageProviderType>("gdrive");

  const handleAdd = (e: React.FormEvent) => {
    e.preventDefault();
    if (!name.trim() || !email.trim()) return;
    addAccount(name.trim(), email.trim(), provider);
    setName("");
    setEmail("");
  };

  return (
    <div className="flex h-full flex-col gap-4 overflow-y-auto p-4">
      <div>
        <h1 className="text-sm font-semibold text-zinc-100">Contas e Volumes</h1>
        <p className="text-xs text-zinc-500">
          Gerencie contas de nuvem e volumes locais simulados para o ambiente de testes.
        </p>
      </div>

      {/* Add simulated account */}
      <form
        onSubmit={handleAdd}
        className="flex flex-wrap items-end gap-2 rounded-lg border border-[#232730] bg-[#111317] p-3"
      >
        <div className="min-w-[160px] flex-1">
          <label className="mb-1 block text-[11px] text-zinc-400">Provedor</label>
          <select
            value={provider}
            onChange={(e) => setProvider(e.target.value as StorageProviderType)}
            className="w-full rounded border border-[#2a2f3a] bg-[#0d0f13] px-2.5 py-1.5 text-xs text-zinc-200 focus:border-lime-400 focus:outline-none"
          >
            <option value="gdrive">Google Drive</option>
            <option value="s3">Amazon S3</option>
            <option value="onedrive">OneDrive</option>
            <option value="dropbox">Dropbox</option>
            <option value="local">Volume Local</option>
          </select>
        </div>
        <div className="min-w-[180px] flex-1">
          <label className="mb-1 block text-[11px] text-zinc-400">Nome da Conexão</label>
          <input
            type="text"
            value={name}
            onChange={(e) => setName(e.target.value)}
            placeholder="Ex: Google Drive — Pós-Produção"
            className="w-full rounded border border-[#2a2f3a] bg-[#0d0f13] px-2.5 py-1.5 text-xs text-zinc-200 placeholder-zinc-600 focus:border-lime-400 focus:outline-none"
          />
        </div>
        <div className="min-w-[180px] flex-1">
          <label className="mb-1 block text-[11px] text-zinc-400">E-mail ou Caminho</label>
          <input
            type="text"
            value={email}
            onChange={(e) => setEmail(e.target.value)}
            placeholder="pos@rive.studio"
            className="w-full rounded border border-[#2a2f3a] bg-[#0d0f13] px-2.5 py-1.5 text-xs text-zinc-200 placeholder-zinc-600 focus:border-lime-400 focus:outline-none"
          />
        </div>
        <button
          type="submit"
          className="flex items-center gap-1.5 rounded bg-lime-400 px-3 py-1.5 text-xs font-semibold text-black hover:bg-lime-300"
        >
          <Plus size={14} />
          <span>Adicionar Conta</span>
        </button>
      </form>

      {/* Accounts list */}
      <div className="grid grid-cols-1 gap-3 md:grid-cols-2">
        {accounts.map((acc) => {
          const pct =
            acc.totalBytes > 0 ? Math.round((acc.usedBytes / acc.totalBytes) * 100) : 0;

          return (
            <div
              key={acc.id}
              className="flex flex-col justify-between rounded-lg border border-[#232730] bg-[#111317] p-3.5"
            >
              <div className="flex items-start justify-between gap-2">
                <div className="flex items-center gap-2.5">
                  <div className="flex h-8 w-8 items-center justify-center rounded-md bg-[#181c24] text-lime-400">
                    {acc.provider === "local" ? <HardDrive size={16} /> : <Cloud size={16} />}
                  </div>
                  <div>
                    <div className="text-xs font-semibold text-zinc-100">{acc.name}</div>
                    <div className="text-[11px] text-zinc-500">{acc.email}</div>
                  </div>
                </div>

                <div className="flex items-center gap-2">
                  <span className="flex items-center gap-1 rounded bg-[#181c24] px-2 py-0.5 text-[10px] text-zinc-300">
                    {acc.status === "syncing" ? (
                      <RefreshCw size={10} className="animate-spin text-lime-400" />
                    ) : (
                      <CheckCircle2 size={10} className="text-lime-400" />
                    )}
                    {acc.status === "syncing" ? "Sincronizando" : "Conectado"}
                  </span>
                  {!acc.isDefault && (
                    <button
                      onClick={() => removeAccount(acc.id)}
                      title="Remover conta"
                      className="rounded p-1 text-zinc-500 hover:bg-red-500/15 hover:text-red-400"
                    >
                      <Trash2 size={13} />
                    </button>
                  )}
                </div>
              </div>

              <div className="mt-3">
                <div className="mb-1 flex items-center justify-between text-[11px] text-zinc-500">
                  <span>{PROVIDER_LABELS[acc.provider]}</span>
                  <span className="tabular-nums">
                    {formatBytes(acc.usedBytes)} / {formatBytes(acc.totalBytes)} ({pct}%)
                  </span>
                </div>
                <div className="h-1.5 w-full overflow-hidden rounded-full bg-[#1a1d24]">
                  <div
                    className="h-full bg-lime-400"
                    style={{ width: `${pct}%` }}
                  />
                </div>
              </div>
            </div>
          );
        })}
      </div>
    </div>
  );
}
