import { listen, TauriEvent } from "@tauri-apps/api/event";
import type { HostAPI } from "@wealthfolio/addon-sdk";
import { BackendError } from "@/lib/backend-error";
import { invoke } from "./core";

export interface FinamStatus {
  readOnlyMode: boolean;
  connected: boolean;
  hasKey: boolean;
  quotesEnabled: boolean;
  streamEnabled: boolean;
  accountEnabled: boolean;
  delaySeconds: number | null;
  retryAt?: string | null;
  accounts: string[];
  selectedAccount: string | null;
  selectionVersion: string;
  snapshot: {
    accountId: string;
    asOf: string;
    positions: { symbol: string; quantity: string }[];
    balances: { currency: string; amount: string }[];
  } | null;
}

export interface M5Settings {
  symbol: "ALFA@MISX" | "BETA@MISX";
  days: 1 | 7 | 30;
  enabled: boolean;
}

export interface M5Status extends M5Settings {
  available: boolean;
  running: boolean;
  snapshot: {
    fresh: boolean;
    validUntil?: number | null;
    complete: boolean;
    gaps: number;
    asOf: number;
    lastStart: number | null;
    a: number | null;
    b: number | null;
  } | null;
}

type CandlePage = Awaited<ReturnType<NonNullable<HostAPI["quotes"]["getCandles"]>>>;
export const finam = {
  m5Status: () => invoke<M5Status | null>("finam_m5_status"),
  m5Configure: ({ symbol, days, enabled }: M5Settings) =>
    invoke<M5Status>("finam_m5_configure", { symbol, days, enabled }),
  m5Refresh: (automatic: boolean) => invoke<M5Status>("finam_m5_refresh", { automatic }),
  m5Stop: () => invoke<void>("finam_m5_stop"),
  onM5Change: (handler: () => void) => listen("finam-m5-changed", handler),
  onM5Inputs: (handler: () => void) => listen("finam-m5-inputs", handler),
  onSuspend: (handler: () => void) => listen(TauriEvent.WINDOW_SUSPENDED, handler),
  onResume: (handler: () => void) => listen(TauriEvent.WINDOW_RESUMED, handler),
  archive: (symbol: string, day: string) => invoke<CandlePage>("finam_archive", { symbol, day }),
  importM5: (symbol: string, day: string) =>
    invoke<{ inserted: number; corrected: number; unchanged: number }>("finam_import_m5", {
      symbol,
      day,
    }),
  status: () => invoke<FinamStatus>("finam_status"),
  connect: async (reuse: boolean, key?: string) => {
    if (!reuse && !key?.trim()) throw new BackendError("invalid_input");
    return invoke<FinamStatus>("finam_connect", { key: reuse ? null : key });
  },
  permissions: (quotes: boolean, stream: boolean, account: boolean) =>
    invoke<FinamStatus>("finam_set_permissions", { quotes, stream, account }),
  select: (accountId: string) => invoke<FinamStatus>("finam_select_account", { accountId }),
  refresh: (accountId: string, selectionVersion: string) =>
    invoke<FinamStatus>("finam_refresh_account", { accountId, selectionVersion }),
  disconnect: () => invoke<FinamStatus>("finam_disconnect"),
  remove: () => invoke<FinamStatus>("finam_delete"),
  quote: (symbol?: string) =>
    invoke<{ symbol: string; last: string }>("finam_quote", { symbol: symbol ?? null }),
  stream: () => invoke<{ last: string; close: string }>("finam_demo_stream"),
};
