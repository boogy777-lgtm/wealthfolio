// Fixed, synthetic snapshot. There is no provider or account behind this venue.
export const session = "01.01.2025 · 10:25 UTC";
export const openTimes = ["10:00", "10:05", "10:10", "10:15", "10:20"] as const;
export const endTimes = ["10:05", "10:10", "10:15", "10:20", "10:25"] as const;
export const candles = [
  { open: 99, high: 101, low: 98, close: 100, volume: 240 },
  { open: 100, high: 101, low: 99, close: 100, volume: 305 },
  { open: 100, high: 101, low: 99, close: 100, volume: 286 },
  { open: 100, high: 105, low: 99, close: 104, volume: 780 },
  { open: 104, high: 105, low: 100, close: 101, volume: 520 },
];

export const sectors = { bank: "Банки", energy: "Энергетика" };
export type Kind = "call" | "put";

interface OptionRow {
  strike: number;
  // Premium at each five-minute close, in points. Last entry is the board quote.
  call: number[];
  put: number[];
}

export interface Asset {
  ticker: string;
  name: string;
  sector: keyof typeof sectors;
  closes: number[];
  change: number;
  turnover: number;
  cap: number;
  future: number;
  options: OptionRow[];
}

export const market: Asset[] = [
  {
    ticker: "ALFA", name: "Первый банк", sector: "bank",
    closes: candles.map(bar => bar.close), change: 2, turnover: 152, cap: 870, future: 100,
    options: [
      { strike: 90, call: [10, 11, 10, 14, 11], put: [1, 1, 2, 0.5, 1] },
      { strike: 100, call: [3, 4, 3, 6, 4], put: [5, 4, 5, 3, 4] },
      { strike: 110, call: [1, 1, 0.5, 2, 1], put: [12, 11, 12, 8, 11] },
    ],
  },
  {
    ticker: "BETA", name: "Северный кредит", sector: "bank",
    closes: [100, 99, 99, 97, 98], change: -2, turnover: 83, cap: 615, future: 98,
    options: [
      { strike: 90, call: [11, 10, 10, 8, 9], put: [1, 1, 1, 2, 1] },
      { strike: 100, call: [4, 3, 3, 2, 3], put: [4, 4, 4, 5, 5] },
      { strike: 110, call: [1, 1, 1, 0.5, 1], put: [11, 12, 12, 14, 13] },
    ],
  },
  {
    ticker: "GAMM", name: "Регионэнерго", sector: "energy",
    closes: [101, 100, 99, 99, 100], change: 0, turnover: 45, cap: 310, future: 100,
    options: [
      { strike: 90, call: [12, 11, 10, 10, 11], put: [1, 1, 1, 2, 1] },
      { strike: 100, call: [6, 5, 5, 4, 5], put: [5, 5, 6, 5, 5] },
      { strike: 110, call: [2, 1, 1, 1, 1], put: [11, 11, 12, 12, 11] },
    ],
  },
  {
    ticker: "DELT", name: "Энергия Востока", sector: "energy",
    closes: [100, 101, 105, 107, 108], change: 8, turnover: 205, cap: 480, future: 108,
    options: [
      { strike: 90, call: [11, 12, 16, 18, 19], put: [2, 2, 1, 1, 1] },
      { strike: 100, call: [5, 5, 8, 9, 10], put: [5, 4, 3, 2, 2] },
      { strike: 110, call: [1, 1, 2, 3, 4], put: [11, 10, 7, 6, 6] },
    ],
  },
];

export function selectedAsset(settings: Record<string, string>) {
  return market.find(asset => asset.ticker === settings.asset) ?? market[0]!;
}

export function selection(settings: Record<string, string>) {
  const asset = selectedAsset(settings);
  const option = asset.options.find(row => String(row.strike) === settings.strike) ?? asset.options[1]!;
  const kind: Kind = settings.kind === "put" ? "put" : "call";
  const qty = [1, 2, 3, 4, 5].find(n => settings.qty === String(n)) ?? 2;
  const label = kind === "call" ? "Call" : "Put";
  return {
    asset, option, kind, qty, label, premium: option[kind].at(-1)!,
    contract: `${asset.ticker}-03 · ${label} ${option.strike}`,
  };
}

const decimal = new Intl.NumberFormat("ru-RU", { maximumFractionDigits: 2 });
export const fmt = (n: number | null) => n === null ? "—" : decimal.format(n).replace("-", "−");
export const signed = (n: number) => (n > 0 ? "+" : "") + fmt(n);
export const tone = (n: number) => n > 0 ? "gain" : n < 0 ? "loss" : "flat";
