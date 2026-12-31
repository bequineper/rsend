import "@testing-library/jest-dom/vitest";
import { afterEach, expect, it } from "vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import {
  defaults,
  limits,
  loadPreferences,
  storageKey,
  validTuning,
} from "../live/tuning";
import { validateRequest } from "../live/queue";
import { Performance } from "../live/Performance";
afterEach(() => {
  cleanup();
  localStorage.clear();
});
it("mantém 64 arquivos e limita os buffers no pior caso", () => {
  const p = {
    ...defaults,
    parallel: 64,
    downloads: 64,
    tuning: {
      ...defaults.tuning,
      memory: 128,
      streams: 16,
      buffer: 64,
      uploadChunk: 128,
    },
  };
  expect(limits(p)).toEqual({ buffer: 1, chunk: 1, streams: 2, downBuffer: 1 });
  localStorage.setItem(storageKey, JSON.stringify(p));
  expect(loadPreferences()).toEqual(p);
  localStorage.setItem(storageKey, JSON.stringify({ ...p, downloads: 129 }));
  expect(loadPreferences()).toEqual(defaults);
});
it("valida a configuração persistida na fila", () => {
  const req = {
    root: "/tmp/SSD",
    drive: "Drive",
    local: [],
    remote: [],
    names: ["clip"],
    upload: false,
    mbps: 10000,
    parallel: 64,
    tuning: defaults.tuning,
  };
  expect(validateRequest(req)).toEqual(req);
  for (const patch of [
    { streams: 33 },
    { checkers: 0 },
    { uploadChunk: 7 },
    { fastList: 3 },
    { memory: 16384 },
    { retries: 0 },
    { buffer: 0 },
    { resume: "não" },
  ]) {
    const tuning = { ...defaults.tuning, ...patch };
    expect(validTuning(tuning)).toBe(false);
    expect(validateRequest({ ...req, tuning })).toBeNull();
  }
});
it("aplica os perfis e permite ajustes independentes", () => {
  function Host() {
    const [p, set] = useState(defaults);
    return <Performance prefs={p} change={set} />;
  }
  render(<Host />);
  expect(screen.getByText(/No modo Automático, o RSend prioriza o rclone padrão/)).toBeInTheDocument();
  fireEvent.click(screen.getByText("Avançado"));
  expect(screen.getByRole("option", { name: "Rclone Puro" })).toBeInTheDocument();
  fireEvent.click(screen.getByText("Vídeos grandes"));
  expect(screen.getByLabelText("Conexões por arquivo")).toHaveValue("16");
  expect(screen.getByLabelText(/Priorizar retomada/)).not.toBeChecked();
  fireEvent.change(screen.getByLabelText("Downloads simultâneos"), {
    target: { value: "64" },
  });
  expect(screen.getByLabelText("Uploads simultâneos")).toHaveValue("2");
  expect(screen.getByLabelText("Downloads simultâneos")).toHaveValue("64");
  fireEvent.click(screen.getByText("Muitos arquivos"));
  expect(screen.getByLabelText("Uploads simultâneos")).toHaveValue("64");
  expect(screen.getByLabelText("Downloads simultâneos")).toHaveValue("64");
  expect(screen.getByLabelText("Conexões por arquivo")).toHaveValue("1");
  fireEvent.click(screen.getByText("Restaurar padrões"));
  expect(screen.getByLabelText("Arquivos simultâneos")).toHaveValue("8");
});
