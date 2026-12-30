import i18next from "i18next";
import { afterEach, describe, expect, it, vi } from "vitest";

describe("initial language", () => {
  afterEach(() => {
    vi.resetModules();
    vi.doUnmock("i18next");
    vi.unstubAllGlobals();
    vi.unstubAllEnvs();
  });

  it.each([
    ["android", null, "ru"],
    ["android", "en", "en"],
    ["android", "fr", "fr"],
    ["linux", null, "en"],
    ["linux", "ru", "ru"],
  ])("starts on %s with cached language %s in %s", async (platform, cached, expected) => {
    vi.stubEnv("TAURI_ENV_PLATFORM", platform);
    vi.stubGlobal("localStorage", {
      getItem: (key: string) => (key === "wealthfolio-language" ? cached : null),
    });
    vi.doMock("i18next", () => ({ default: i18next.createInstance() }));

    const { default: i18n } = await import("./i18n");
    await vi.waitFor(() => expect(i18n.isInitialized).toBe(true));
    expect(i18n.resolvedLanguage).toBe(expected);
    expect(i18n.options.fallbackLng).toEqual(["en"]);
  });

  it("switches to Russian portfolio terms and inflects counts", async () => {
    vi.doMock("i18next", () => ({ default: i18next.createInstance() }));
    const { default: i18n } = await import("./i18n");
    await vi.waitFor(() => expect(i18n.isInitialized).toBe(true));
    await i18n.changeLanguage("ru");
    expect(i18n.t("common:holdings")).toBe("Позиции");
    expect(i18n.t("common:activities")).toBe("Операции");
    expect(i18n.t("settings:formattingRegion.options.russia")).toBe("Россия");
    expect([1, 2, 5, 11, 21].map((count) => i18n.t("dashboard:accounts_count", { count }))).toEqual(
      ["1 счёт", "2 счёта", "5 счетов", "11 счетов", "21 счёт"],
    );
    await i18n.changeLanguage("en");
    expect(i18n.t("common:holdings")).toBe("Holdings");
  });

  it("loads zh-Hant resources instead of the Simplified Chinese locale", async () => {
    vi.stubGlobal("localStorage", {
      getItem: (key: string) => (key === "wealthfolio-language" ? "zh-Hant" : null),
    });
    vi.doMock("i18next", () => ({ default: i18next.createInstance() }));

    const { default: i18n } = await import("./i18n");
    await vi.waitFor(() => expect(i18n.isInitialized).toBe(true));

    expect(i18n.resolvedLanguage).toBe("zh-Hant");
    expect(i18n.t("common:welcome")).toBe("歡迎");
  });
});
