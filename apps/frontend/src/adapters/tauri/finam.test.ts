import { afterEach, expect, it, vi } from "vitest";
import { invoke } from "./core";
import { finam } from "./finam";

vi.mock("./core", () => ({ invoke: vi.fn() }));

afterEach(() => vi.clearAllMocks());

it("binds a snapshot read to the exact native selection", async () => {
  await finam.refresh("fixture-b", "v2");
  expect(invoke).toHaveBeenCalledExactlyOnceWith("finam_refresh_account", {
    accountId: "fixture-b",
    selectionVersion: "v2",
  });
});

it("never substitutes a key when connecting without a saved credential", async () => {
  await expect(finam.connect(false)).rejects.toMatchObject({ errorCode: "invalid_input" });
  await expect(finam.connect(false, "  ")).rejects.toMatchObject({ errorCode: "invalid_input" });
  expect(invoke).not.toHaveBeenCalled();
  await finam.connect(true);
  expect(invoke).toHaveBeenCalledExactlyOnceWith("finam_connect", { key: null });
});

it("sends an explicit symbol for live quotes and none for the simulator", async () => {
  await finam.quote("SBER@MISX");
  await finam.quote();
  expect(vi.mocked(invoke).mock.calls).toEqual([
    ["finam_quote", { symbol: "SBER@MISX" }],
    ["finam_quote", { symbol: null }],
  ]);
});

it("keeps local M5 reads separate from network imports", async () => {
  await finam.archive("SBER@MISX", "2026-12-28");
  await finam.importM5("SBER@MISX", "2026-12-28");
  expect(vi.mocked(invoke).mock.calls).toEqual([
    ["finam_archive", { symbol: "SBER@MISX", day: "2026-12-28" }],
    ["finam_import_m5", { symbol: "SBER@MISX", day: "2026-12-28" }],
  ]);
});
