import { invoke } from "@tauri-apps/api/core";
import {
  Cloud,
  FolderOpen,
  HardDrive,
  KeyRound,
  RefreshCw,
  ShieldCheck,
  TriangleAlert,
} from "lucide-react";
import { useEffect, useState } from "react";
import { formatBytes } from "../utils/format";
import type { AccountInfo, Setup, Volume } from "./browser";

type Info = AccountInfo | { error: string };

function QuotaBar({ used, total, label }: { used?: number | null; total?: number | null; label: string }) {
  if (!total || used == null) return null;
  const pct = Math.min(100, Math.round((100 * used) / total));
  return (
    <div className="rs-quota">
      <progress
        aria-label={label}
        value={pct}
        max={100}
        className={pct >= 90 ? "rs-quota-full" : ""}
      />
      <span>
        {formatBytes(used)} de {formatBytes(total)} · {formatBytes(Math.max(0, total - used))} livres
      </span>
    </div>
  );
}

function AccountCard({
  drive,
  info,
  locked,
  onOpen,
  onReconnect,
}: {
  drive: string;
  info?: Info;
  locked: boolean;
  onOpen: () => void;
  onReconnect: () => void;
}) {
  const loading = !info;
  const failed = !!info && "error" in info;
  const ok = !!info && !failed && info.status === "connected";
  const reauth = !!info && !failed && info.status === "reauth";
  const data = info && !failed ? info : undefined;
  return (
    <article className="rs-account" aria-label={`Conta ${drive}`}>
      <div className="rs-line">
        <span className="rs-account-icon" aria-hidden="true">
          <Cloud size={16} />
        </span>
        <div className="rs-account-id">
          <strong>{drive}</strong>
          <small>
            {loading
              ? "Verificando…"
              : data?.email || data?.displayName || "Google Drive"}
          </small>
        </div>
        <span
          className={
            "rs-state " + (ok ? "rs-state-ok" : reauth ? "rs-state-warn" : loading ? "" : "rs-state-bad")
          }
        >
          {ok ? (
            <>
              <ShieldCheck size={12} /> Conectada
            </>
          ) : reauth ? (
            <>
              <KeyRound size={12} /> Requer reconexão
            </>
          ) : loading ? (
            "Verificando…"
          ) : (
            <>
              <TriangleAlert size={12} /> Indisponível
            </>
          )}
        </span>
      </div>
      {data?.usedBytes != null && (
        <QuotaBar used={data.usedBytes} total={data.totalBytes} label={`Espaço usado em ${drive}`} />
      )}
      {data && data.usedBytes == null && ok && (
        <p className="rs-note">Espaço não informado por esta conta.</p>
      )}
      {(failed || (data && data.status !== "connected" && data.message)) && (
        <p role={reauth ? undefined : "alert"} className="rs-warning rs-warning-inline">
          {failed ? info.error : data?.message}
        </p>
      )}
      <div className="rs-line">
        <button className="rs-action" disabled={locked || !ok} onClick={onOpen}>
          Abrir no explorador
        </button>
        <button
          className="rs-secondary rs-right"
          disabled={locked}
          onClick={onReconnect}
          title="Entra de novo no Google sem apagar esta conexão"
        >
          Reconectar
        </button>
      </div>
    </article>
  );
}

interface Props {
  setup?: Setup;
  loading: boolean;
  locked: boolean;
  revision: number;
  macBase: string;
  onRefresh: () => void;
  onConnectDrive: () => void;
  onReconnect: (drive: string) => void;
  onOpenDrive: (drive: string) => void;
  onPickFolder: () => void;
  connected?: string;
}

export function Accounts({
  setup,
  loading,
  locked,
  revision,
  macBase,
  onRefresh,
  onConnectDrive,
  onReconnect,
  onOpenDrive,
  onPickFolder,
  connected,
}: Props) {
  const [infos, setInfos] = useState<Record<string, Info>>({});
  const [volumes, setVolumes] = useState<Volume[]>();
  const drives = setup?.drives ?? [];
  const drivesKey = drives.join("\n");

  useEffect(() => {
    if (!setup) return;
    let current = true;
    setInfos((prev) => {
      const next: Record<string, Info> = {};
      for (const d of setup.drives) if (prev[d]) next[d] = prev[d];
      return next;
    });
    for (const drive of setup.drives) {
      invoke<AccountInfo>("drive_account_info", { drive })
        .then((info) => current && setInfos((prev) => ({ ...prev, [drive]: info })))
        .catch((err) => current && setInfos((prev) => ({ ...prev, [drive]: { error: String(err) } })));
    }
    invoke<Volume[]>("local_volumes")
      .then((list) => current && setVolumes(list))
      .catch(() => current && setVolumes([]));
    return () => {
      current = false;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [drivesKey, revision, !!setup]);

  return (
    <div className="rs-stack">
      <section className="rs-card" aria-label="Contas Google Drive">
        <div className="rs-line">
          <Cloud size={18} />
          <h2>Google Drive</h2>
          <div className="rs-line rs-right">
            <button className="rs-secondary" disabled={loading} onClick={onRefresh}>
              <RefreshCw size={14} /> Atualizar
            </button>
            <button className="rs-action" disabled={locked || !setup} onClick={onConnectDrive}>
              Conectar Google Drive
            </button>
          </div>
        </div>
        {connected && (
          <p role="status" className="rs-qnotice">
            {connected} conectado.
          </p>
        )}
        {loading ? (
          <p className="rs-note">Procurando conexões do rclone…</p>
        ) : !drives.length ? (
          <div className="rs-empty rs-empty-inline">
            <strong>Nenhuma conta conectada</strong>
            <p>
              Conecte uma conta Google Drive para enviar e baixar arquivos. A autorização fica
              guardada no rclone deste Mac.
            </p>
          </div>
        ) : (
          <div className="rs-accounts">
            {drives.map((d) => (
              <AccountCard
                key={d}
                drive={d}
                info={infos[d]}
                locked={locked}
                onOpen={() => onOpenDrive(d)}
                onReconnect={() => onReconnect(d)}
              />
            ))}
          </div>
        )}
        <p className="rs-note">
          As conexões configuradas no rclone deste Mac são preservadas. O RSend nunca remove
          contas nem mostra seus tokens.
        </p>
      </section>
      <section className="rs-card" aria-label="Mac e SSD externo">
        <div className="rs-line">
          <HardDrive size={17} />
          <h2>Mac e SSD externo</h2>
          <button
            className="rs-secondary rs-right"
            onClick={onPickFolder}
            disabled={locked || !setup}
          >
            <FolderOpen size={14} /> Escolher pasta
          </button>
        </div>
        <p className="rs-workdir" title={macBase}>
          {macBase || "Nenhuma pasta escolhida nesta sessão."}
        </p>
        {volumes === undefined ? (
          <p className="rs-note">Procurando volumes…</p>
        ) : (
          <div className="rs-volumes">
            {volumes.map((v) => (
              <div key={v.path} className="rs-volume" title={v.path}>
                <div className="rs-line">
                  <HardDrive size={14} />
                  <strong>{v.name}</strong>
                  <span className="rs-tag rs-right">{v.external ? "Externo" : "Sistema"}</span>
                </div>
                <small>{v.path}</small>
                <QuotaBar used={v.totalBytes != null && v.freeBytes != null ? v.totalBytes - v.freeBytes : null} total={v.totalBytes} label={`Espaço em ${v.name}`} />
              </div>
            ))}
          </div>
        )}
      </section>
    </div>
  );
}
