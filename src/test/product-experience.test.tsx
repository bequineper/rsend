import "@testing-library/jest-dom/vitest";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { Live } from "../live/Live";
import { ONBOARDING_KEY } from "../live/Onboarding";
import { loadQueue } from "../live/queue";
import { HISTORY_KEY, loadHistory } from "../live/history";
import { useAppStore } from "../store/useAppStore";
import { invoke } from "@tauri-apps/api/core";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(async () => () => {}),
}));
vi.mock("@tauri-apps/plugin-opener", () => ({
  openUrl: vi.fn(),
  revealItemInDir: vi.fn(async () => undefined),
}));
const calls = vi.mocked(invoke);
const initial = { version: "rclone v1.75.2", root: null, drives: ["Estúdio"] };
const entry = (Name: string, IsDir = false, Size = 1212, ModTime = "2026-01-02T12:00:00Z") => ({
  Name,
  IsDir,
  Size,
  ModTime,
});
let running = false;
let finished: Record<string, unknown> | null = null;
let account: Record<string, unknown>;

beforeEach(() => {
  running = false;
  finished = null;
  account = {
    drive: "Estúdio",
    email: "rive@example.com",
    displayName: null,
    totalBytes: 100_000_000_000,
    usedBytes: 40_000_000_000,
    freeBytes: 60_000_000_000,
    status: "connected",
    message: null,
  };
  localStorage.clear();
  localStorage.setItem(ONBOARDING_KEY, "done");
  useAppStore.setState(useAppStore.getInitialState(), true);
  calls.mockReset();
  calls.mockImplementation(async (cmd, args) => {
    if (cmd === "setup_rclone") return initial;
    if (cmd === "copy_status") {
      if (running) return activeTask;
      if (finished) return finished;
      return { id: 0, active: false };
    }
    if (cmd === "select_folder") return "/Users/teste/SSD";
    if (cmd === "list_entries") {
      const data = args as { drive: string | null; parts: string[] };
      if (data.drive)
        return data.parts.length ? [entry("Corte.mp4", false, 900)] : [entry("Brutos", true, 0)];
      if (!data.parts.length)
        return [
          entry("Destino", true, 0),
          entry("Local.mov", false, 3000),
          entry("Beta.mov", false, 1000),
          entry("Gama.mov", false, 2000),
        ];
      return [entry("teste.wav")];
    }
    if (cmd === "create_folder") return "/Users/teste/SSD/Nova";
    if (cmd === "drive_account_info") return account;
    if (cmd === "local_volumes")
      return [
        {
          name: "RIVE_SSD",
          path: "/Volumes/RIVE_SSD",
          totalBytes: 1_000_000_000_000,
          freeBytes: 250_000_000_000,
          external: true,
        },
      ];
    if (cmd === "start_copy") {
      running = true;
      return activeTask;
    }
    if (cmd === "cancel_copy" || cmd === "reconnect_drive" || cmd === "connect_drive") return null;
    throw Error("IPC inesperado " + cmd);
  });
});
afterEach(cleanup);

const activeTask = {
  id: 1,
  active: true,
  status: "running",
  detail: "Copiando",
  source: "Estúdio:Brutos",
  destination: "/Users/teste/SSD/Destino",
  label: "Brutos",
  bytes: 4096,
  total: 8192,
  speed: 4_000_000,
  files: 1,
  completedBytes: 0,
  completedFiles: 0,
  group: 1,
  groups: 1,
  eta: 30,
  engine: "Rclone puro (padrão)",
  resumedBytes: 512,
  elapsedSeconds: 1,
  peakSpeed: 4_000_000,
};

async function open() {
  render(<Live onDemo={vi.fn()} />);
  await screen.findByText("rclone v1.75.2");
  fireEvent.click(screen.getByText("Escolher pasta"));
  await screen.findByText("Local.mov");
  fireEvent.change(screen.getByLabelText("Conexão do Google Drive"), {
    target: { value: "Estúdio" },
  });
  await screen.findByText("Brutos");
}
const macPanel = () => screen.getByRole("region", { name: "Neste Mac" });
const drivePanel = () => screen.getByRole("region", { name: "Google Drive" });
const names = (panel: HTMLElement) =>
  Array.from(panel.querySelectorAll(".rs-item .rs-entry-label span, .rs-item button span"))
    .map((s) => s.textContent);

describe("Explorador 0.9", () => {
  it("mostra breadcrumbs e permite voltar e avançar", async () => {
    await open();
    fireEvent.click(screen.getByText("Destino"));
    await screen.findByText("teste.wav");
    const crumbs = within(macPanel()).getByRole("navigation", { name: "Caminho atual" });
    expect(crumbs).toHaveTextContent("SSD/Destino");
    const back = within(macPanel()).getByRole("button", { name: "Voltar à pasta anterior" });
    const forward = within(macPanel()).getByRole("button", { name: "Ir para a próxima pasta" });
    expect(forward).toBeDisabled();
    fireEvent.click(back);
    await screen.findByText("Local.mov");
    expect(screen.queryByText("teste.wav")).toBeNull();
    fireEvent.click(forward);
    await screen.findByText("teste.wav");
    // clicar em um breadcrumb volta direto à raiz
    fireEvent.click(within(crumbs).getByText("SSD"));
    await screen.findByText("Local.mov");
  });

  it("seleciona com Shift, Ctrl+A e Esc, mostrando quantidade e tamanho", async () => {
    await open();
    fireEvent.click(screen.getByText("Beta.mov"));
    fireEvent.click(screen.getByText("Local.mov"), { shiftKey: true });
    const foot = macPanel().querySelector("footer")!.textContent;
    expect(foot).toMatch(/3 selecionados · \d.\d KB/);
    fireEvent.keyDown(macPanel(), { key: "a", ctrlKey: true });
    expect(within(macPanel()).getByText(/4 selecionados/)).toBeTruthy();
    fireEvent.keyDown(macPanel(), { key: "Escape" });
    expect(within(macPanel()).getByText(/nada selecionado/)).toBeTruthy();
    fireEvent.click(screen.getByText("Gama.mov"), { ctrlKey: true });
    expect(within(macPanel()).getByText(/1 selecionado/)).toBeTruthy();
    fireEvent.click(screen.getByText("Gama.mov"), { ctrlKey: true });
    expect(within(macPanel()).getByText(/nada selecionado/)).toBeTruthy();
  });

  it("distingue o tamanho de arquivos do conteúdo ainda não calculado de pastas", async () => {
    await open();
    fireEvent.click(screen.getByLabelText("Selecionar Destino"));
    fireEvent.click(screen.getByLabelText("Selecionar Local.mov"));
    fireEvent.click(screen.getByText("Enviar"));
    const dialog = within(screen.getByRole("dialog", { name: "Confirmar cópia" }));
    expect(dialog.getByText("1 arquivo · 1 pasta · 2.9 KB (parcial)")).toBeTruthy();
    expect(calls.mock.calls.some(([cmd]) => cmd === "start_copy")).toBe(false);
  });

  it("ordena por nome, tamanho e data com pastas primeiro", async () => {
    await open();
    const list = () => names(macPanel());
    expect(list()).toEqual(["Destino", "Beta.mov", "Gama.mov", "Local.mov"]);
    const head = within(macPanel()).getByText("Tamanho").closest("button")!;
    fireEvent.click(head);
    expect(list()).toEqual(["Destino", "Beta.mov", "Gama.mov", "Local.mov"]);
    expect(head).toHaveAttribute("aria-sort", "ascending");
    fireEvent.click(head);
    expect(list()).toEqual(["Destino", "Local.mov", "Gama.mov", "Beta.mov"]);
    expect(head).toHaveAttribute("aria-sort", "descending");
  });

  it("cria pasta apenas com confirmação e sem sobrescrever", async () => {
    await open();
    fireEvent.click(within(macPanel()).getByRole("button", { name: "Nova pasta" }));
    const dialog = within(screen.getByRole("dialog", { name: "Nova pasta" }));
    expect(dialog.getByRole("button", { name: "Criar pasta" })).toBeDisabled();
    fireEvent.change(dialog.getByLabelText("Nome da pasta"), { target: { value: "Dia 01" } });
    expect(calls.mock.calls.some(([cmd]) => cmd === "create_folder")).toBe(false);
    fireEvent.click(dialog.getByRole("button", { name: "Criar pasta" }));
    await screen.findByText("Pasta “Dia 01” criada.");
    expect(calls).toHaveBeenCalledWith("create_folder", {
      root: "/Users/teste/SSD",
      drive: null,
      parts: [],
      name: "Dia 01",
    });
  });

  it("oferece menu de contexto sem opção de exclusão", async () => {
    await open();
    fireEvent.contextMenu(screen.getByText("Local.mov"));
    const menu = within(screen.getByRole("menu"));
    expect(menu.getByRole("menuitem", { name: "Selecionar todos" })).toBeTruthy();
    expect(menu.getByRole("menuitem", { name: "Nova pasta…" })).toBeTruthy();
    expect(menu.getByRole("menuitem", { name: "Atualizar" })).toBeTruthy();
    expect(menu.getByRole("menuitem", { name: "Enviar para o Google Drive" })).toBeEnabled();
    expect(screen.queryByRole("menuitem", { name: /excluir|apagar|remover/i })).toBeNull();
    fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.queryByRole("menu")).toBeNull();
  });

  function makeDrag() {
    const store: Record<string, string> = {};
    const types: string[] = [];
    return {
      types,
      effectAllowed: "none",
      dropEffect: "none",
      setData(k: string, v: string) {
        types.push(k);
        store[k] = v;
      },
      getData(k: string) {
        return store[k] ?? "";
      },
    };
  }

  it("soltar no próprio painel não propõe transferência invertida", async () => {
    await open();
    for (const [name, panel] of [["Local.mov", macPanel()], ["Brutos", drivePanel()]] as const) {
      const dataTransfer = makeDrag();
      fireEvent.dragStart(screen.getByText(name), { dataTransfer });
      fireEvent.dragOver(panel, { dataTransfer });
      fireEvent.drop(panel, { dataTransfer });
      expect(screen.queryByRole("dialog")).toBeNull();
    }
  });

  it.each([
    ["Local.mov", "Brutos", "Estúdio:/Brutos"],
    ["Brutos", "Destino", "/Users/teste/SSD/Destino"],
  ])("soltar %s na subpasta %s confirma o caminho exato", async (name, folder, path) => {
    await open();
    const dataTransfer = makeDrag();
    fireEvent.dragStart(screen.getByText(name), { dataTransfer });
    fireEvent.dragOver(screen.getByText(folder), { dataTransfer });
    fireEvent.drop(screen.getByText(folder), { dataTransfer });
    const dialog = within(screen.getByRole("dialog", { name: "Confirmar cópia" }));
    expect(dialog.getByText(path)).toBeTruthy();
    expect(dialog.getByText(name)).toBeTruthy();
    expect(calls.mock.calls.some(([cmd]) => cmd === "start_copy")).toBe(false);
  });

  it("mantém todos os arquivos selecionados ao soltar em uma pasta", async () => {
    await open();
    fireEvent.click(screen.getByLabelText("Selecionar Local.mov"));
    fireEvent.click(screen.getByLabelText("Selecionar Beta.mov"));
    const dataTransfer = makeDrag();
    fireEvent.dragStart(screen.getByText("Local.mov"), { dataTransfer });
    fireEvent.drop(screen.getByText("Brutos"), { dataTransfer });
    const dialog = within(screen.getByRole("dialog", { name: "Confirmar cópia" }));
    expect(dialog.getByText("2 arquivos · 3.9 KB")).toBeTruthy();
    expect(dialog.getByText("Estúdio:/Brutos")).toBeTruthy();
    expect(dialog.getByText("Local.mov")).toBeTruthy();
    expect(dialog.getByText("Beta.mov")).toBeTruthy();
    fireEvent.click(dialog.getByText("Voltar"));
    expect(calls.mock.calls.some(([cmd]) => cmd === "start_copy")).toBe(false);
  });

  it("descarta o arraste se a origem mudou antes de soltar", async () => {
    await open();
    const dataTransfer = makeDrag();
    fireEvent.dragStart(screen.getByText("Local.mov"), { dataTransfer });
    fireEvent.click(screen.getByText("Destino"));
    await screen.findByText("teste.wav");
    fireEvent.drop(drivePanel(), { dataTransfer });
    expect(screen.getByText(/A pasta de origem mudou/)).toBeTruthy();
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("arrastar do Mac para o Drive abre a confirmação", async () => {
    await open();
    const dataTransfer = makeDrag();
    fireEvent.dragStart(screen.getByText("Local.mov"), { dataTransfer });
    fireEvent.dragOver(drivePanel(), { dataTransfer });
    fireEvent.drop(drivePanel(), { dataTransfer });
    const dialog = within(await screen.findByRole("dialog", { name: "Confirmar cópia" }));
    expect(dialog.getByText("Local.mov")).toBeTruthy();
    expect(dialog.getByText("Enviar para o Google Drive?")).toBeTruthy();
    expect(calls.mock.calls.some(([cmd]) => cmd === "start_copy")).toBe(false);
  });

  it("mostra erro amigável e permite voltar à raiz", async () => {
    await open();
    calls.mockImplementation(async (cmd, args) => {
      if (cmd === "list_entries") {
        const parts = (args as { parts: string[] }).parts;
        if (parts.length) throw "Falha de conexão. Confira a rede e tente novamente.";
        return [entry("Destino", true, 0), entry("Local.mov", false, 3000)];
      }
      if (cmd === "setup_rclone") return initial;
      return null;
    });
    fireEvent.click(screen.getByText("Destino"));
    const alert = await within(macPanel()).findByRole("alert");
    expect(alert).toHaveTextContent("Não foi possível abrir esta pasta");
    fireEvent.click(within(alert).getByText("Voltar à raiz"));
    await screen.findByText("Local.mov");
  });

  it("memoriza a última pasta válida do painel", async () => {
    await open();
    fireEvent.click(screen.getByText("Destino"));
    await screen.findByText("teste.wav");
    expect(localStorage.getItem("rsend.live.pane.mac.v1")).toBe('["Destino"]');
  });
});

describe("Introdução e configurações", () => {
  it("mostra a introdução em 4 etapas, permite pular e reabrir", async () => {
    localStorage.removeItem(ONBOARDING_KEY);
    render(<Live onDemo={vi.fn()} />);
    const dialog = within(await screen.findByRole("dialog", { name: "Introdução ao RSend" }));
    expect(dialog.getByText("Bem-vindo ao RSend")).toBeTruthy();
    fireEvent.click(dialog.getByText("Pular introdução"));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(localStorage.getItem(ONBOARDING_KEY)).toBe("done");

    await screen.findByText("rclone v1.75.2");
    fireEvent.click(screen.getByText("Configurações"));
    fireEvent.click(screen.getByRole("tab", { name: "Geral" }));
    fireEvent.click(screen.getByText("Ver introdução novamente"));
    expect(await screen.findByRole("dialog", { name: "Introdução ao RSend" })).toBeTruthy();
  });

  it("percorre as etapas até Começar", async () => {
    localStorage.removeItem(ONBOARDING_KEY);
    render(<Live onDemo={vi.fn()} />);
    const dialog = within(await screen.findByRole("dialog", { name: "Introdução ao RSend" }));
    fireEvent.click(dialog.getByText("Próximo"));
    expect(dialog.getByText("Conecte o Google Drive")).toBeTruthy();
    fireEvent.click(dialog.getByText("Próximo"));
    expect(dialog.getByText("Escolha a pasta do Mac")).toBeTruthy();
    fireEvent.click(dialog.getByText("Próximo"));
    expect(dialog.getByRole("heading", { name: "Transferir" })).toBeTruthy();
    fireEvent.click(dialog.getByText("Começar"));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("configurações por categoria com Transferências como padrão", async () => {
    await open();
    fireEvent.click(screen.getByText("Configurações"));
    const tabs = screen.getAllByRole("tab").map((t) => t.textContent);
    expect(tabs).toEqual([
      "Geral",
      "Transferências",
      "Contas",
      "Notificações",
      "Avançado",
      "Sobre",
    ]);
    expect(screen.getByRole("tab", { name: "Transferências" })).toHaveAttribute(
      "aria-selected",
      "true",
    );
    expect(screen.getByLabelText("Arquivos simultâneos")).toBeTruthy();
    fireEvent.click(screen.getByRole("tab", { name: "Sobre" }));
    expect(within(screen.getByRole("tabpanel")).getByText("rclone v1.75.2")).toBeTruthy();
    fireEvent.click(screen.getByRole("tab", { name: "Notificações" }));
    const badge = screen.getByLabelText("Contador na barra lateral");
    expect(badge).toBeChecked();
    fireEvent.click(badge);
    expect(badge).not.toBeChecked();
  });
});

describe("Contas", () => {
  it("mostra e-mail, espaço usado e volumes, sem expor tokens", async () => {
    await open();
    fireEvent.click(screen.getByRole("button", { name: "Contas" }));
    expect(await screen.findByText("rive@example.com")).toBeTruthy();
    expect(screen.getByText("Conectada")).toBeTruthy();
    expect(screen.getByLabelText("Espaço usado em Estúdio")).toHaveAttribute("value", "40");
    const card = within(screen.getByRole("article", { name: "Conta Estúdio" }));
    expect(card.getByText(/de .* · .* livres/)).toBeTruthy();
    expect(await screen.findByText("RIVE_SSD")).toBeTruthy();
    expect(screen.getByText("Externo")).toBeTruthy();
    expect(document.body.textContent).not.toMatch(/refresh_token|access_token|Bearer|ya29\./i);
    expect(
      calls.mock.calls.some(([cmd]) => cmd === "config_delete" || cmd === "config delete"),
    ).toBe(false);
  });

  it("sinaliza reconexão e reautoriza sem apagar a conexão", async () => {
    account = { ...account, status: "reauth", message: "A autorização expirou." };
    await open();
    fireEvent.click(screen.getByRole("button", { name: "Contas" }));
    expect(await screen.findByText("Requer reconexão")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Abrir no explorador" })).toBeDisabled();
    fireEvent.click(screen.getByRole("button", { name: "Reconectar" }));
    const dialog = within(screen.getByRole("dialog", { name: "Reconectar Google Drive" }));
    fireEvent.click(dialog.getByText("Reconectar com Google"));
    await waitFor(() => expect(calls).toHaveBeenCalledWith("reconnect_drive", { name: "Estúdio" }));
    expect(calls.mock.calls.some(([cmd]) => cmd === "connect_drive")).toBe(false);
  });
});

describe("Transferências", () => {
  async function download() {
    await open();
    fireEvent.click(screen.getByText("Destino"));
    await screen.findByText("teste.wav");
    fireEvent.click(screen.getByLabelText("Selecionar Brutos"));
    fireEvent.click(screen.getByText("Baixar"));
    fireEvent.click(screen.getByText("Confirmar download"));
    await screen.findByText("Cancelar cópia");
  }

  it("recupera uma cópia direta após reabrir sem iniciar automaticamente", async () => {
    await download();
    expect(loadQueue().recoveredRunning).toBe(1);
    cleanup();
    running = false;
    useAppStore.setState(useAppStore.getInitialState(), true);
    render(<Live onDemo={vi.fn()} />);
    await screen.findByText("rclone v1.75.2");
    fireEvent.click(screen.getByText("Transferências"));
    expect(await screen.findByText("Interrompido")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Reprocessar" })).toBeDisabled();
    expect(loadQueue().items[0].request.names).toEqual(["Brutos"]);
    expect(calls.mock.calls.filter(([cmd]) => cmd === "start_copy")).toHaveLength(1);
  });

  it("guarda o pedido só após a interrupção ser confirmada pelo motor", async () => {
    await download();
    fireEvent.click(screen.getByText("Interromper e guardar"));
    expect(calls).toHaveBeenCalledWith("cancel_copy", { id: activeTask.id });
    expect(screen.queryByText("Interrompido")).toBeNull();
    running = false;
    finished = { ...activeTask, active: false, status: "canceled", detail: "Interrompido pelo usuário" };
    await screen.findByText("Interrompido", {}, { timeout: 3500 });
    expect(loadQueue().recoveredRunning).toBe(0);
    expect(loadHistory()[0].status).toBe("saved");
    expect(screen.getByText("Guardado na fila")).toBeTruthy();
    expect(loadQueue().items).toHaveLength(1);
    expect(loadQueue().items[0].status).toBe("interrupted");
    expect(calls.mock.calls.filter(([cmd]) => cmd === "start_copy")).toHaveLength(1);
  });

  it("mantém o sucesso se a cópia terminar antes do pedido de interrupção", async () => {
    await download();
    fireEvent.click(screen.getByText("Interromper e guardar"));
    running = false;
    finished = { ...activeTask, active: false, status: "done", detail: "Finalizado" };
    await waitFor(() => expect(loadQueue().items).toEqual([]), { timeout: 3500 });
    expect(loadHistory()[0]?.status).toBe("done");
  });

  it("informa quando a recuperação não pode ser salva antes de iniciar", async () => {
    await open();
    fireEvent.click(screen.getByLabelText("Selecionar Local.mov"));
    fireEvent.click(screen.getByText("Enviar"));
    const write = vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
      throw new DOMException("Sem espaço", "QuotaExceededError");
    });
    try {
      fireEvent.click(screen.getByText("Confirmar envio"));
      await screen.findByText(/Não foi possível guardar o lote/);
      expect(calls.mock.calls.some(([cmd]) => cmd === "start_copy")).toBe(false);
    } finally {
      write.mockRestore();
    }
  });

  it("não guarda na fila uma cópia cancelada normalmente", async () => {
    await download();
    fireEvent.click(screen.getByText("Cancelar cópia"));
    running = false;
    finished = { ...activeTask, active: false, status: "canceled", detail: "Cancelada" };
    await waitFor(() => expect(loadQueue().items).toEqual([]), { timeout: 3500 });
    expect(loadHistory()[0]?.status).toBe("canceled");
  });

  it("remove o pedido temporário quando o motor recusa o início", async () => {
    await open();
    fireEvent.click(screen.getByLabelText("Selecionar Local.mov"));
    fireEvent.click(screen.getByText("Enviar"));
    calls.mockRejectedValueOnce("Disco indisponível");
    fireEvent.click(screen.getByText("Confirmar envio"));
    await screen.findByText("Disco indisponível");
    expect(loadQueue().items).toEqual([]);
  });

  it("não mostra retomada por byte para o rclone padrão", async () => {
    await download();
    expect(screen.queryByText(/reaproveitados da tentativa anterior/)).toBeNull();
    expect(screen.getByText(/Abrir destino no Finder/)).toBeTruthy();
    expect(screen.getByText(/Máxima/)).toBeTruthy();
  });

  it("registra o histórico ao concluir, filtra, refaz e limpa sem apagar arquivos", async () => {
    await download();
    running = false;
    finished = {
      ...activeTask,
      active: false,
      status: "done",
      detail: "Concluído",
      completedBytes: 4096,
      files: 0,
      elapsedSeconds: 2,
      peakSpeed: 4_000_000,
    };
    const history = within(screen.getByRole("region", { name: "Histórico de transferências" }));
    await waitFor(() => expect(history.getByText("Baixar para o Mac")).toBeTruthy(), {
      timeout: 4000,
    });
    expect(history.getAllByText("Concluído").length).toBeGreaterThan(0);
    expect(loadHistory()).toHaveLength(1);
    expect(loadQueue().items).toEqual([]);
    expect(localStorage.getItem(HISTORY_KEY)).toContain("Brutos");

    fireEvent.click(history.getByRole("button", { name: /Com erro/ }));
    expect(history.getByText("Nenhum registro neste filtro.")).toBeTruthy();
    fireEvent.click(history.getByRole("button", { name: /Todas/ }));

    fireEvent.click(history.getByText("Refazer lote"));
    expect(within(screen.getByRole("dialog", { name: "Confirmar cópia" })).getByText("Brutos")).toBeTruthy();
    fireEvent.click(screen.getByText("Voltar"));

    fireEvent.click(history.getByText("Limpar histórico"));
    expect(screen.getByText(/Os arquivos copiados não\s+são apagados/)).toBeTruthy();
    fireEvent.click(history.getByRole("button", { name: "Limpar histórico" }));
    await waitFor(() => expect(history.queryByText("Baixar para o Mac")).toBeNull());
    expect(loadHistory()).toEqual([]);
    expect(
      calls.mock.calls.some(([cmd]) => /delete|remove|purge/i.test(String(cmd))),
    ).toBe(false);
  });
});

describe("Histórico após reabrir o RSend", () => {
  const request = {
    root: "/Users/teste/SSD", local: [], remote: [], drive: "Estúdio",
    names: ["Brutos"], upload: false, parallel: 8, mbps: 0,
  };
  const saved = {
    id: "qa", kind: "copy", finishedAt: "2026-12-31T09:00:00Z", status: "done",
    title: "Baixar para o Mac", label: "Brutos", source: "Estúdio:",
    destination: request.root, detail: "", transferredBytes: 10, totalBytes: 10,
    files: 1, elapsedSeconds: 2, averageBps: 5, peakBps: 6, upload: false, request,
  };

  it("preserva o registro sem permitir repetir um pedido corrompido", () => {
    localStorage.setItem(HISTORY_KEY, JSON.stringify([
      { ...saved, request: { ...request, names: [".."] } },
      { ...saved, id: "ruim", elapsedSeconds: "2" },
      saved,
    ]));
    const records = loadHistory();
    expect(records).toHaveLength(2);
    expect(records[0].request).toBeUndefined();
    expect(records[1].request).toEqual(request);
  });

  it.each([
    ["/Users/teste/Outro", "Estúdio", /selecione a pasta original/i],
    [request.root, "Outro Drive", /conta original.*indisponível/i],
  ] as const)("impede repetição no contexto errado (%s, %s)", async (root, drive, message) => {
    localStorage.setItem(HISTORY_KEY, JSON.stringify([
      { ...saved, request: { ...request, root, drive } },
    ]));
    await open();
    fireEvent.click(screen.getByText("Transferências"));
    fireEvent.click(await screen.findByText("Refazer lote"));
    expect(screen.queryByRole("dialog", { name: "Confirmar cópia" })).toBeNull();
    expect(screen.getByText(message)).toBeTruthy();
    expect(calls.mock.calls.some(([cmd]) => cmd === "start_copy")).toBe(false);
  });
});

describe("Explorador por teclado", () => {
  it("busca no painel ativo e Esc volta à lista sem afetar o outro painel", async () => {
    await open();
    fireEvent.click(screen.getByLabelText("Selecionar Brutos"));
    fireEvent.keyDown(macPanel(), { key: "f", metaKey: true });
    const search = screen.getByLabelText("Buscar no Mac");
    expect(search).toHaveFocus();
    fireEvent.change(search, { target: { value: "beta" } });
    expect(screen.queryByText("Local.mov")).toBeNull();
    fireEvent.keyDown(search, { key: "Escape" });
    expect(search).toHaveValue("");
    expect(screen.getByText("Local.mov")).toBeTruthy();
    expect(screen.getByLabelText("Selecionar Brutos")).toBeChecked();
  });

  it("navega, alterna com espaço e ajusta o intervalo com Shift", async () => {
    await open();
    const beta = screen.getByText("Beta.mov").closest("button")!;
    const gama = screen.getByText("Gama.mov").closest("button")!;
    const local = screen.getByText("Local.mov").closest("button")!;
    fireEvent.keyDown(macPanel(), { key: "ArrowDown" });
    fireEvent.keyDown(document.activeElement!, { key: "ArrowDown" });
    expect(beta).toHaveFocus();
    fireEvent.keyDown(beta, { key: " " });
    expect(screen.getByLabelText("Selecionar Beta.mov")).toBeChecked();
    fireEvent.keyDown(beta, { key: "ArrowDown", shiftKey: true });
    expect(gama).toHaveFocus();
    fireEvent.keyDown(gama, { key: "ArrowDown", shiftKey: true });
    expect(screen.getByLabelText("Selecionar Local.mov")).toBeChecked();
    fireEvent.keyDown(local, { key: "ArrowUp", shiftKey: true });
    expect(screen.getByLabelText("Selecionar Local.mov")).not.toBeChecked();
    expect(screen.getByLabelText("Selecionar Gama.mov")).toBeChecked();
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("abre a pasta com Enter e sobe com Cmd+↑ sem iniciar cópia", async () => {
    await open();
    fireEvent.keyDown(screen.getByText("Destino"), { key: "Enter" });
    await screen.findByText("teste.wav");
    fireEvent.keyDown(macPanel(), { key: "ArrowUp", metaKey: true });
    await screen.findByText("Local.mov");
    expect(calls.mock.calls.some(([cmd]) => cmd === "start_copy")).toBe(false);
  });

  it("atravessa 200 itens e encontra termos sem acentos em qualquer ordem", async () => {
    await open();
    const items = Array.from({ length: 201 }, (_, i) => entry(`Câmera Sul ${i + 1}.mov`));
    calls.mockResolvedValueOnce(items);
    fireEvent.click(within(macPanel()).getByTitle("Atualizar pasta"));
    await screen.findByText("Câmera Sul 1.mov");
    fireEvent.keyDown(screen.getByText("Câmera Sul 200.mov"), { key: "ArrowDown" });
    expect((await screen.findByText("Câmera Sul 201.mov")).closest("button")).toHaveFocus();
    fireEvent.change(screen.getByLabelText("Buscar no Mac"), { target: { value: "201 camera" } });
    expect(names(macPanel())).toEqual(["Câmera Sul 201.mov"]);
  });
});

describe("Foco do Explorador", () => {
  it("preserva a edição na busca e desce ao primeiro resultado com a seta", async () => {
    await open();
    const input = screen.getByLabelText("Buscar no Mac");
    fireEvent.change(input, { target: { value: "mov" } });
    fireEvent.keyDown(input, { key: "a", metaKey: true });
    expect(screen.getByLabelText("Selecionar Beta.mov")).not.toBeChecked();
    fireEvent.keyDown(input, { key: "ArrowDown" });
    expect(screen.getByText("Beta.mov").closest("button")).toHaveFocus();
  });

  it("abre Nova pasta com o teclado sem interceptar a edição nem criar sem confirmação", async () => {
    await open();
    fireEvent.keyDown(drivePanel(), { key: "N", shiftKey: true, metaKey: true });
    const dialog = within(screen.getByRole("dialog", { name: "Nova pasta" }));
    const input = dialog.getByLabelText("Nome da pasta");
    fireEvent.change(input, { target: { value: "RIVE" } });
    fireEvent.keyDown(input, { key: "a", metaKey: true });
    expect(screen.getByLabelText("Selecionar Brutos")).not.toBeChecked();
    expect(calls.mock.calls.some(([cmd]) => cmd === "create_folder")).toBe(false);
  });
});
