import "@testing-library/jest-dom/vitest";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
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
const entry = (Name: string, IsDir = false) => ({
  Name,
  IsDir,
  Size: 1212,
  ModTime: "2026-01-02T12:00:00Z",
});
const task = {
  id: 1,
  active: true,
  status: "running",
  detail: "Copiando",
  label: "Vídeo",
  bytes: 4096,
  total: 8192,
  speed: 100,
  files: 1,
  completedBytes: 0,
  completedFiles: 0,
  group: 1,
  groups: 1,
  eta: 30,
};
let running = false;
beforeEach(() => {
  running = false;
  localStorage.clear();
  localStorage.setItem(ONBOARDING_KEY, "done");
  useAppStore.setState(useAppStore.getInitialState(), true);
  calls.mockReset();
  calls.mockImplementation(async (cmd, args) => {
    if (cmd === "setup_rclone") return initial;
    if (cmd === "copy_status") return running ? task : { id: 0, active: false };
    if (cmd === "select_folder") return "/Users/teste/SSD";
    if (cmd === "list_entries") {
      const data = args as { drive: string | null; parts: string[] };
      if (data.drive)
        return data.parts.length
          ? [entry("Corte.mp4")]
          : [entry("Brutos", true)];
      return data.parts.length
        ? [entry("teste.wav")]
        : [entry("Destino", true), entry("Local.mov")];
    }
    if (cmd === "start_copy" || cmd === "start_clone") {
      running = true;
      return task;
    }
    if (cmd === "cancel_copy") return null;
    throw Error("IPC inesperado " + cmd);
  });
});
afterEach(cleanup);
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
it("não carrega conteúdo do Google antes de escolher uma conta", async () => {
  render(<Live onDemo={vi.fn()} />);
  await screen.findByText("rclone v1.75.2");
  expect(screen.queryByText("Clonar Drive")).toBeNull();
  expect(screen.queryByText("RIVE Produção")).toBeNull();
  expect(calls.mock.calls.some(([cmd]) => cmd === "list_entries")).toBe(false);
});
it("baixa para a subpasta aberta apenas depois da confirmação e permite cancelar", async () => {
  await open();
  fireEvent.click(screen.getByText("Destino"));
  await screen.findByText("teste.wav");
  fireEvent.click(screen.getByLabelText("Selecionar Brutos"));
  fireEvent.click(screen.getByText("Baixar"));
  const modal = within(screen.getByRole("dialog"));
  expect(modal.getByText("/Users/teste/SSD/Destino")).toBeTruthy();
  expect(calls.mock.calls.some(([cmd]) => cmd === "start_copy")).toBe(false);
  fireEvent.click(modal.getByText("Confirmar download"));
  await screen.findByText("Cancelar cópia");
  expect(calls).toHaveBeenCalledWith("start_copy", {
    request: {
      drive: "Estúdio",
      root: "/Users/teste/SSD",
      local: ["Destino"],
      remote: [],
      names: ["Brutos"],
      parallel: 8,
      mbps: 0,
      upload: false,
    },
  });
  expect(screen.getByText("Abrir demonstração")).toBeDisabled();
  fireEvent.click(screen.getByText("Cancelar cópia"));
  expect(calls).toHaveBeenCalledWith("cancel_copy", { id: 1 });
});
it("envia a seleção ao Drive correto com os limites escolhidos", async () => {
  await open();
  fireEvent.click(screen.getByText("Brutos"));
  await screen.findByText("Corte.mp4");
  fireEvent.click(screen.getByText("Configurações"));
  fireEvent.change(screen.getByLabelText("Arquivos simultâneos"), {
    target: { value: "4" },
  });
  fireEvent.change(screen.getByRole("combobox"), { target: { value: "25" } });
  fireEvent.click(
    screen.getByText("Explorador", { selector: "nav span span" }),
  );
  fireEvent.click(screen.getByText("Local.mov"));
  fireEvent.click(screen.getByText("Enviar"));
  fireEvent.click(screen.getByText("Voltar"));
  expect(calls.mock.calls.some(([cmd]) => cmd === "start_copy")).toBe(false);
  fireEvent.click(screen.getByText("Enviar"));
  fireEvent.click(screen.getByText("Confirmar envio"));
  await waitFor(() =>
    expect(calls).toHaveBeenCalledWith("start_copy", {
      request: {
        drive: "Estúdio",
        root: "/Users/teste/SSD",
        local: [],
        remote: ["Brutos"],
        names: ["Local.mov"],
        parallel: 4,
        mbps: 25,
        upload: true,
      },
    }),
  );
});
it("não oferece cópia quando o rclone está indisponível", async () => {
  calls.mockRejectedValueOnce("rclone não encontrado.");
  render(<Live onDemo={vi.fn()} />);
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "rclone não encontrado",
  );
  expect(screen.getByText("Enviar")).toBeDisabled();
  expect(screen.getByText("Baixar")).toBeDisabled();
});

it("clona entre duas conexões só após confirmação, sem pasta local", async () => {
  calls.mockResolvedValueOnce({ ...initial, drives: ["Estúdio", "Arquivo"] });
  render(<Live onDemo={vi.fn()} />);
  const mode = screen.getByRole("button", { name: "Drive → Drive" });
  await waitFor(() => expect(mode).toBeEnabled());
  fireEvent.click(mode);
  const src = screen.getByLabelText("Conexão de origem do Google Drive");
  const dst = screen.getByLabelText("Conexão de destino do Google Drive");
  fireEvent.change(src, { target: { value: "Estúdio" } });
  expect(within(dst).getByText("Estúdio (em uso)")).toBeDisabled();
  fireEvent.change(dst, { target: { value: "Arquivo" } });
  fireEvent.click(await screen.findByLabelText("Selecionar Brutos"));
  const button = screen.getByRole("button", { name: "Clonar" });
  await waitFor(() => expect(button).toBeEnabled());
  fireEvent.click(button);
  fireEvent.click(screen.getByText("Voltar"));
  expect(calls.mock.calls.some(([cmd]) => cmd === "start_clone")).toBe(false);
  fireEvent.click(button);
  fireEvent.click(screen.getByRole("button", { name: "Confirmar clonagem" }));
  await waitFor(() =>
    expect(calls).toHaveBeenCalledWith("start_clone", {
      request: {
        sourceDrive: "Estúdio",
        destinationDrive: "Arquivo",
        sourceParts: [],
        destinationParts: [],
        names: ["Brutos"],
        parallel: 8,
      },
    }),
  );
  expect(
    calls.mock.calls.some(
      ([cmd]) => cmd === "start_copy" || cmd === "select_folder",
    ),
  ).toBe(false);
});
