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
import { SpeedChart } from "../live/SpeedChart";
import { useAppStore } from "../store/useAppStore";
import { formatBitsRate, formatRate, formatRatePair } from "../utils/format";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(async () => () => {}),
}));
vi.mock("@tauri-apps/plugin-opener", () => ({
  openUrl: vi.fn(),
  revealItemInDir: vi.fn(async () => undefined),
}));

const calls = vi.mocked(invoke);
const entry = (Name: string, IsDir = false, Size = 1024, ModTime = "2026-01-02T12:00:00Z") => ({
  Name,
  IsDir,
  Size,
  ModTime,
});

beforeEach(() => {
  localStorage.clear();
  localStorage.setItem(ONBOARDING_KEY, "done");
  useAppStore.setState(useAppStore.getInitialState(), true);
  calls.mockReset();
});

afterEach(cleanup);

describe("RSend 0.9.1 — Unidades adaptativas e ausência de amostragem", () => {
  it("formata taxas pequenas, médias e altas sem arredondar para 0 Mbps", () => {
    const bpsSmall = 942 / 22.4; // ~42,05 B/s
    expect(formatRate(bpsSmall)).toBe("42 B/s");
    expect(formatBitsRate(bpsSmall)).toBe("336 bps");
    expect(formatRatePair(bpsSmall)).toBe("42 B/s · 336 bps");

    expect(formatRate(125_400)).toBe("125,4 KB/s");
    expect(formatBitsRate(125_400)).toBe("1 Mbps");

    expect(formatRate(24_500_000)).toBe("24,5 MB/s");
    expect(formatBitsRate(24_500_000)).toBe("196 Mbps");

    expect(formatRate(1_250_000_000)).toBe("1,25 GB/s");
    expect(formatBitsRate(1_250_000_000)).toBe("10 Gbps");
  });

  it("diferencia ausência de amostra de pico medido em transferência pequena", async () => {
    calls.mockImplementation(async (cmd) => {
      if (cmd === "setup_rclone") {
        return { version: "rclone v1.76.0", root: null, drives: ["Estúdio"] };
      }
      if (cmd === "copy_status") {
        return {
          id: 7,
          active: false,
          status: "done",
          detail: "Concluído",
          source: "/Users/teste/SSD",
          destination: "Estúdio:Brutos",
          label: "nota.txt",
          bytes: 0,
          total: 942,
          files: 0,
          speed: 0,
          eta: null,
          completedBytes: 942,
          completedFiles: 1,
          group: 1,
          groups: 1,
          elapsedSeconds: 22.4,
          peakSpeed: 0,
        };
      }
      return null;
    });

    render(<Live onDemo={vi.fn()} />);
    await screen.findByText("rclone v1.76.0");
    fireEvent.click(screen.getByRole("button", { name: "Transferências" }));
    const current = screen.getByRole("region", { name: "Transferência atual" });
    expect(within(current).getByText("42 B/s · 336 bps")).toBeInTheDocument();
    expect(within(current).getByText("Sem amostra")).toBeInTheDocument();
    expect(within(current).queryByText(/0 Mbps/)).toBeNull();
  });

  it("remove o termo EWMA do SpeedChart e adapta unidade do topo", () => {
    render(
      <SpeedChart
        samples={[
          {
            elapsedMs: 1000,
            instantBps: 50_000,
            ewmaBps: 50_000,
            activeConnections: 1,
            activeFiles: 1,
            bufferMemoryBytes: 0,
          },
          {
            elapsedMs: 2000,
            instantBps: 80_000,
            ewmaBps: 65_000,
            activeConnections: 2,
            activeFiles: 1,
            bufferMemoryBytes: 0,
          },
        ]}
      />,
    );
    expect(screen.queryByText(/EWMA/i)).toBeNull();
    expect(screen.getByText(/média suavizada/i)).toBeInTheDocument();
    expect(screen.getByText(/640 Kbps/)).toBeInTheDocument();
  });
});

describe("RSend 0.9.1 — Arquivos ocultos no Explorador", () => {
  it("oculta .DS_Store e .localized por padrão e permite exibir sob demanda", async () => {
    calls.mockImplementation(async (cmd) => {
      if (cmd === "setup_rclone") {
        return { version: "rclone v1.76.0", root: null, drives: ["Estúdio"] };
      }
      if (cmd === "copy_status") return { id: 0, active: false };
      if (cmd === "select_folder") return "/Users/teste/SSD";
      if (cmd === "list_entries") {
        return [
          entry(".DS_Store", false, 6148),
          entry(".localized", false, 0),
          entry("Take01.mov", false, 4096),
        ];
      }
      return null;
    });

    render(<Live onDemo={vi.fn()} />);
    await screen.findByText("rclone v1.76.0");
    fireEvent.click(screen.getByText("Escolher pasta"));
    await screen.findByText("Take01.mov");

    const macPanel = screen.getByRole("region", { name: "Neste Mac" });
    expect(within(macPanel).queryByText(".DS_Store")).toBeNull();
    expect(within(macPanel).queryByText(".localized")).toBeNull();

    const toggle = within(macPanel).getByRole("button", { name: /2 oculto\(s\) · Mostrar/ });
    fireEvent.click(toggle);

    expect(within(macPanel).getByText(".DS_Store")).toBeInTheDocument();
    expect(within(macPanel).getByText(".localized")).toBeInTheDocument();

    fireEvent.click(within(macPanel).getByRole("button", { name: "Ocultar arquivos de sistema" }));
    expect(within(macPanel).queryByText(".DS_Store")).toBeNull();
  });
});

describe("RSend 0.9.1 — Onboarding e Contas independentes", () => {
  it("permite escolher uma conta existente ou conectar uma nova no onboarding", async () => {
    localStorage.removeItem(ONBOARDING_KEY);
    calls.mockImplementation(async (cmd) => {
      if (cmd === "setup_rclone") {
        return { version: "rclone v1.76.0", root: null, drives: ["Estúdio", "Backup"] };
      }
      if (cmd === "copy_status") return { id: 0, active: false };
      if (cmd === "list_entries") return [];
      return null;
    });

    render(<Live onDemo={vi.fn()} />);
    const dialog = within(await screen.findByRole("dialog", { name: "Introdução ao RSend" }));
    fireEvent.click(dialog.getByText("Próximo"));
    expect(dialog.getByRole("button", { name: "Estúdio" })).toBeInTheDocument();
    expect(dialog.getByRole("button", { name: "Backup" })).toBeInTheDocument();
    expect(dialog.getByRole("button", { name: "Conectar outra conta" })).toBeInTheDocument();

    fireEvent.click(dialog.getByRole("button", { name: "Backup" }));
    expect(dialog.getByRole("button", { name: "Backup" })).toHaveAttribute("aria-pressed", "true");

    fireEvent.click(dialog.getByRole("button", { name: "Conectar outra conta" }));
    expect(await screen.findByRole("dialog", { name: "Conectar Google Drive" })).toBeInTheDocument();
  });

  it("consulta contas de forma independente e permite tentar novamente apenas a conta com falha", async () => {
    let failA = true;
    calls.mockImplementation(async (cmd, args) => {
      if (cmd === "setup_rclone") {
        return { version: "rclone v1.76.0", root: null, drives: ["Conta A", "Conta B"] };
      }
      if (cmd === "copy_status") return { id: 0, active: false };
      if (cmd === "local_volumes") return [];
      if (cmd === "drive_account_info") {
        const drive = (args as { drive: string }).drive;
        if (drive === "Conta A") {
          if (failA) {
            return {
              drive: "Conta A",
              email: null,
              displayName: null,
              totalBytes: null,
              usedBytes: null,
              freeBytes: null,
              status: "unavailable",
              message: "Sem conexão com a internet ou falha de rede.",
            };
          }
          return {
            drive: "Conta A",
            email: "a@rive.com",
            displayName: null,
            totalBytes: 1000,
            usedBytes: 200,
            freeBytes: 800,
            status: "connected",
            message: null,
          };
        }
        return {
          drive: "Conta B",
          email: "b@rive.com",
          displayName: null,
          totalBytes: 1000,
          usedBytes: 100,
          freeBytes: 900,
          status: "connected",
          message: null,
        };
      }
      return null;
    });

    render(<Live onDemo={vi.fn()} />);
    await screen.findByText("rclone v1.76.0");
    fireEvent.click(screen.getByRole("button", { name: "Contas" }));

    const cardA = within(await screen.findByRole("article", { name: "Conta Conta A" }));
    const cardB = within(await screen.findByRole("article", { name: "Conta Conta B" }));

    expect(await cardB.findByText("b@rive.com")).toBeInTheDocument();
    expect(cardB.getByText("Conectada")).toBeInTheDocument();

    expect(await cardA.findByText("Indisponível")).toBeInTheDocument();
    const retryBtn = cardA.getByRole("button", { name: /Tentar novamente/ });
    failA = false;
    fireEvent.click(retryBtn);

    await waitFor(() => expect(cardA.getByText("a@rive.com")).toBeInTheDocument());
    expect(cardA.getByText("Conectada")).toBeInTheDocument();
  });

  it("exibe versão 0.9.1 e oculta selo DEV em build de produção", async () => {
    useAppStore.setState({
      systemInfo: {
        appName: "RSend",
        version: "0.9.1",
        os: "macos",
        arch: "aarch64",
        demoMode: false,
        isDev: false,
        backendStatus: "online",
        timestampMs: Date.now(),
      },
    });
    calls.mockImplementation(async (cmd) => {
      if (cmd === "setup_rclone") {
        return { version: "rclone v1.76.0", root: null, drives: [] };
      }
      if (cmd === "copy_status") return { id: 0, active: false };
      return null;
    });

    render(<Live onDemo={vi.fn()} />);
    await screen.findByText("rclone v1.76.0");
    expect(screen.getByText("v0.9.1")).toBeInTheDocument();
    expect(screen.queryByTitle("Build de desenvolvimento")).toBeNull();
  });
});
