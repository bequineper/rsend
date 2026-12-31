import { ArrowLeftRight, ArrowRight, Cloud, FolderOpen, HardDrive, Scan } from "lucide-react";
import { useState } from "react";

export const ONBOARDING_KEY = "rsend.onboarding.v1";

export function onboardingDone(): boolean {
  try {
    return localStorage.getItem(ONBOARDING_KEY) === "done";
  } catch {
    return true;
  }
}
export function markOnboardingDone() {
  try {
    localStorage.setItem(ONBOARDING_KEY, "done");
  } catch {
    /* sem armazenamento: mostra de novo na próxima vez */
  }
}
export function resetOnboarding() {
  try {
    localStorage.removeItem(ONBOARDING_KEY);
  } catch {
    /* sem armazenamento */
  }
}

interface Props {
  drives: string[];
  selectedDrive?: string;
  macBase: string;
  locked: boolean;
  onFinish: () => void;
  onPickFolder: () => void;
  onConnectDrive: () => void;
  onSelectDrive?: (drive: string) => void;
}

export function Onboarding({
  drives,
  selectedDrive,
  macBase,
  locked,
  onFinish,
  onPickFolder,
  onConnectDrive,
  onSelectDrive,
}: Props) {
  const [step, setStep] = useState(0);
  const steps = ["Boas-vindas", "Google Drive", "Pasta do Mac", "Transferir"];
  const hasDrive = drives.length > 0;
  return (
    <div className="rs-shade">
      <section
        className="rs-card rs-confirm rs-onboarding"
        role="dialog"
        aria-modal="true"
        aria-label="Introdução ao RSend"
      >
        <div className="rs-steps" aria-label={`Etapa ${step + 1} de ${steps.length}`}>
          {steps.map((label, i) => (
            <span
              key={label}
              className={i === step ? "active" : i < step ? "done" : ""}
            >
              <i>{i + 1}</i>
              {label}
            </span>
          ))}
        </div>
        {step === 0 && (
          <>
            <div className="rs-onb-icon">
              <Scan size={26} />
            </div>
            <h2>Bem-vindo ao RSend</h2>
            <p>
              Copie arquivos entre o Mac, SSDs externos e o Google Drive com um explorador em
              dois painéis, fila de lotes e progresso em tempo real.
            </p>
            <ul className="rs-onb-list">
              <li>
                <HardDrive size={14} /> Envie e baixe pastas inteiras ou itens escolhidos.
              </li>
              <li>
                <ArrowLeftRight size={14} /> Monte filas e agende lotes sequenciais.
              </li>
              <li>
                <Cloud size={14} /> Clone pastas entre Drives sem passar pelo Mac.
              </li>
            </ul>
            <p className="rs-note">O RSend só copia. Nenhum arquivo é apagado ou substituído.</p>
          </>
        )}
        {step === 1 && (
          <>
            <h2>Conecte o Google Drive</h2>
            <p>
              A autorização é feita no navegador do Google e fica salva apenas neste computador. O
              RSend nunca guarda sua senha.
            </p>
            {hasDrive ? (
              <div className="rs-onb-drives">
                <p role="status" className="rs-note">
                  Escolha uma conta existente para começar ou conecte uma nova conta Google:
                </p>
                <div className="rs-presets" role="group" aria-label="Contas Google Drive disponíveis">
                  {drives.map((d) => (
                    <button
                      key={d}
                      type="button"
                      className={selectedDrive === d ? "rs-action" : "rs-secondary"}
                      aria-pressed={selectedDrive === d}
                      disabled={locked}
                      onClick={() => onSelectDrive?.(d)}
                    >
                      <Cloud size={14} /> {d}
                    </button>
                  ))}
                </div>
                <div>
                  <button
                    type="button"
                    className="rs-secondary"
                    disabled={locked}
                    onClick={onConnectDrive}
                  >
                    Conectar outra conta
                  </button>
                </div>
              </div>
            ) : (
              <button className="rs-action" disabled={locked} onClick={onConnectDrive}>
                Conectar Google Drive
              </button>
            )}
          </>
        )}
        {step === 2 && (
          <>
            <h2>Escolha a pasta do Mac</h2>
            <p>
              Selecione a pasta de trabalho (por exemplo, no SSD de ingest). Você poderá trocar a
              qualquer momento.
            </p>
            <p className="rs-workdir">{macBase || "Nenhuma pasta escolhida ainda."}</p>
            <button className="rs-secondary" disabled={locked} onClick={onPickFolder}>
              <FolderOpen size={14} /> Escolher pasta
            </button>
          </>
        )}
        {step === 3 && (
          <>
            <h2>Transferir</h2>
            <p>
              No Explorador, abra a pasta no painel esquerdo (Mac) e a pasta no painel direito
              (Drive). Marque os itens e use Enviar ou Baixar. Confira o resumo e confirme.
            </p>
            <p className="rs-note">
              Você pode arrastar itens entre os painéis e adicionar lotes à fila para copiar um
              após o outro.
            </p>
          </>
        )}
        <div className="rs-line">
          <button className="rs-link" onClick={onFinish}>
            Pular introdução
          </button>
          <div className="rs-line rs-right">
            {step > 0 && (
              <button className="rs-secondary" onClick={() => setStep(step - 1)}>
                Anterior
              </button>
            )}
            {step < steps.length - 1 ? (
              <button className="rs-action" autoFocus onClick={() => setStep(step + 1)}>
                Próximo <ArrowRight size={14} />
              </button>
            ) : (
              <button className="rs-action" autoFocus onClick={onFinish}>
                Começar
              </button>
            )}
          </div>
        </div>
      </section>
    </div>
  );
}
