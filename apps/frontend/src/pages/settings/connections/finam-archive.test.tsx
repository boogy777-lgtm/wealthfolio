import { afterEach, expect, it, vi } from "vitest";
import { act, fireEvent, render, screen } from "@testing-library/react";
import { FinamArchive } from "./finam-archive";

const api = vi.hoisted(() => ({ archive: vi.fn(), importM5: vi.fn() }));
vi.mock("@/adapters", () => ({ finam: api }));
const saved = {
  series: { source: "FINAM", instrument: "SBER@MISX", interval: "M5" },
  gaps: [],
  rows: [
    {
      revision: 2,
      candle: {
        start: 1798452000,
        open: "99",
        high: "103",
        close: "101.123456789012345",
        low: "98",
        volume: "0",
      },
    },
  ],
};
afterEach(() => vi.resetAllMocks());

it("reads exact profile data offline without starting an import", async () => {
  api.archive.mockResolvedValue(saved);
  render(<FinamArchive live canImport={false} importM5={api.importM5} />);
  expect(api.archive).not.toHaveBeenCalled();
  expect(screen.getByText("Download and save")).toBeDisabled();
  fireEvent.click(screen.getByText("Read archive"));
  expect(await screen.findByText("101.123456789012345")).toBeInTheDocument();
  expect(api.importM5).not.toHaveBeenCalled();
});
it("imports only on request, then reads the same instrument and UTC day", async () => {
  api.importM5.mockResolvedValue({ inserted: 1, corrected: 0, unchanged: 0 });
  api.archive.mockResolvedValue(saved);
  render(<FinamArchive live canImport importM5={api.importM5} />);
  fireEvent.click(screen.getByText("Download and save"));
  expect(await screen.findByText("101.123456789012345")).toBeInTheDocument();
  expect(api.importM5).toHaveBeenCalledTimes(1);
  expect(api.archive.mock.calls).toEqual(api.importM5.mock.calls);
});
it("rejects a stale archive view after a symbol change", async () => {
  let resolve!: (p: typeof saved) => void;
  api.archive.mockReturnValue(
    new Promise((res) => {
      resolve = res;
    }),
  );
  render(<FinamArchive live canImport importM5={api.importM5} />);
  fireEvent.click(screen.getByText("Read archive"));
  fireEvent.change(screen.getByDisplayValue("SBER@MISX"), { target: { value: "GAZP@MISX" } });
  await act(async () => resolve(saved));
  expect(screen.queryByText("101.123456789012345")).toBeNull();
});
