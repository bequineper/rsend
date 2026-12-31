// Salve em src/test/ na versão de demonstração do RIVE Transfer.
// Estes testes descrevem o comportamento esperado. Não usam rede ou arquivos reais.
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import App from "../App";
import { MOCK_FILES } from "../data/mockData";
import { useAppStore } from "../store/useAppStore";

const sample = MOCK_FILES["acc-local"].find((f) => f.id === "loc-3")!;
const state = useAppStore.getState;
const queue = (name: string, sizeBytes = sample.sizeBytes) =>
  state().enqueueTransfer(
    [{ ...sample, id: name, path: "/" + name, name, sizeBytes }],
    "acc-local", "acc-gdrive-prod", "upload",
  );

beforeEach(() => {
  useAppStore.setState(useAppStore.getInitialState(), true);
  useAppStore.setState({ transfers: [] });
});
afterEach(() => {
  cleanup();
  useAppStore.setState(useAppStore.getInitialState(), true);
});

describe("RIVE • destino e fila da demonstração", () => {
  it("preserva a subpasta aberta no painel de destino", async () => {
    await act(async () => { render(<App />); });
    fireEvent.doubleClick(screen.getByText("ENTREGAS_CLIENTES"));
    expect(state().rightPane.currentFolderId).toBe("gd-1");
    fireEvent.click(screen.getByText(sample.name));
    fireEvent.click(screen.getByRole("button", { name: "Enviar" }));
    expect(state().transfers[0]?.destPath).toBe("/ENTREGAS_CLIENTES/" + sample.name);
  });

  it("mantém o destino digitado ao criar a clonagem", async () => {
    useAppStore.setState({ activeTab: "clone" });
    await act(async () => { render(<App />); });
    fireEvent.change(screen.getByDisplayValue("/BRUTOS_2026_Q4"), {target: {value: "/RIVE_TESTE"}});
    fireEvent.click(screen.getByRole("button", { name: "Iniciar Clonagem" }));
    expect(state().transfers[0]?.destPath).toMatch(/^\/RIVE_TESTE(\/|$)/);
  });

  it("respeita o limite de uma tarefa ao adicionar dois lotes separados", () => {
    state().updateSettings({ parallelMode: "manual", simultaneousFiles: 1 });
    queue("A.mov");
    queue("B.mov");
    state().tickTransfers();
    expect(state().transfers.filter(j => j.status === "running")).toHaveLength(1);
  });

  it("limita a soma das velocidades das tarefas a 80 Mbps", () => {
    state().updateSettings({ parallelMode: "manual", simultaneousFiles: 2, bandwidthLimitMbps: 80 });
    queue("A.mov");
    queue("B.mov");
    state().tickTransfers();
    state().tickTransfers();
    const total = state().transfers.reduce((sum, job) => sum + job.speedMbps, 0);
    expect(total).toBeGreaterThan(0);
    expect(total).toBeLessThanOrEqual(80);
  });

  it("preserva o tamanho de arquivos de zero byte", () => {
    queue("vazio.mov", 0);
    expect(state().transfers[0].totalBytes).toBe(0);
  });
});

describe("RIVE • parâmetros da tarefa", () => {
  it("guarda o caminho do seletor e deixa claro que os arquivos são fictícios", async () => {
    await act(async () => { render(<App />); });
    await act(async () => {
      fireEvent.click(screen.getByTitle("Selecionar pasta local nativa"));
    });
    expect(state().leftPane.localBasePath).toBe("/Volumes/RIVE_RAID_01/Ingest");
    expect(screen.getByText(/arquivos fictícios/)).toBeTruthy();
    fireEvent.click(screen.getByText(sample.name));
    fireEvent.click(screen.getByRole("button", { name: "Enviar" }));
    expect(state().transfers[0].sourcePath).toBe("/Volumes/RIVE_RAID_01/Ingest/" + sample.name);
  });

  it("guarda a política de conflitos e o modo de clonagem na fila", async () => {
    useAppStore.setState({ activeTab: "clone" });
    await act(async () => { render(<App />); });
    fireEvent.change(screen.getByDisplayValue("Pular arquivos existentes"), {target: {value: "rename"}});
    fireEvent.click(screen.getByRole("button", { name: "Iniciar Clonagem" }));
    expect(state().transfers[0]).toMatchObject({conflictPolicy:"rename",serverSideOnly:true});
  });
});
