import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, fireEvent, render, renderHook, screen, waitFor } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { afterEach, expect, it, vi } from "vitest";
import { PrivacyProvider } from "@/context/privacy-context";
import { useBalancePrivacy } from "@/hooks/use-balance-privacy";
import type { FinamStatus } from "@/adapters/tauri/finam";
import { FinamPage } from "./finam-page";

const api = vi.hoisted(() => ({
  status: vi.fn(),
  select: vi.fn(),
  refresh: vi.fn(),
  disconnect: vi.fn(),
  remove: vi.fn(),
}));
vi.mock("@/adapters", () => ({ finam: api }));
const connected: FinamStatus = {
  connected: true,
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

function show() {
  render(
    <QueryClientProvider client={new QueryClient()}>
      <MemoryRouter>
        <PrivacyProvider>
          <FinamPage />
        </PrivacyProvider>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

afterEach(() => {
  vi.restoreAllMocks();
  vi.clearAllMocks();
  localStorage.clear();
});
it("only reads on demand and ignores a late snapshot after switching accounts", async () => {
  api.status.mockResolvedValue(connected);
  api.select.mockImplementation(async (id: string) => ({ ...connected, selectedAccount: id }));
  const delayed = Promise.withResolvers<FinamStatus>();
  api.refresh.mockReturnValue(delayed.promise);
  show();
  fireEvent.click(await screen.findByRole("button", { name: "Account 2" }));
  const refresh = screen.getByRole("button", { name: "Refresh account" });
  await waitFor(() => expect(refresh).toBeEnabled());
  expect(api.refresh).not.toHaveBeenCalled();
  fireEvent.click(refresh);
  expect(api.refresh).toHaveBeenCalledOnce();
  const first = screen.getByRole("button", { name: "Account 1" });
  fireEvent.click(first);
  await waitFor(() => expect(first).toHaveAttribute("aria-pressed", "true"));
  await act(async () => delayed.resolve({ ...connected, selectedAccount: "b", snapshot }));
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
  api.status.mockResolvedValue({ ...connected, selectedAccount: "b", snapshot });
  show();
  await screen.findByText("••••");
  expect(screen.queryByText(/25000|PAPER-B/)).toBeNull();
  expect(api.refresh).not.toHaveBeenCalled();
  write.mockRestore();
  const reset = renderHook(useBalancePrivacy, { wrapper: PrivacyProvider });
  act(() => reset.result.current.toggleBalanceVisibility());
});
