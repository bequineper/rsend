import { isTauriRuntime } from "./ipc/tauriClient";
import { Live } from "./live/Live";
import { useEffect, useState } from "react";
import { DemoBanner } from "./components/DemoBanner";
import { Sidebar } from "./components/Sidebar";
import { AccountsScreen } from "./screens/AccountsScreen";
import { CloneDriveScreen } from "./screens/CloneDriveScreen";
import { ExplorerScreen } from "./screens/ExplorerScreen";
import { SettingsScreen } from "./screens/SettingsScreen";
import { TransfersScreen } from "./screens/TransfersScreen";
import { useAppStore } from "./store/useAppStore";

export function App() {
  const native = isTauriRuntime();
  const [demo, setDemo] = useState(!native);
  const { activeTab, initSystemInfo, tickTransfers, setActiveTab } =
    useAppStore();
  const changeMode = () => {
    setActiveTab("explorer");
    setDemo(!demo);
  };

  useEffect(() => {
    void initSystemInfo();
  }, [initSystemInfo]);

  useEffect(() => {
    if (!demo) return;
    const timer = window.setInterval(() => {
      tickTransfers();
    }, 1000);
    return () => window.clearInterval(timer);
  }, [demo, tickTransfers]);

  if (!demo) return <Live onDemo={changeMode} />;

  return (
    <div className="flex h-screen w-screen flex-col overflow-hidden bg-[#090a0c] text-zinc-100">
      <div
        data-tauri-drag-region
        className="rive-titlebar"
        aria-hidden="true"
      />
      <div className="flex min-h-0 flex-1 overflow-hidden">
        <Sidebar />
        <div className="flex flex-1 flex-col overflow-hidden">
          {native && import.meta.env.DEV && (
            <button
              className="bg-lime-400 py-1 font-semibold text-black"
              onClick={changeMode}
            >
              Sair da demonstração e voltar aos arquivos reais
            </button>
          )}
          <DemoBanner />
          <main className="flex-1 overflow-hidden">
            {activeTab === "explorer" && <ExplorerScreen />}
            {activeTab === "transfers" && <TransfersScreen />}
            {activeTab === "clone" && <CloneDriveScreen />}
            {activeTab === "accounts" && <AccountsScreen />}
            {activeTab === "settings" && <SettingsScreen />}
          </main>
        </div>
      </div>
    </div>
  );
}

export default App;
