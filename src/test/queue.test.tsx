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
import { invoke } from "@tauri-apps/api/core";
import { Live } from "../live/Live";
import { ONBOARDING_KEY } from "../live/Onboarding";
import type { Job, Request } from "../live/browser";
import {
  QUEUE_STORAGE_KEY,
  checkBatchEligibility,
  loadQueue,
  moveQueueItem,
  removeQueueItem,
  saveQueue,
  validateRequest,
  type QueueItem,
} from "../live/queue";
import { useAppStore } from "../store/useAppStore";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(async () => () => {}),
}));
vi.mock("@tauri-apps/plugin-opener", () => ({
  openUrl: vi.fn(),
  revealItemInDir: vi.fn(async () => undefined),
}));

const calls = vi.mocked(invoke);

const baseRequest = (overrides: Partial<Request> = {}): Request => ({
  root: "/Users/teste/SSD",
  drive: "Estúdio",
  local: [],
  remote: [],
  upload: true,
  names: ["Local.mov"],
  parallel: 8,
  mbps: 0,
  ...overrides,
});

const entry = (Name: string, IsDir = false) => ({
  Name,
  IsDir,
  Size: 1212,
  ModTime: "2026-01-02T12:00:00Z",
});

function makeJob(overrides: Partial<Job> = {}): Job {
  return {
    id: 1,
    active: false,
    status: "done",
    detail: "Concluído",
    source: "/Users/teste/SSD",
    destination: "Estúdio:",
    group: 1,
    groups: 1,
    label: "Lote",
    bytes: 1024,
    total: 1024,
    files: 1,
    speed: 0,
    eta: null,
    completedFiles: 1,
    completedBytes: 1024,
    ...overrides,
  };
}

describe("RSend Fase 3 — Queue unit & validation", () => {
  beforeEach(() => {
    localStorage.clear();
  localStorage.setItem(ONBOARDING_KEY, "done");
  });

  it("preserva a fila anterior quando o armazenamento está cheio", () => {
    localStorage.setItem(QUEUE_STORAGE_KEY, "anterior");
    const spy = vi.spyOn(Storage.prototype, "setItem").mockImplementationOnce(() => {
      throw new DOMException("QuotaExceededError");
    });
    try {
      expect(saveQueue([], false)).toBe(false);
      expect(localStorage.getItem(QUEUE_STORAGE_KEY)).toBe("anterior");
    } finally {
      spy.mockRestore();
    }
  });

  it("valida estritamente payloads persistidos no localStorage e converte running para interrupted", () => {
    expect(validateRequest(baseRequest())).not.toBeNull();
    expect(validateRequest(baseRequest({ root: "relative/path" }))).toBeNull();
    expect(validateRequest(baseRequest({ root: "/Users/../etc" }))).toBeNull();
    expect(validateRequest(baseRequest({ names: ["../segredo"] }))).toBeNull();
    expect(validateRequest(baseRequest({ names: ["a/b"] }))).toBeNull();
    expect(validateRequest(baseRequest({ names: ["a", "a"] }))).toBeNull();
    expect(validateRequest(baseRequest({ parallel: 129 }))).toBeNull();
    expect(validateRequest(baseRequest({ mbps: -5 }))).toBeNull();

    localStorage.setItem(QUEUE_STORAGE_KEY, "{json-quebrado");
    expect(loadQueue().invalidStorage).toBe(true);

    const payload = {
      version: 1,
      pauseAfterBatch: true,
      items: [
        {
          id: "valid-running",
          status: "running",
          request: baseRequest({ names: ["Brutos"] }),
          createdAt: "2026-01-01T00:00:00.000Z",
          updatedAt: "2026-01-01T00:00:00.000Z",
        },
        {
          id: "valid-running", // id duplicado deve ser descartado
          status: "queued",
          request: baseRequest({ names: ["Outro.mov"] }),
          createdAt: "2026-01-01T00:00:00.000Z",
          updatedAt: "2026-01-01T00:00:00.000Z",
        },
        {
          id: "invalid-traversal",
          status: "queued",
          request: baseRequest({ remote: [".."] }),
          createdAt: "2026-01-01T00:00:00.000Z",
          updatedAt: "2026-01-01T00:00:00.000Z",
        },
      ],
    };
    localStorage.setItem(QUEUE_STORAGE_KEY, JSON.stringify(payload));
    const loaded = loadQueue();
    expect(loaded.invalidStorage).toBe(false);
    expect(loaded.pauseAfterBatch).toBe(true);
    expect(loaded.recoveredRunning).toBe(1);
    expect(loaded.discarded).toBe(2);
    expect(loaded.items).toHaveLength(1);
    expect(loaded.items[0].status).toBe("interrupted");
    expect(loaded.items[0].detail).toContain("--checksum --immutable");
  });

  it("reordena e remove apenas itens que não estão em execução", () => {
    const items: QueueItem[] = [
      {
        id: "1",
        status: "running",
        request: baseRequest({ names: ["A.mov"] }),
        createdAt: "2026-01-01T00:00:00.000Z",
        updatedAt: "2026-01-01T00:00:00.000Z",
      },
      {
        id: "2",
        status: "queued",
        request: baseRequest({ names: ["B.mov"] }),
        createdAt: "2026-01-01T00:00:00.000Z",
        updatedAt: "2026-01-01T00:00:00.000Z",
      },
      {
        id: "3",
        status: "queued",
        request: baseRequest({ names: ["C.mov"] }),
        createdAt: "2026-01-01T00:00:00.000Z",
        updatedAt: "2026-01-01T00:00:00.000Z",
      },
    ];
    expect(moveQueueItem(items, "2", -1).map((i) => i.id)).toEqual([
      "1",
      "2",
      "3",
    ]);
    const reordered = moveQueueItem(items, "3", -1);
    expect(reordered.map((i) => i.id)).toEqual(["1", "3", "2"]);
    expect(removeQueueItem(reordered, "1").map((i) => i.id)).toEqual([
      "1",
      "3",
      "2",
    ]);
    expect(removeQueueItem(reordered, "3").map((i) => i.id)).toEqual(["1", "2"]);
  });

  it("exige mesma raiz Mac aprovada e mesmo remote original", () => {
    const req = baseRequest({ root: "/Users/teste/SSD", drive: "Estúdio" });
    expect(
      checkBatchEligibility(req, "/Users/teste/SSD", "Estúdio", ["Estúdio"])
        .ok,
    ).toBe(true);
    expect(
      checkBatchEligibility(req, "/Users/teste/Outro", "Estúdio", ["Estúdio"])
        .needsMacRoot,
    ).toBe(true);
    expect(
      checkBatchEligibility(req, "/Users/teste/SSD", "Outro", [
        "Estúdio",
        "Outro",
      ]).needsRemoteSelect,
    ).toBe(true);
    expect(
      checkBatchEligibility(req, "/Users/teste/SSD", "Estúdio", ["Outro"])
        .missingRemote,
    ).toBe(true);
  });
});

describe("RSend Fase 3 — Live Queue Integration", () => {
  let setupResponse = {
    version: "rclone v1.75.2",
    root: null as string | null,
    drives: ["Estúdio", "Secundário"],
  };
  let pickedRoot = "/Users/teste/SSD";
  let currentJob: Job = { id: 0, active: false, status: "", detail: "", source: "", destination: "", group: 0, groups: 0, label: "", bytes: 0, total: 0, files: 0, speed: 0, eta: null, completedFiles: 0, completedBytes: 0 };
  let startQueueHandler: (req: Request, count: number) => Job;
  let pollHandler: () => Job;
  let startedRequests: Request[];

  beforeEach(() => {
    localStorage.clear();
  localStorage.setItem(ONBOARDING_KEY, "done");
    useAppStore.setState(useAppStore.getInitialState(), true);
    setupResponse = {
      version: "rclone v1.75.2",
      root: null,
      drives: ["Estúdio", "Secundário"],
    };
    pickedRoot = "/Users/teste/SSD";
    currentJob = makeJob({ id: 0, active: false, status: "" });
    startedRequests = [];
    startQueueHandler = (req, count) => {
      currentJob = makeJob({
        id: count,
        active: true,
        status: "running",
        detail: "Copiando",
        label: req.names[0],
      });
      return currentJob;
    };
    pollHandler = () => {
      if (currentJob.active) {
        currentJob = makeJob({
          id: currentJob.id,
          active: false,
          status: "done",
          detail: "Concluído",
        });
      }
      return currentJob;
    };

    calls.mockReset();
    calls.mockImplementation(async (cmd, args) => {
      if (cmd === "setup_rclone") return setupResponse;
      if (cmd === "copy_status") return pollHandler();
      if (cmd === "select_folder") return pickedRoot;
      if (cmd === "list_entries") {
        const data = args as { drive: string | null; parts: string[] };
        if (data.drive) {
          return data.parts.length
            ? [entry("Corte.mp4")]
            : [entry("Brutos", true)];
        }
        return data.parts.length
          ? [entry("teste.wav")]
          : [entry("Destino", true), entry("Local.mov")];
      }
      if (cmd === "start_copy") {
        const req = (args as { request: Request }).request;
        startedRequests.push(req);
        return startQueueHandler(req, startedRequests.length);
      }
      if (cmd === "cancel_copy") {
        currentJob = makeJob({
          id: currentJob.id,
          active: false,
          status: "canceled",
          detail: "Cancelado pelo usuário",
        });
        return null;
      }
      throw Error("IPC inesperado " + cmd);
    });
  });

  afterEach(cleanup);

  async function openExplorer() {
    render(<Live onDemo={vi.fn()} />);
    await screen.findByText("rclone v1.75.2");
    fireEvent.click(screen.getByText("Escolher pasta"));
    await screen.findByText("Local.mov");
    fireEvent.change(screen.getByLabelText("Conexão do Google Drive"), {
      target: { value: "Estúdio" },
    });
    await screen.findByText("Brutos");
  }

  async function enqueueFromExplorer(upload: boolean, itemName: string) {
    fireEvent.click(screen.getByLabelText(`Selecionar ${itemName}`));
    fireEvent.click(screen.getByText(upload ? "Enviar" : "Baixar"));
    const dialog = within(screen.getByRole("dialog"));
    expect(dialog.getByText(itemName)).toBeInTheDocument();
    fireEvent.click(dialog.getByText("Adicionar à fila"));
  }

  it("enfileira após confirmar caminhos/nomes, reordena, remove e executa em sequência somente após início explícito", async () => {
    await openExplorer();
    await enqueueFromExplorer(true, "Local.mov");
    await enqueueFromExplorer(false, "Brutos");

    expect(startedRequests).toHaveLength(0);
    expect(loadQueue().items).toHaveLength(2);

    fireEvent.click(screen.getByRole("button", { name: "Transferências" }));
    expect(screen.getByText("2 na fila · 0 concluído(s)")).toBeInTheDocument();

    // Reordena colocando o lote 2 (Brutos) antes do lote 1 (Local.mov)
    fireEvent.click(screen.getByRole("button", { name: "Subir lote 2" }));
    expect(loadQueue().items.map((i) => i.request.names[0])).toEqual([
      "Brutos",
      "Local.mov",
    ]);

    // Inicia explicitamente e confirma caminhos e nomes
    fireEvent.click(screen.getByRole("button", { name: "Iniciar fila" }));
    const confirmModal = within(screen.getByRole("dialog"));
    expect(confirmModal.getByText("/Users/teste/SSD · Estúdio")).toBeInTheDocument();
    expect(confirmModal.getByText("Brutos")).toBeInTheDocument();
    expect(confirmModal.getByText(/Local\.mov/)).toBeInTheDocument();
    expect(startedRequests).toHaveLength(0);

    fireEvent.click(confirmModal.getByText("Confirmar início"));

    await waitFor(() => {
      expect(startedRequests).toHaveLength(2);
    });
    expect(startedRequests[0].names).toEqual(["Brutos"]);
    expect(startedRequests[0].upload).toBe(false);
    expect(startedRequests[1].names).toEqual(["Local.mov"]);
    expect(startedRequests[1].upload).toBe(true);
    await screen.findByText("0 na fila · 2 concluído(s)");

    // Remove o segundo lote concluído da fila
    fireEvent.click(screen.getByRole("button", { name: "Remover lote 2" }));
    expect(loadQueue().items).toHaveLength(1);
  });

  it("pausa após lote quando configurado e retoma apenas com confirmação explícita", async () => {
    await openExplorer();
    await enqueueFromExplorer(true, "Local.mov");
    await enqueueFromExplorer(false, "Brutos");

    fireEvent.click(screen.getByRole("button", { name: "Transferências" }));
    fireEvent.click(screen.getByLabelText("Pausar após cada lote"));
    fireEvent.click(screen.getByRole("button", { name: "Iniciar fila" }));
    fireEvent.click(within(screen.getByRole("dialog")).getByText("Confirmar início"));

    await screen.findByText(
      "Fila pausada após concluir o lote. Clique em Retomar fila para continuar.",
    );
    expect(startedRequests).toHaveLength(1);
    expect(startedRequests[0].names).toEqual(["Local.mov"]);

    // Retoma explicitamente após desmarcar pausa
    fireEvent.click(screen.getByLabelText("Pausar após cada lote"));
    fireEvent.click(screen.getByRole("button", { name: "Retomar fila" }));
    fireEvent.click(within(screen.getByRole("dialog")).getByText("Confirmar retomada"));

    await waitFor(() => expect(startedRequests).toHaveLength(2));
    expect(startedRequests[1].names).toEqual(["Brutos"]);
  });

  it("para a fila em caso de erro no lote sem iniciar o próximo", async () => {
    pollHandler = () => {
      if (currentJob.active) {
        currentJob = makeJob({
          id: currentJob.id,
          active: false,
          status: "failed",
          detail: "Falha de rede simulada",
        });
      }
      return currentJob;
    };

    await openExplorer();
    await enqueueFromExplorer(true, "Local.mov");
    await enqueueFromExplorer(false, "Brutos");

    fireEvent.click(screen.getByRole("button", { name: "Transferências" }));
    fireEvent.click(screen.getByRole("button", { name: "Iniciar fila" }));
    fireEvent.click(within(screen.getByRole("dialog")).getByText("Confirmar início"));

    await screen.findByText(
      "Fila parada por erro no lote. Use Reprocessar para retomar manualmente (--checksum --immutable).",
    );
    expect(startedRequests).toHaveLength(1);
    const queueCard = screen.getByLabelText("Fila de transferências");
    expect(within(queueCard).getByText("Erro")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Reprocessar" })).toBeEnabled();
  });

  it("para a fila em caso de cancelamento sem iniciar o próximo lote", async () => {
    pollHandler = () => currentJob;

    await openExplorer();
    await enqueueFromExplorer(true, "Local.mov");
    await enqueueFromExplorer(false, "Brutos");

    fireEvent.click(screen.getByRole("button", { name: "Transferências" }));
    fireEvent.click(screen.getByRole("button", { name: "Iniciar fila" }));
    fireEvent.click(within(screen.getByRole("dialog")).getByText("Confirmar início"));

    await screen.findByText("Cancelar cópia");
    fireEvent.click(screen.getByText("Cancelar cópia"));

    await waitFor(
      () => {
        expect(
          screen.getByText(
            "Fila parada após cancelamento. Use Reprocessar para retomar manualmente (--checksum --immutable).",
          ),
        ).toBeInTheDocument();
      },
      { timeout: 2500 },
    );
    expect(startedRequests).toHaveLength(1);
    const queueCard = screen.getByLabelText("Fila de transferências");
    expect(within(queueCard).getByText("Cancelado")).toBeInTheDocument();
  });

  it("recupera fila persistida sem autoexecutar, exige mesma raiz Mac aprovada e remote original e permite retomada manual", async () => {
    saveQueue(
      [
        {
          id: "rec-1",
          status: "running",
          request: baseRequest({
            root: "/Users/teste/SSD",
            drive: "Estúdio",
            upload: false,
            names: ["Brutos"],
          }),
          createdAt: "2026-01-01T00:00:00.000Z",
          updatedAt: "2026-01-01T00:00:00.000Z",
        },
        {
          id: "rec-2",
          status: "queued",
          request: baseRequest({
            root: "/Users/teste/SSD",
            drive: "Estúdio",
            upload: true,
            names: ["Local.mov"],
          }),
          createdAt: "2026-01-01T00:00:00.000Z",
          updatedAt: "2026-01-01T00:00:00.000Z",
        },
      ],
      false,
    );

    render(<Live onDemo={vi.fn()} />);
    await screen.findByText("rclone v1.75.2");
    expect(startedRequests).toHaveLength(0);

    fireEvent.click(screen.getByRole("button", { name: "Transferências" }));
    expect(
      screen.getByText(
        "Fila recuperada sem autoexecução. 1 lote(s) interrompido(s) exigem retomada manual (rclone --checksum --immutable).",
      ),
    ).toBeInTheDocument();
    expect(screen.getByText("Interrompido")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Reprocessar" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Iniciar fila" })).toBeDisabled();

    // Tenta aprovar outra raiz Mac diferente da original -> continua bloqueado
    pickedRoot = "/Users/teste/OutroSSD";
    fireEvent.click(screen.getAllByRole("button", { name: "Escolher pasta" })[0]);
    await waitFor(() => {
      expect(
        screen.getAllByText(
          "Exige a mesma raiz Mac aprovada (/Users/teste/SSD) e o remote original (Estúdio).",
        ).length,
      ).toBeGreaterThan(0);
    });
    expect(screen.getByRole("button", { name: "Reprocessar" })).toBeDisabled();

    // Aprova a raiz Mac original e seleciona o remote original
    pickedRoot = "/Users/teste/SSD";
    fireEvent.click(screen.getAllByRole("button", { name: "Escolher pasta" })[0]);
    await waitFor(() => {
      expect(screen.getByRole("button", { name: "Reprocessar" })).toHaveAttribute(
        "title", "Exige o remote original (Estúdio) selecionado.",
      );
    });
    fireEvent.click(
      screen.getAllByRole("button", { name: "Selecionar Estúdio" })[0],
    );

    await waitFor(() => {
      expect(screen.getByRole("button", { name: "Reprocessar" })).toBeEnabled();
    });
    const reprocessButton = screen.getByRole("button", {
      name: "Reprocessar",
    });

    fireEvent.click(reprocessButton);
    const modal = within(screen.getByRole("dialog"));
    expect(modal.getByText(/--checksum --immutable/)).toBeInTheDocument();
    expect(modal.getByText(/Automático, Puro e Otimizado reprocessam via rclone/)).toBeInTheDocument();
    expect(modal.getByText("Brutos")).toBeInTheDocument();
    fireEvent.click(modal.getByText("Confirmar reprocessamento"));

    await waitFor(() => expect(startedRequests).toHaveLength(1));
    expect(startedRequests[0].names).toEqual(["Brutos"]);
    // Não auto-executa o segundo item (rec-2) após reprocessamento manual único
    await screen.findByText("Lote reprocessado com sucesso.");
    expect(startedRequests).toHaveLength(1);
  });
});
