import "@testing-library/jest-dom/vitest";
import { afterEach, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { Performance } from "../live/Performance";
import { PerformanceLab } from "../live/PerformanceLab";
import { SpeedChart } from "../live/SpeedChart";
import { defaults, validTuning } from "../live/tuning";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(async (cmd: string) => {
    if (cmd === "get_engine_diagnostics") {
      return {
        memory: {
          totalBytes: 8 * 1024 ** 3,
          availableBytes: 4 * 1024 ** 3,
          pressureRatio: 0.5,
          detected: true,
        },
        automaticBudgetMib: 256,
        maxPerformanceBudgetMib: 384,
        economicBudgetMib: 128,
        rcloneVersion: "v1.76.0",
        learnedProfiles: 2,
      };
    }
    if (cmd === "perf_lab_status") {
      return {
        active: false,
        step: 0,
        totalSteps: 0,
        currentLabel: "",
        error: null,
        currentResults: [],
        latestReport: null,
        history: [],
      };
    }
    return null;
  }),
}));

afterEach(() => {
  cleanup();
});

it("exige consentimento explícito antes de habilitar os botões do Performance Lab", () => {
  render(<PerformanceLab />);
  const quickBtn = screen.getByRole("button", { name: /Teste Rápido/i });
  const fullBtn = screen.getByRole("button", { name: /Teste Completo/i });
  expect(quickBtn).toBeDisabled();
  expect(fullBtn).toBeDisabled();

  fireEvent.click(screen.getByRole("checkbox"));
  expect(quickBtn).not.toBeDisabled();
  expect(fullBtn).not.toBeDisabled();

  fireEvent.click(screen.getByRole("button", { name: /Teste Personalizado/i }));
  expect(screen.getByLabelText("Banda simulada")).toBeInTheDocument();
  expect(screen.getByLabelText("Latência RTT")).toBeInTheDocument();
});

it("renderiza gráfico SVG de velocidade quando há amostras suficientes", () => {
  const { container } = render(
    <SpeedChart
      samples={[
        {
          elapsedMs: 1000,
          instantBps: 10_000_000,
          ewmaBps: 10_000_000,
          activeConnections: 4,
          activeFiles: 1,
          bufferMemoryBytes: 8 * 1024 * 1024,
        },
        {
          elapsedMs: 2000,
          instantBps: 25_000_000,
          ewmaBps: 18_000_000,
          activeConnections: 8,
          activeFiles: 1,
          bufferMemoryBytes: 16 * 1024 * 1024,
        },
      ]}
    />,
  );
  expect(container.querySelector("svg")).toBeInTheDocument();
  expect(screen.getByText(/8 fluxo\(s\)/)).toBeInTheDocument();
});

it("permite alternar entre modos Econômico, Desempenho Máximo e validar Tuning com campos v2", () => {
  function Host() {
    const [p, set] = useState(defaults);
    return <Performance prefs={p} change={set} />;
  }
  render(<Host />);
  fireEvent.click(screen.getByRole("button", { name: /Econômico/i }));
  expect(screen.getByLabelText("Arquivos simultâneos")).toHaveValue("4");
  fireEvent.click(screen.getByRole("button", { name: /Desempenho Máximo/i }));
  expect(screen.getByLabelText("Arquivos simultâneos")).toHaveValue("16");

  expect(
    validTuning({
      ...defaults.tuning,
      mode: "max_performance",
      engine: "native_rust",
      protocol: "http1_only",
      adaptive: true,
    }),
  ).toBe(true);
  expect(
    validTuning({
      ...defaults.tuning,
      engine: "invalido",
    }),
  ).toBe(false);
});
