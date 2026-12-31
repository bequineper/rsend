import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import type { SystemInfo } from "../types";

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export async function getSystemInfo(): Promise<SystemInfo> {
  if (!isTauriRuntime()) {
    return {
      appName: "RSend",
      version: "0.9.1",
      os: "macos",
      arch: "aarch64",
      demoMode: true,
      isDev: import.meta.env.DEV,
      backendStatus: "web-preview",
      timestampMs: Date.now(),
    };
  }
  return invoke<SystemInfo>("get_system_info");
}

export async function pingBackend(): Promise<string> {
  if (!isTauriRuntime()) {
    return "web-preview-ok";
  }
  return invoke<string>("ping_backend");
}

export async function pickLocalFolder(defaultPath?: string): Promise<string | null> {
  if (!isTauriRuntime()) {
    return "/Volumes/RIVE_RAID_01/Ingest";
  }
  const selected = await open({
    directory: true,
    multiple: false,
    defaultPath,
    title: "Selecionar pasta local",
  });
  return typeof selected === "string" ? selected : null;
}
