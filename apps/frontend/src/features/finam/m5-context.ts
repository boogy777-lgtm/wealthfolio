import { createContext, useContext } from "react";
import type { M5Settings, M5Status } from "@/adapters/tauri/finam";

export type Action = "manual" | "automatic" | "stop" | M5Settings;

export interface M5View {
  status: M5Status | null;
  busy: boolean;
  failed: boolean;
  sessionRevision: number;
  run: (action: Action) => void;
  reload: () => void;
}

export const M5Context = createContext<M5View | null>(null);
export const useM5 = () => useContext(M5Context);
