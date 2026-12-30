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

type CandlePage = Awaited<ReturnType<NonNullable<HostAPI["quotes"]["getCandles"]>>>;
export const finam = {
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
