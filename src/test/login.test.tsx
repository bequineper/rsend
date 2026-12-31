import "@testing-library/jest-dom/vitest";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { ConnectDrive } from "../live/ConnectDrive";
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const calls = vi.mocked(invoke);
afterEach(() => {
  cleanup();
  calls.mockReset();
});

function enter() {
  const close = vi.fn();
  render(<ConnectDrive close={close} />);
  const button = screen.getByRole("button", { name: "Continuar com Google" });
  expect(button).toBeDisabled();
  fireEvent.change(screen.getByLabelText("Nome da conexão"), {
    target: { value: " RIVE Filmes " },
  });
  expect(calls).not.toHaveBeenCalled();
  return { close, button };
}
it("autoriza apenas após confirmação e retorna o nome", async () => {
  calls.mockResolvedValueOnce(null);
  const { close, button } = enter();
  fireEvent.click(button);
  await waitFor(() => expect(close).toHaveBeenCalledWith("RIVE Filmes"));
  expect(calls).toHaveBeenCalledExactlyOnceWith("connect_drive", {
    name: "RIVE Filmes",
  });
});
it("permite voltar sem iniciar OAuth", () => {
  const { close } = enter();
  fireEvent.click(screen.getByText("Voltar"));
  expect(close).toHaveBeenCalledOnce();
  expect(calls).not.toHaveBeenCalled();
});
it("mostra erro sem fechar o formulário", async () => {
  calls.mockRejectedValueOnce("Esse nome já existe.");
  const { close, button } = enter();
  fireEvent.click(button);
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "Esse nome já existe.",
  );
  expect(close).not.toHaveBeenCalled();
  expect(button).toBeEnabled();
});
it("cancela o login pendente sem iniciar transferências", async () => {
  let abort!: () => void;
  calls
    .mockImplementationOnce(
      () =>
        new Promise((_, reject) => {
          abort = () => reject("Conexão cancelada.");
        }),
    )
    .mockImplementationOnce(async () => {
      abort();
      return null;
    });
  const { close, button } = enter();
  fireEvent.click(button);
  expect(button).toBeDisabled();
  fireEvent.click(screen.getByText("Cancelar login"));
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "Conexão cancelada.",
  );
  expect(calls.mock.calls.map(([cmd]) => cmd)).toEqual([
    "connect_drive",
    "cancel_login",
  ]);
  expect(close).not.toHaveBeenCalled();
});
