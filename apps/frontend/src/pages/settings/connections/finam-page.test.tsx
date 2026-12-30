import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, fireEvent, render, renderHook, screen, waitFor } from "@testing-library/react";
import { DirectionProvider } from "@wealthfolio/ui";
import { Activity } from "react";
import { MemoryRouter } from "react-router-dom";
import { afterEach, expect, it, vi } from "vitest";
import { PrivacyProvider } from "@/context/privacy-context";
import { useBalancePrivacy } from "@/hooks/use-balance-privacy";
import type { FinamStatus } from "@/adapters/tauri/finam";
import { FinamPage } from "./finam-page";
import { BackendError } from "@/lib/backend-error";
import i18n from "i18next";

const api = vi.hoisted(() => ({
  status: vi.fn(),
  connect: vi.fn(),
  permissions: vi.fn(),
  quote: vi.fn(),
  archive: vi.fn(),
  importM5: vi.fn(),
  stream: vi.fn(),
  select: vi.fn(),
  refresh: vi.fn(),
  disconnect: vi.fn(),
  remove: vi.fn(),
}));
vi.mock("@/adapters", () => ({ finam: api }));
const connected: FinamStatus = {
  connected: true,
  readOnlyMode: false,
  selectionVersion: "selection-v1",
  hasKey: true,
  accounts: ["a", "b"],
  selectedAccount: null,
  accountEnabled: true,
  quotesEnabled: false,
  streamEnabled: false,
  delaySeconds: 0,
  snapshot: null,
};
const snapshot = {
  accountId: "b",
  positions: [{ symbol: "PAPER-B", quantity: "7" }],
  balances: [{ currency: "RUB", amount: "25000" }],
  asOf: "2026-01-01T10:00:00Z",
};

const disconnected: FinamStatus = {
  ...connected,
  connected: false,
  hasKey: false,
  accountEnabled: false,
  accounts: [],
};
const live = { ...connected, readOnlyMode: true };

function show(direction: "ltr" | "rtl" = "ltr") {
  const client = new QueryClient();
  const page = (hidden: boolean) => (
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <DirectionProvider direction={direction}>
          <PrivacyProvider>
            <Activity mode={hidden ? "hidden" : "visible"}>
              <FinamPage />
            </Activity>
          </PrivacyProvider>
        </DirectionProvider>
      </MemoryRouter>
    </QueryClientProvider>
  );
  const view = render(page(false));
  return {
    client,
    hide: () => view.rerender(page(true)),
    reveal: () => view.rerender(page(false)),
    unmount: view.unmount,
  };
}

afterEach(() => {
  vi.restoreAllMocks();
  vi.resetAllMocks();
  vi.useRealTimers();
  localStorage.clear();
});
it("only reads on demand and ignores a late snapshot after switching accounts", async () => {
  api.status.mockResolvedValue(connected);
  api.select.mockImplementation((id: string) =>
    Promise.resolve({ ...connected, selectedAccount: id, selectionVersion: "selected-" + id }),
  );
  let resolve!: (value: FinamStatus) => void;
  const delayed = new Promise<FinamStatus>((done) => {
    resolve = done;
  });
  api.refresh.mockReturnValue(delayed);
  show();
  fireEvent.click(await screen.findByRole("button", { name: "Account 2" }));
  const refresh = screen.getByRole("button", { name: "Refresh account" });
  await waitFor(() => expect(refresh).toBeEnabled());
  expect(api.refresh).not.toHaveBeenCalled();
  fireEvent.click(refresh);
  expect(api.refresh).toHaveBeenCalledExactlyOnceWith("b", "selected-b");
  const first = screen.getByRole("button", { name: "Account 1" });
  fireEvent.click(first);
  await waitFor(() => expect(first).toHaveAttribute("aria-pressed", "true"));
  await act(async () => {
    resolve({ ...connected, selectedAccount: "b", snapshot });
    await delayed;
  });
  expect(first).toHaveAttribute("aria-pressed", "true");
  expect(screen.queryByText(/PAPER-B/)).toBeNull();
  expect(screen.queryByText(/25000/)).toBeNull();
  expect(JSON.stringify(localStorage)).not.toContain("PAPER-B");
});
it("masks the snapshot even after a remount if preference writes fail", async () => {
  const write = vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
    throw new Error("storage");
  });
  const control = renderHook(useBalancePrivacy, { wrapper: PrivacyProvider });
  act(() => control.result.current.toggleBalanceVisibility());
  control.unmount();
  const accountId = "fixture-account-8325";
  api.status.mockResolvedValue({
    ...live,
    accounts: [accountId],
    selectedAccount: accountId,
    snapshot: { ...snapshot, accountId },
  });
  show();
  await screen.findByText("••••");
  expect(screen.queryByText(/25000|PAPER-B|8325/)).toBeNull();
  expect(document.querySelector("time")).toBeNull();
  expect(api.refresh).not.toHaveBeenCalled();
  write.mockRestore();
  const reset = renderHook(useBalancePrivacy, { wrapper: PrivacyProvider });
  act(() => reset.result.current.toggleBalanceVisibility());
});

it.each([
  ["unauthorized", "error_revoked"],
  ["provider_unavailable", "error_expired"],
  ["forbidden", "error_rights"],
  ["RATE_LIMITED", "error_rate"],
  ["SECRET_STORE_UNAVAILABLE", "error_storage"],
])("shows the reviewed %s error without diagnostic text", async (code, key) => {
  api.status.mockRejectedValueOnce(new BackendError(code));
  show();
  const alert = await screen.findByRole("alert");
  expect(alert).toHaveTextContent(i18n.t(`settings:finam.${key}`));
});

it("keeps the simulator keyless and never calls the account API when connecting or enabling quotes", async () => {
  api.status.mockResolvedValue(disconnected);
  api.connect.mockResolvedValue({ ...connected, accountEnabled: false });
  api.permissions.mockResolvedValue({ ...connected, accountEnabled: false, quotesEnabled: true });
  api.quote.mockResolvedValue({ symbol: "ALFA@MISX", last: "104.25" });
  show();
  await screen.findByText("Finam simulator");
  expect(screen.queryByLabelText("API key")).toBeNull();
  expect(api.connect).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "Connect Finam" }));
  expect(api.connect).toHaveBeenCalledExactlyOnceWith(false, "demo-readonly");
  fireEvent.click(await screen.findByRole("switch", { name: "Quotes and history" }));
  expect(api.permissions).toHaveBeenCalledExactlyOnceWith(true, false, false);
  fireEvent.click(await screen.findByRole("button", { name: "Test quote" }));
  expect(await screen.findByText("ALFA@MISX · 104.25")).toBeInTheDocument();
  expect(api.quote).toHaveBeenCalledExactlyOnceWith(undefined);
  expect(api.refresh).not.toHaveBeenCalled();
});

it.each(["ltr", "rtl"] as const)(
  "only accepts an explicit read-only key and MISX symbol in %s",
  async (dir) => {
    api.status
      .mockResolvedValueOnce({ ...disconnected, readOnlyMode: true })
      .mockResolvedValue({ ...live, quotesEnabled: true });
    api.connect.mockResolvedValue({ ...live, quotesEnabled: true });
    api.quote.mockResolvedValue({ symbol: "SBER@MISX", last: "123.45" });
    const { client } = show(dir);
    const input = await screen.findByLabelText("API key");
    expect(input).toHaveAttribute("type", "password");
    expect(input).toHaveAttribute("autocomplete", "off");
    expect(screen.queryByText(/demo|simulator/i)).toBeNull();
    const submit = screen.getByRole("button", { name: "Connect Finam" });
    fireEvent.change(input, { target: { value: "  " } });
    fireEvent.click(submit);
    expect(api.connect).not.toHaveBeenCalled();
    fireEvent.change(input, { target: { value: "fixture-only" } });
    fireEvent.click(submit);
    expect(input).toHaveValue("");
    expect(api.connect).toHaveBeenCalledExactlyOnceWith(false, "fixture-only");
    const symbol = await screen.findByLabelText("Symbol");
    expect(screen.queryByLabelText("API key")).toBeNull();
    expect(screen.queryByRole("switch", { name: "Stream" })).toBeNull();
    expect(screen.queryByText(/demo|simulator/i)).toBeNull();
    const test = screen.getByRole("button", { name: "Test quote" });
    for (const invalid of ["", "OTHER@XLON", "MISX", "A/B@MISX", "A".repeat(33) + "@MISX"]) {
      fireEvent.change(symbol, { target: { value: invalid } });
      fireEvent.click(test);
      expect(api.quote).not.toHaveBeenCalled();
    }
    fireEvent.change(symbol, { target: { value: "SBER@MISX" } });
    fireEvent.click(test);
    expect(await screen.findByText("SBER@MISX · 123.45")).toBeInTheDocument();
    expect(api.quote).toHaveBeenCalledExactlyOnceWith("SBER@MISX");
    expect(api.stream).not.toHaveBeenCalled();
    expect(api.refresh).not.toHaveBeenCalled();
    expect(client.getMutationCache().getAll()).toHaveLength(0);
    expect(client.getQueryCache().getAll()).toHaveLength(0);
    expect(JSON.stringify([localStorage, sessionStorage])).not.toContain("fixture-only");
  },
);

it("clears unsubmitted key material when the mobile screen becomes hidden", async () => {
  api.status.mockResolvedValue({ ...disconnected, readOnlyMode: true });
  const { hide, reveal } = show();
  const input = await screen.findByLabelText("API key");
  fireEvent.change(input, { target: { value: "fixture-only" } });
  hide();
  expect(input).toHaveValue("");
  reveal();
  expect(await screen.findByLabelText("API key")).toHaveValue("");
  expect(api.connect).not.toHaveBeenCalled();
});

it("requires a fresh key after deletion and respects unavailable rights on reconnect", async () => {
  api.status.mockResolvedValue({ ...disconnected, readOnlyMode: true, hasKey: true });
  api.connect.mockResolvedValue({
    ...live,
    accountEnabled: false,
    accounts: [],
    delaySeconds: null,
  });
  api.remove.mockResolvedValue({ ...disconnected, readOnlyMode: true });
  show();
  fireEvent.click(await screen.findByRole("button", { name: "Connect Finam" }));
  expect(api.connect).toHaveBeenCalledExactlyOnceWith(true, undefined);
  expect(await screen.findByRole("switch", { name: "Quotes and history" })).toHaveAttribute(
    "data-disabled",
  );
  expect(screen.getByRole("switch", { name: "Account snapshot" })).toHaveAttribute("data-disabled");
  expect(screen.queryByLabelText("API key")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Delete connection" }));
  expect(await screen.findByLabelText("API key")).toHaveValue("");
  expect(api.refresh).not.toHaveBeenCalled();
});

it("recovers a disconnected state after a failed key deletion without private diagnostics", async () => {
  api.status
    .mockResolvedValueOnce({ ...live, selectedAccount: "b", snapshot })
    .mockResolvedValueOnce({ ...disconnected, readOnlyMode: true, hasKey: true });
  api.remove.mockRejectedValueOnce(new Error("fixture-private-message"));
  show();
  await screen.findByText("25000 RUB");
  fireEvent.click(screen.getByRole("button", { name: "Delete connection" }));
  expect(await screen.findByRole("button", { name: "Connect Finam" })).toBeEnabled();
  expect(screen.getByRole("alert")).toHaveTextContent(i18n.t("settings:finam.error"));
  expect(screen.queryByText(/25000|PAPER-B|fixture-private-message/)).toBeNull();
  expect(screen.queryByRole("button", { name: "Disconnect" })).toBeNull();
  expect(api.status).toHaveBeenCalledTimes(2);
  expect(api.remove).toHaveBeenCalledTimes(1);
  expect(api.refresh).not.toHaveBeenCalled();
});

it("shows only a masked suffix until an explicit account read, including with quotes off", async () => {
  const accountId = "fixture-account-8325";
  const selected = {
    ...live,
    accounts: ["other-account-6543", accountId],
    selectedAccount: accountId,
    selectionVersion: "v2",
  };
  api.status.mockResolvedValue({ ...selected, selectedAccount: null });
  api.select.mockResolvedValue(selected);
  api.refresh.mockResolvedValue({ ...selected, snapshot: { ...snapshot, accountId } });
  const { client } = show("rtl");
  fireEvent.click(await screen.findByRole("button", { name: /Account 2.*8325/ }));
  const refresh = screen.getByRole("button", { name: "Refresh account" });
  await waitFor(() => expect(refresh).toBeEnabled());
  expect(api.refresh).not.toHaveBeenCalled();
  fireEvent.click(refresh);
  expect(await screen.findByText("25000 RUB")).toBeInTheDocument();
  expect(document.querySelector("time")).toHaveAttribute("datetime", snapshot.asOf);
  expect(screen.getByText(/Positions reported by Finam/)).toBeInTheDocument();
  expect(document.body.innerHTML).not.toContain(accountId);
  expect(api.refresh).toHaveBeenCalledExactlyOnceWith(accountId, "v2");
  expect(api.quote).not.toHaveBeenCalled();
  expect(client.getQueryCache().getAll()).toHaveLength(0);
  expect(JSON.stringify([localStorage, sessionStorage])).not.toMatch(/PAPER-B|25000|8325/);
});

it.each([
  { selectedAccount: "a" },
  { selectionVersion: "" },
  { accounts: ["a"] },
  { accountEnabled: false },
  { connected: false },
])("rejects a snapshot from an invalid selection %o", async (patch) => {
  api.status.mockResolvedValue({ ...live, selectedAccount: "b", snapshot, ...patch });
  show();
  await screen.findByText("Finam · Read-only");
  expect(screen.queryByText(/25000|PAPER-B/)).toBeNull();
  expect(api.refresh).not.toHaveBeenCalled();
});

it("discards a late response from a hidden screen when the same account is selected again", async () => {
  const selected = { ...live, selectedAccount: "b" };
  api.status
    .mockResolvedValueOnce(selected)
    .mockResolvedValueOnce({ ...selected, selectionVersion: "v3" });
  let finish!: (value: FinamStatus) => void;
  api.refresh
    .mockReturnValueOnce(
      new Promise<FinamStatus>((resolve) => {
        finish = resolve;
      }),
    )
    .mockResolvedValueOnce({ ...selected, selectionVersion: "v3" });
  const { hide, reveal } = show();
  fireEvent.click(await screen.findByRole("button", { name: "Refresh account" }));
  hide();
  reveal();
  const refresh = await screen.findByRole("button", { name: "Refresh account" });
  await act(async () => finish({ ...selected, snapshot }));
  expect(screen.queryByText(/25000|PAPER-B/)).toBeNull();
  fireEvent.click(refresh);
  await waitFor(() => expect(api.refresh).toHaveBeenLastCalledWith("b", "v3"));
  expect(api.refresh).toHaveBeenCalledTimes(2);
});

it("shows the native retry deadline, expires it locally and never repeats an account read", async () => {
  vi.useFakeTimers();
  const selected = { ...live, selectedAccount: "b" };
  const retryAt = new Date(Date.now() + 45000).toISOString();
  api.status
    .mockResolvedValueOnce(selected)
    .mockResolvedValueOnce({ ...selected, retryAt, snapshot });
  api.refresh.mockRejectedValueOnce(new BackendError("RATE_LIMITED"));
  await act(async () => {
    show();
  });
  await act(async () => {
    fireEvent.click(screen.getByRole("button", { name: "Refresh account" }));
  });
  expect(screen.getByRole("alert")).toHaveTextContent("Too many requests.");
  expect(screen.getByRole("alert")).toHaveTextContent("Try again at");
  expect(screen.queryByText(/25000|PAPER-B/)).toBeNull();
  const refresh = screen.getByRole("button", { name: "Refresh account" });
  expect(refresh).toBeDisabled();
  expect(screen.getByRole("button", { name: "Disconnect" })).toBeEnabled();
  await act(async () => {
    await vi.advanceTimersByTimeAsync(45001);
  });
  expect(refresh).toBeEnabled();
  expect(screen.queryByText(/Try again at/)).toBeNull();
  expect(api.status).toHaveBeenCalledTimes(2);
  expect(api.refresh).toHaveBeenCalledTimes(1);
});

it("rejects a response for an earlier selection of the same account", async () => {
  const selected = { ...live, selectedAccount: "b" };
  api.status.mockResolvedValue(selected);
  api.refresh.mockResolvedValueOnce({ ...selected, selectionVersion: "stale", snapshot });
  show();
  fireEvent.click(await screen.findByRole("button", { name: "Refresh account" }));
  expect(await screen.findByRole("alert")).toHaveTextContent(
    i18n.t("common:backendErrors.conflict"),
  );
  expect(screen.queryByText(/PAPER-B|25000/)).toBeNull();
  expect(api.refresh).toHaveBeenCalledTimes(1);
});

it("drops a previous snapshot when quote renewal withdraws account access", async () => {
  api.status
    .mockResolvedValueOnce({ ...live, selectedAccount: "b", quotesEnabled: true, snapshot })
    .mockResolvedValueOnce({ ...live, accounts: [], accountEnabled: false, quotesEnabled: true });
  api.quote.mockResolvedValue({ symbol: "SBER@MISX", last: "123.45" });
  show();
  await screen.findByText("25000 RUB");
  fireEvent.change(screen.getByLabelText("Symbol"), { target: { value: "SBER@MISX" } });
  fireEvent.click(screen.getByRole("button", { name: "Test quote" }));
  await screen.findByText("SBER@MISX · 123.45");
  expect(screen.queryByText(/PAPER-B|25000/)).toBeNull();
  expect(screen.queryByRole("button", { name: "Refresh account" })).toBeNull();
  expect(api.status).toHaveBeenCalledTimes(2);
  expect(api.refresh).not.toHaveBeenCalled();
});

it("reconciles a renewed session after M5 without reading the account", async () => {
  const withQuotes = { ...live, quotesEnabled: true };
  api.status
    .mockResolvedValueOnce({ ...withQuotes, selectedAccount: "b", snapshot })
    .mockResolvedValueOnce({ ...withQuotes, accountEnabled: false, accounts: [] });
  api.importM5.mockResolvedValue({ inserted: 0, corrected: 0, unchanged: 0 });
  api.archive.mockResolvedValue({
    series: { instrument: "SBER@MISX", interval: "M5", source: "FINAM" },
    rows: [],
    gaps: [],
  });
  show();
  expect(await screen.findByText("25000 RUB")).toBeInTheDocument();
  fireEvent.click(screen.getByText("Download and save"));
  await waitFor(() => expect(api.archive).toHaveBeenCalledTimes(1));
  expect(api.status).toHaveBeenCalledTimes(2);
  expect(api.refresh).not.toHaveBeenCalled();
  expect(screen.queryByText("25000 RUB")).toBeNull();
  expect(screen.queryByRole("button", { name: "Refresh account" })).toBeNull();
});

it("does not restore the page after disconnect during a late M5 import", async () => {
  api.status.mockResolvedValue({ ...live, quotesEnabled: true });
  api.disconnect.mockResolvedValue({ ...disconnected, readOnlyMode: true });
  let finish!: () => void;
  api.importM5.mockReturnValue(
    new Promise((resolve) => {
      finish = () => resolve({ inserted: 1, corrected: 0, unchanged: 0 });
    }),
  );
  show();
  fireEvent.click(await screen.findByText("Download and save"));
  fireEvent.click(screen.getByRole("button", { name: "Disconnect" }));
  await screen.findByRole("button", { name: "Connect Finam" });
  await act(async () => finish());
  expect(api.status).toHaveBeenCalledTimes(1);
  expect(api.refresh).not.toHaveBeenCalled();
  expect(screen.getByText("Download and save")).toBeDisabled();
});
