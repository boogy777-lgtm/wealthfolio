import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { StrictMode } from "react";
import { MemoryRouter } from "react-router-dom";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { M5Settings, M5Status } from "@/adapters/tauri/finam";
import { PrivacyProvider } from "@/context/privacy-context";
import { installProfileSession } from "@/features/profiles/session";
import { FinamPage } from "@/pages/settings/connections/finam-page";
import { FinamM5 } from "@/pages/settings/connections/finam-m5";
import { M5Provider } from "./m5-provider";
import { M5Result, M5Summary } from "./m5-result";

const api = vi.hoisted(() => ({
  status: vi.fn(),
  m5Status: vi.fn(),
  m5Refresh: vi.fn(),
  m5Configure: vi.fn(),
  m5Stop: vi.fn(),
  onM5Change: vi.fn(),
  onM5Inputs: vi.fn(),
  onSuspend: vi.fn(),
  onResume: vi.fn(),
}));
vi.mock("@/adapters", () => ({ finam: api }));

const saved = {
  fresh: false,
  complete: false,
  gaps: 1,
  lastStart: 1798631400,
  asOf: 1798631755,
  a: 101.5,
  b: null,
};
const cached: M5Status = {
  symbol: "ALFA@MISX",
  days: 1,
  enabled: true,
  available: true,
  running: false,
  snapshot: saved,
};
const current = {
  ...cached,
  snapshot: { ...saved, fresh: true, complete: true, gaps: 0, a: 100, b: 103 },
};
let state: M5Status;
let visible: boolean;
let online: boolean;
let changed: () => void;
let inputs: () => void;
let suspend: () => void;
let resume: () => void;

// Let React flush the native event and its asynchronous status read together.
function signal(callback: () => void) {
  return act(() => Promise.resolve(callback()));
}

function pendingResult() {
  let resolve!: (value: M5Status) => void;
  let reject!: (error: Error) => void;
  const promise = new Promise<M5Status>((done, fail) => {
    resolve = done;
    reject = fail;
  });
  return { promise, resolve, reject };
}

function show(panel = true) {
  return render(
    <StrictMode>
      <PrivacyProvider>
        <M5Provider>{panel && <FinamM5 allowed locked={false} />}</M5Provider>
      </PrivacyProvider>
    </StrictMode>,
  );
}

beforeEach(() => {
  installProfileSession({ profileId: "demo", scopeId: "scope-a" });
  state = cached;
  visible = true;
  online = true;
  vi.spyOn(document, "visibilityState", "get").mockImplementation(() =>
    visible ? "visible" : "hidden",
  );
  vi.spyOn(navigator, "onLine", "get").mockImplementation(() => online);
  api.onM5Change.mockImplementation((handler: () => void) => {
    changed = handler;
    return Promise.resolve(vi.fn());
  });
  api.onM5Inputs.mockImplementation((handler: () => void) => {
    inputs = handler;
    return Promise.resolve(vi.fn());
  });
  api.onSuspend.mockImplementation((handler: () => void) => {
    suspend = handler;
    return Promise.resolve(vi.fn());
  });
  api.onResume.mockImplementation((handler: () => void) => {
    resume = handler;
    return Promise.resolve(vi.fn());
  });
  api.m5Status.mockImplementation(() => Promise.resolve(state));
  api.m5Refresh.mockResolvedValue(current);
  api.m5Stop.mockResolvedValue(undefined);
  api.m5Configure.mockImplementation((settings: M5Settings) => {
    state = { ...state, ...settings, snapshot: settings.symbol === cached.symbol ? saved : null };
    return Promise.resolve(state);
  });
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.resetAllMocks();
});

it("shows a private, opt-in dashboard summary before the refresh finishes", async () => {
  api.m5Refresh.mockReturnValue(pendingResult().promise);
  render(
    <MemoryRouter>
      <PrivacyProvider>
        <M5Provider>
          <M5Summary />
        </M5Provider>
      </PrivacyProvider>
    </MemoryRouter>,
  );
  const link = await screen.findByRole("link");
  expect(link).toHaveAttribute("href", "/settings/connections/finam");
  expect(link).toHaveTextContent("101.5");
  expect(link).toHaveTextContent("UTC");
  await signal(() => {
    window.dispatchEvent(
      new CustomEvent("wf:privacy-changed", { detail: { isBalanceHidden: true } }),
    );
  });
  expect(screen.queryByRole("link")).toBeNull();
});

it("starts from an admitted profile without an add-on page or a mounted panel", async () => {
  show(false);
  await waitFor(() => expect(api.m5Refresh).toHaveBeenCalledExactlyOnceWith(true));
  await signal(() => changed());
  expect(api.m5Refresh).toHaveBeenCalledTimes(1);
  await signal(() => inputs());
  expect(api.m5Refresh).toHaveBeenCalledTimes(2);
});

it.each([null, { ...cached, available: false }, { ...cached, enabled: false }])(
  "does not refresh outside the authorized demo",
  async (response) => {
    api.m5Status.mockResolvedValue(response);
    show(false);
    await waitFor(() => expect(api.m5Status).toHaveBeenCalledTimes(1));
    await signal(() => inputs());
    expect(api.m5Refresh).not.toHaveBeenCalled();
  },
);

it("shows saved values during refresh, never converts missing values to zero, then shows new data", async () => {
  const pending = pendingResult();
  api.m5Refresh.mockReturnValue(pending.promise);
  show();
  expect(await screen.findByText("Saved result")).toBeVisible();
  expect(screen.getByText("Incomplete history")).toBeVisible();
  expect(screen.getByText("101.5")).toBeVisible();
  expect(screen.getByText("—")).toBeVisible();
  expect(screen.getByText("More candles are needed for the calculation.")).toBeVisible();
  expect(screen.getByText("Stop")).toBeEnabled();
  await signal(() => {
    window.dispatchEvent(new Event("online"));
    document.dispatchEvent(new Event("visibilitychange"));
  });
  expect(api.m5Refresh).toHaveBeenCalledExactlyOnceWith(true);
  await signal(() => pending.resolve(current));
  expect(screen.getByText("Up to date")).toBeVisible();
  expect(screen.getByText("Complete history")).toBeVisible();
  expect(screen.getByText("103")).toBeVisible();
});

it("stops on backgrounding and resumes only in a visible and connected document", async () => {
  const old = pendingResult();
  api.m5Refresh.mockReturnValueOnce(old.promise);
  show();
  await screen.findByText("Stop");
  visible = false;
  await signal(() => document.dispatchEvent(new Event("visibilitychange")));
  expect(api.m5Stop).toHaveBeenCalledTimes(1);
  await signal(() => window.dispatchEvent(new Event("online")));
  expect(api.m5Refresh).toHaveBeenCalledTimes(1);
  visible = true;
  online = false;
  await signal(() => document.dispatchEvent(new Event("visibilitychange")));
  expect(api.m5Refresh).toHaveBeenCalledTimes(1);
  online = true;
  await signal(() => window.dispatchEvent(new Event("online")));
  expect(api.m5Refresh).toHaveBeenCalledTimes(2);
  await signal(() => old.resolve(cached));
  expect(screen.getByText("103")).toBeVisible();
});

it("stops a one-off request without enabling automatic access", async () => {
  state = { ...cached, enabled: false };
  const old = pendingResult();
  api.m5Refresh.mockReturnValueOnce(old.promise);
  show();
  fireEvent.click(await screen.findByText("Refresh"));
  expect(api.m5Refresh).toHaveBeenCalledExactlyOnceWith(false);
  fireEvent.click(await screen.findByText("Stop"));
  await signal(() => old.resolve(current));
  expect(api.m5Stop).toHaveBeenCalledTimes(1);
  expect(api.m5Configure).not.toHaveBeenCalled();
  expect(screen.getByText("101.5")).toBeVisible();
  expect(screen.getByRole("switch")).not.toBeChecked();
});

it("retains a fast resume while Stop is pending and merges native and visibility events", async () => {
  const stopped = pendingResult();
  api.m5Refresh.mockReturnValueOnce(pendingResult().promise);
  api.m5Stop.mockReturnValueOnce(stopped.promise);
  show(false);
  await waitFor(() => expect(api.m5Refresh).toHaveBeenCalledTimes(1));
  await signal(() => {
    suspend();
    visible = false;
    document.dispatchEvent(new Event("visibilitychange"));
    resume();
    visible = true;
    document.dispatchEvent(new Event("visibilitychange"));
  });
  expect(api.m5Stop).toHaveBeenCalledTimes(1);
  expect(api.m5Refresh).toHaveBeenCalledTimes(1);
  await signal(() => stopped.resolve(cached));
  expect(api.m5Refresh).toHaveBeenCalledTimes(2);
  await signal(() => resume());
  expect(api.m5Refresh).toHaveBeenCalledTimes(2);
});

it("recomputes after a change of inputs and ignores the superseded calculation", async () => {
  const old = pendingResult();
  api.m5Refresh.mockReturnValueOnce(old.promise);
  show();
  await screen.findByText("Stop");
  await signal(() => inputs());
  expect(api.m5Refresh).toHaveBeenCalledTimes(2);
  await signal(() => old.resolve(cached));
  expect(screen.getByText("103")).toBeVisible();
});

it("binds automatic access to the selected symbol and drops late A responses across A → B → A", async () => {
  const old = pendingResult();
  api.m5Refresh.mockReturnValueOnce(old.promise);
  show();
  await screen.findByText("Stop");
  fireEvent.click(screen.getByText("BETA@MISX"));
  expect(await screen.findByText("No saved result yet.")).toBeVisible();
  expect(screen.getByRole("switch")).not.toBeChecked();
  for (const days of [7, 30, 1]) {
    const button = screen.getByRole("button", { name: String(days) });
    fireEvent.click(button);
    await waitFor(() => expect(button).toHaveAttribute("aria-pressed", "true"));
    expect(state).toMatchObject({ symbol: "BETA@MISX", days, enabled: false });
  }
  fireEvent.click(screen.getByText("ALFA@MISX"));
  await screen.findByText("101.5");
  await signal(() => old.resolve(current));
  expect(screen.getByText("101.5")).toBeVisible();
  expect(api.m5Refresh).toHaveBeenCalledTimes(1);
  fireEvent.click(screen.getByRole("switch"));
  await waitFor(() => expect(api.m5Refresh).toHaveBeenCalledTimes(2));
  expect(state).toMatchObject({ symbol: "ALFA@MISX", days: 1, enabled: true });
});

it("drops a pending result after disable, then clears the view and ignores all events on lock", async () => {
  const old = pendingResult();
  api.m5Refresh.mockReturnValueOnce(old.promise);
  const page = show();
  await screen.findByText("Stop");
  state = { ...cached, available: false, enabled: false };
  await signal(() => changed());
  await signal(() => old.resolve(current));
  expect(screen.queryByText("103")).toBeNull();
  expect(screen.queryByRole("switch")).toBeNull();
  await signal(() => window.dispatchEvent(new Event("wealthfolio:profile-locked")));
  expect(page.container).toBeEmptyDOMElement();
  const calls = api.m5Status.mock.calls.length;
  await signal(() => {
    inputs();
    window.dispatchEvent(new Event("online"));
  });
  expect(api.m5Status).toHaveBeenCalledTimes(calls);
  expect(api.m5Refresh).toHaveBeenCalledTimes(1);
});

it("keeps the previous calculation on error and never renders diagnostic text", async () => {
  api.m5Refresh.mockRejectedValue(new Error("private diagnostic"));
  show();
  expect(await screen.findByRole("alert")).toHaveTextContent("Could not update M5 analytics.");
  expect(screen.getByText("101.5")).toBeVisible();
  expect(screen.queryByText(/private diagnostic/)).toBeNull();
});

it.each(["stop", "failure"])(
  "reconciles an automatically restored demo once after %s",
  async (end) => {
    const connected = {
      readOnlyMode: false,
      connected: true,
      accounts: [],
      quotesEnabled: true,
      delaySeconds: 0,
    };
    api.status
      .mockResolvedValueOnce({ ...connected, connected: false })
      .mockResolvedValue(connected);
    const request = pendingResult();
    api.m5Refresh.mockReturnValueOnce(request.promise);
    render(
      <QueryClientProvider client={new QueryClient()}>
        <MemoryRouter>
          <PrivacyProvider>
            <M5Provider>
              <FinamPage />
            </M5Provider>
          </PrivacyProvider>
        </MemoryRouter>
      </QueryClientProvider>,
    );
    const stop = await screen.findByText("Stop");
    expect(screen.getByText("Connect Finam")).toBeVisible();
    if (end === "stop") fireEvent.click(stop);
    else await signal(() => request.reject(new Error("calculation failed")));
    await screen.findByText("Disconnect");
    await signal(() => changed());
    expect(api.status).toHaveBeenCalledTimes(2);
    expect(api.m5Refresh).toHaveBeenCalledExactlyOnceWith(true);
  },
);

it("expires the fresh label without I/O and drops its timer on unmount", () => {
  vi.useFakeTimers();
  vi.setSystemTime(0);
  const result = (validUntil: number) => (
    <PrivacyProvider>
      <M5Result status={{ ...current, snapshot: { ...current.snapshot, validUntil } }} />
    </PrivacyProvider>
  );
  const page = render(result(10));
  expect(screen.getByText("Up to date")).toBeVisible();
  act(() => {
    vi.advanceTimersByTime(10_000);
  });
  expect(screen.getByText("Saved result")).toBeVisible();
  expect(screen.getByText("103")).toBeVisible();
  page.rerender(result(20));
  expect(screen.getByText("Up to date")).toBeVisible();
  page.unmount();
  expect(vi.getTimerCount()).toBe(0);
  expect(api.m5Refresh).not.toHaveBeenCalled();
  expect(api.m5Status).not.toHaveBeenCalled();
});
