import type { MarketDataProviderInfo } from "./types";

export function isFinamProvider(id: string | undefined) {
  return id?.trim().toUpperCase() === "FINAM";
}

// Finam quotes are available only on the connection screen. They never price
// portfolio securities or FX pairs, even when the quote switch is on.
export function isBuiltinPriceSource(provider: MarketDataProviderInfo) {
  return (
    !isFinamProvider(provider.id) &&
    provider.id !== "CUSTOM_SCRAPER" &&
    provider.providerType !== "custom"
  );
}
