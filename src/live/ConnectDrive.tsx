import { invoke } from "@tauri-apps/api/core";
import { useState } from "react";

export function ConnectDrive({
  close,
  reconnect,
}: {
  close: (name?: string) => void;
  /** Nome de uma conexão existente para renovar a autorização. */
  reconnect?: string;
}) {
  const [name, setName] = useState(reconnect ?? "");
  const [waiting, setWaiting] = useState(false);
  const [error, setError] = useState("");
  const [canceling, setCanceling] = useState(false);
  const target = reconnect ?? name.trim();

  async function connect() {
    if (waiting || !target) return;
    setError("");
    setWaiting(true);
    try {
      if (reconnect) await invoke("reconnect_drive", { name: reconnect });
      else await invoke("connect_drive", { name: target });
      close(target);
    } catch (e) {
      setError(String(e));
      setWaiting(false);
      setCanceling(false);
    }
  }
  async function cancel() {
    if (!waiting) return close();
    setCanceling(true);
    try {
      await invoke("cancel_login");
    } catch {
      setCanceling(false);
      setError("Não foi possível cancelar. Aguarde o fim da autorização.");
    }
  }

  return (
    <div
      className="rs-shade"
      onKeyDown={(e) => {
        if (e.key === "Escape" && !waiting) close();
      }}
    >
      <form
        className="rs-card rs-confirm"
        role="dialog"
        aria-modal="true"
        aria-label={reconnect ? "Reconectar Google Drive" : "Conectar Google Drive"}
        onSubmit={(e) => {
          e.preventDefault();
          void connect();
        }}
      >
        <h2>{reconnect ? `Reconectar “${reconnect}”` : "Conectar Google Drive"}</h2>
        {reconnect ? (
          <p>
            O RSend vai abrir o Google no navegador para renovar a autorização desta conta. Suas
            outras contas e ajustes não são alterados.
          </p>
        ) : (
          <label className="rs-login-label">
            Nome da conexão
            <input
              autoFocus
              required
              minLength={2}
              maxLength={48}
              value={name}
              disabled={waiting}
              placeholder="Ex. RIVE Produção"
              autoComplete="off"
              onChange={(e) => setName(e.target.value)}
            />
          </label>
        )}
        <p>
          O Google vai abrir no navegador. Escolha a conta e confira a permissão
          para ver, editar, criar e excluir arquivos do Drive. O RSend usa esse
          acesso para listar e copiar arquivos.
        </p>
        <p>
          A autorização fica salva apenas neste computador. Não digite sua senha aqui.
          Use um nome novo para cada conta.
        </p>
        {waiting && (
          <p role="status" className="rs-qnotice">
            {canceling
              ? "Cancelando…"
              : "Aguardando o Google. Conclua no navegador em até 5 minutos."}
          </p>
        )}
        {error && (
          <p role="alert" className="rs-warning">
            {error}
          </p>
        )}
        <div className="rs-line">
          <button
            type="button"
            className="rs-secondary"
            disabled={canceling}
            onClick={cancel}
          >
            {waiting ? "Cancelar login" : "Voltar"}
          </button>
          <button
            type="submit"
            className="rs-action rs-right"
            disabled={waiting || target.length < 2}
          >
            {reconnect ? "Reconectar com Google" : "Continuar com Google"}
          </button>
        </div>
      </form>
    </div>
  );
}
