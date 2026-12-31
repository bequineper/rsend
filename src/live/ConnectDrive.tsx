import { invoke } from "@tauri-apps/api/core";
import { useState } from "react";

export function ConnectDrive({ close }: { close: (name?: string) => void }) {
  const [name, setName] = useState("");
  const [waiting, setWaiting] = useState(false);
  const [error, setError] = useState("");
  const [canceling, setCanceling] = useState(false);

  async function connect() {
    if (waiting || !name.trim()) return;
    setError("");
    setWaiting(true);
    try {
      await invoke("connect_drive", { name: name.trim() });
      close(name.trim());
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
        aria-label="Conectar Google Drive"
        onSubmit={(e) => {
          e.preventDefault();
          void connect();
        }}
      >
        <h2>Conectar Google Drive</h2>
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
        <p>
          O Google vai abrir no navegador. Escolha a conta e confira a permissão
          para ver, editar, criar e excluir arquivos do Drive. O RSend usa esse
          acesso para listar e copiar arquivos.
        </p>
        <p>
          O rclone guarda a autorização neste Mac. Não digite sua senha aqui.
          Use um nome novo para cada conexão.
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
            disabled={waiting || name.trim().length < 2}
          >
            Continuar com Google
          </button>
        </div>
      </form>
    </div>
  );
}
