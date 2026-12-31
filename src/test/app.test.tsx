import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import App from "../App";
import { storageService } from "../services/storageService";
import { useAppStore } from "../store/useAppStore";

describe("RSend — Core & UI", () => {
  it("lists and sorts audiovisual files with folders first", () => {
    const items = storageService.listFolder("acc-local", "root");
    const sorted = storageService.sortAndFilter(items, "", "name", "asc");
    expect(sorted.length).toBeGreaterThan(0);
    expect(sorted[0].isFolder).toBe(true);
  });

  it("handles transfer queue pause, resume, and cancel", () => {
    const store = useAppStore.getState();
    const running = store.transfers.find((t) => t.status === "running");
    expect(running).toBeDefined();
    if (!running) return;

    store.pauseTransfer(running.id);
    expect(
      useAppStore.getState().transfers.find((t) => t.id === running.id)?.status,
    ).toBe("paused");

    store.resumeTransfer(running.id);
    expect(
      useAppStore.getState().transfers.find((t) => t.id === running.id)?.status,
    ).toBe("running");

    store.cancelTransfer(running.id);
    expect(
      useAppStore.getState().transfers.find((t) => t.id === running.id)?.status,
    ).toBe("canceled");
  });

  it("navigates across all 5 screens", () => {
    render(<App />);
    expect(screen.getByLabelText("RSend").querySelector("span")?.textContent).toBe("RSend");
    expect(screen.getByText("Explorador Duplo")).toBeTruthy();

    fireEvent.click(screen.getByText("Transferências"));
    expect(screen.getByText("Fila de Transferências")).toBeTruthy();

    fireEvent.click(screen.getByText("Clonar Drive"));
    expect(screen.getByText("Clonar Google Drive")).toBeTruthy();

    fireEvent.click(screen.getByText("Contas"));
    expect(screen.getByText("Contas e Volumes")).toBeTruthy();

    fireEvent.click(screen.getByText("Configurações"));
    expect(screen.getByText("Diagnóstico IPC Rust (Tauri 2)")).toBeTruthy();
  });
});
