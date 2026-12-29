import { wasm } from "../kernel/generated.ts";

export interface Sample {
  close: number;
  sma: number | null;
  ema: number | null;
  cross: -1 | 0 | 1;
}

type OptionKind = "call" | "put";

interface Kernel {
  begin_series(period: number): number;
  push_close(close: number): number;
  ema(): number;
  sma(): number;
  option_pnl(spot: number, strike: number, premium: number, quantity: number, sign: number, multiplier: number): number;
  option_break_even(strike: number, premium: number, sign: number): number;
  futures_size(capital: number): number;
}

let instance: Kernel | undefined;

function kernel(): Kernel {
  if (!instance) {
    try {
      const bytes = Uint8Array.from(atob(wasm), (c) => c.charCodeAt(0));
      const module = new WebAssembly.Module(bytes);
      instance = new WebAssembly.Instance(module).exports as unknown as Kernel;
    } catch {
      throw new Error("Не удалось запустить расчёты WebAssembly. Проверьте версию WebView и разрешение Wasm в приложении.");
    }
  }
  return instance;
}

// The input contains only completed closes, from oldest to newest.
// No yields between begin_series and the last push_close.
export function indicators(closes: readonly number[], period = 3): Sample[] {
  const api = kernel();
  if (!Number.isInteger(period) || period < 1 || period > 65536 || !api.begin_series(period)) {
    throw new RangeError("Период индикатора должен быть целым числом от 1 до 65 536.");
  }
  return Array.from(closes, (close, index): Sample => {
    const status = Number.isFinite(close) ? api.push_close(close) : 3;
    if (status === 2) return { close, ema: null, sma: null, cross: 0 };
    if (status !== -1 && status !== 0 && status !== 1) {
      throw new RangeError(`Некорректная цена закрытия в строке ${index + 1}.`);
    }
    return { close, ema: api.ema(), sma: api.sma(), cross: status };
  });
}

function result(value: number) {
  if (!Number.isFinite(value)) throw new RangeError("Проверьте параметры расчёта позиции.");
  return value;
}

function direction(kind: OptionKind) {
  if (kind === "call") return 1;
  if (kind === "put") return -1;
  throw new RangeError("Выберите Call или Put.");
}

export function optionPnl(
  spot: number, strike: number, premium: number, quantity: number, kind: OptionKind = "call", multiplier = 10,
): number {
  if (!Number.isInteger(quantity) || quantity < -2147483648 || quantity > 2147483647) {
    throw new RangeError("Проверьте количество контрактов.");
  }
  return result(kernel().option_pnl(spot, strike, premium, quantity, direction(kind), multiplier));
}

export function optionBreakEven(strike: number, premium: number, kind: OptionKind = "call"): number {
  return result(kernel().option_break_even(strike, premium, direction(kind)));
}

export function futuresSize(capital: number): number {
  return result(kernel().futures_size(capital));
}
