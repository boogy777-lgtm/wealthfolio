import { invoke } from "./core";

export interface FinamStatus {
  connected: boolean;
  hasKey: boolean;
  quotesEnabled: boolean;
  streamEnabled: boolean;
  accountEnabled: boolean;
  delaySeconds: number | null;
  accounts: string[];
  selectedAccount: string | null;
  snapshot: {
    accountId: string;
    asOf: string;
    positions: { symbol: string; quantity: string }[];
    balances: { currency: string; amount: string }[];
  } | null;
}

// Only the simulator fixture can be provisioned. No key input is exposed to the UI.
export const finam = {
  status: () => invoke<FinamStatus>("finam_status"),
  connect: (reuse: boolean) =>
    invoke<FinamStatus>("finam_connect", { key: reuse ? null : "demo-readonly" }),
  permissions: (quotes: boolean, stream: boolean, account: boolean) =>
    invoke<FinamStatus>("finam_set_permissions", { quotes, stream, account }),
  select: (accountId: string) => invoke<FinamStatus>("finam_select_account", { accountId }),
  refresh: (accountId: string) => invoke<FinamStatus>("finam_refresh_account", { accountId }),
  disconnect: () => invoke<FinamStatus>("finam_disconnect"),
  remove: () => invoke<FinamStatus>("finam_delete"),
  quote: () => invoke<{ symbol: string; last: string }>("finam_demo_quote"),
  stream: () => invoke<{ last: string; close: string }>("finam_demo_stream"),
};
