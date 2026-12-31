import { openUrl } from "@tauri-apps/plugin-opener";
import { Bell, FolderOpen, Gauge, Info, SlidersHorizontal, Users } from "lucide-react";
import { useState } from "react";
import { Performance } from "./Performance";
import { PerformanceLab } from "./PerformanceLab";
import type { Preferences } from "./tuning";

const GUIDE = "https://rclone.org/drive/#making-your-own-client-id";

type Category = "general" | "transfers" | "accounts" | "notifications" | "advanced" | "about";

const CATEGORIES: { id: Category; label: string; icon: typeof Gauge }[] = [
  { id: "general", label: "Geral", icon: SlidersHorizontal },
  { id: "transfers", label: "Transferências", icon: Gauge },
  { id: "accounts", label: "Contas", icon: Users },
  { id: "notifications", label: "Notificações", icon: Bell },
  { id: "advanced", label: "Avançado", icon: SlidersHorizontal },
  { id: "about", label: "Sobre", icon: Info },
];

interface Props {
  prefs: Preferences;
  change: (p: Preferences) => void;
  prefsError: boolean;
  macBase: string;
  rcloneVersion?: string;
  appVersion?: string;
  isDev?: boolean;
  locked: boolean;
  showBadge: boolean;
  onShowBadge: (value: boolean) => void;
  showHidden: boolean;
  onShowHidden: (value: boolean) => void;
  onPickFolder: () => void;
  onReopenIntro: () => void;
  onOpenAccounts: () => void;
  onError: (message: string) => void;
}

export function Settings({
  prefs,
  change,
  prefsError,
  macBase,
  rcloneVersion,
  appVersion,
  isDev,
  locked,
  showBadge,
  onShowBadge,
  showHidden,
  onShowHidden,
  onPickFolder,
  onReopenIntro,
  onOpenAccounts,
  onError,
}: Props) {
  const [category, setCategory] = useState<Category>("transfers");
  return (
    <div className="rs-settings">
      <div className="rs-cats" role="tablist" aria-label="Categorias de configurações">
        {CATEGORIES.map((c) => {
          const Icon = c.icon;
          return (
            <button
              key={c.id}
              role="tab"
              id={`rs-cat-${c.id}`}
              aria-selected={category === c.id}
              aria-controls={`rs-panel-${c.id}`}
              className={category === c.id ? "active" : ""}
              onClick={() => setCategory(c.id)}
            >
              <Icon size={14} />
              {c.label}
            </button>
          );
        })}
      </div>
      <div
        className="rs-stack"
        role="tabpanel"
        id={`rs-panel-${category}`}
        aria-labelledby={`rs-cat-${category}`}
      >
        {prefsError && category === "transfers" && (
          <p role="alert" className="rs-warning">
            Não foi possível salvar os ajustes. Eles valem apenas nesta sessão.
          </p>
        )}
        {category === "general" && (
          <section className="rs-card">
            <h2>Geral</h2>
            <div className="rs-setting">
              <div>
                <strong>Pasta de trabalho do Mac</strong>
                <p className="rs-workdir">{macBase || "Nenhuma pasta escolhida."}</p>
              </div>
              <button className="rs-secondary" disabled={locked} onClick={onPickFolder}>
                <FolderOpen size={14} /> Trocar pasta
              </button>
            </div>
            <div className="rs-setting">
              <div>
                <strong>Introdução</strong>
                <p>Revise as boas-vindas e as etapas iniciais.</p>
              </div>
              <button className="rs-secondary" onClick={onReopenIntro}>
                Ver introdução novamente
              </button>
            </div>
            <label className="rs-setting rs-setting-toggle">
              <div>
                <strong>Mostrar arquivos ocultos no Explorador</strong>
                <p>
                  Por padrão, arquivos de sistema como .DS_Store e .localized ficam ocultos apenas
                  na visualização. Pastas copiadas mantêm seu conteúdo intacto.
                </p>
              </div>
              <input
                type="checkbox"
                aria-label="Mostrar arquivos ocultos no Explorador"
                checked={showHidden}
                onChange={(e) => onShowHidden(e.target.checked)}
              />
            </label>
            <p className="rs-note">
              Os ajustes ficam neste Mac. A fila mantém os ajustes originais de cada lote.
            </p>
          </section>
        )}
        {category === "transfers" && <Performance prefs={prefs} change={change} />}
        {category === "accounts" && (
          <section className="rs-card">
            <h2>Contas</h2>
            <p>
              Gerencie as contas Google Drive conectadas, o espaço usado, a reconexão e os
              volumes do Mac.
            </p>
            <button className="rs-action" onClick={onOpenAccounts}>
              <Users size={14} /> Abrir contas e volumes
            </button>
            <p className="rs-note">
              O RSend não remove contas configuradas e nunca exibe credenciais de acesso.
            </p>
          </section>
        )}
        {category === "notifications" && (
          <section className="rs-card">
            <h2>Notificações</h2>
            <label className="rs-setting rs-setting-toggle">
              <div>
                <strong>Contador na barra lateral</strong>
                <p>Mostra quantos lotes estão na fila ou em andamento.</p>
              </div>
              <input
                type="checkbox"
                aria-label="Contador na barra lateral"
                checked={showBadge}
                onChange={(e) => onShowBadge(e.target.checked)}
              />
            </label>
            <p className="rs-note">
              O RSend impede fechar a janela durante uma cópia ativa e mostra o andamento na
              barra superior. Notificações do sistema chegam em uma versão futura.
            </p>
          </section>
        )}
        {category === "advanced" && (
          <>
            <section className="rs-card">
              <h2>Motor de transferência</h2>
              <p>
                O rclone padrão é o motor recomendado. Os motores experimentais (Legado e Rust)
                ficam disponíveis para testes na aba Transferências, em Avançado.
              </p>
              <p className="rs-note">
                Para configurar Drives compartilhados ou um cliente OAuth próprio, use o
                comando <code>rclone config</code> no Terminal e clique em Atualizar em Contas.
              </p>
              <button
                className="rs-link"
                onClick={() => void openUrl(GUIDE).catch((e) => onError(String(e)))}
              >
                Guia oficial de configuração da API do Google ↗
              </button>
            </section>
            <PerformanceLab />
            <section className="rs-card">
              <h2>Proteção dos originais</h2>
              <p>
                O RSend só copia. O rclone compara tamanho e checksum quando disponível com
                --checksum e --immutable. Um conflito gera um aviso e pode deixar parte do lote
                já copiada. Lotes na fila exigem a mesma raiz Mac aprovada, o remote original e
                retomada manual por reprocessamento.
              </p>
              <p>
                O modo Drive → Drive exige duas conexões diferentes e acesso de leitura pela
                conta de destino.
              </p>
            </section>
          </>
        )}
        {category === "about" && (
          <section className="rs-card rs-about">
            <h2>RSend</h2>
            <p>Explorador de transferências para videomakers da RIVE.</p>
            <dl className="rs-about-grid">
              <dt>Versão</dt>
              <dd>
                {appVersion || "0.9.2"}
                {isDev ? " · Desenvolvimento" : ""}
              </dd>
              <dt>Motor interno</dt>
              <dd>{rcloneVersion || "Não encontrado"}</dd>
            </dl>
            <p className="rs-note">
              Cópia sem ZIP · Arquivos existentes são preservados · Atalhos, links simbólicos e
              documentos nativos do Google ficam de fora.
            </p>
          </section>
        )}
      </div>
    </div>
  );
}
