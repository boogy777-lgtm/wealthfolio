import type { HostAPI } from '@wealthfolio/addon-sdk';
import { calculate, type Variant } from './variants.ts';

export type ReadCandles = NonNullable<HostAPI['quotes']['getCandles']>;
type Page = Awaited<ReturnType<ReadCandles>>;
export class ArchiveIssue extends Error {}

export async function inspectM5(page: Page, symbol: string, day: string, variants: Variant[], signal?: AbortSignal) {
  const {series, rows} = page;
  const from = Date.parse(day + 'T00:00:00Z') / 1000;
  const demo = series.source === 'DEMO';
  if (!Number.isFinite(from) || new Date(from * 1000).toISOString().slice(0, 10) !== day ||
      series.instrument !== symbol || series.interval !== 'M5' || series.venue !== 'MISX' ||
      series.price_kind !== 'trades' || series.adjustment !== 'as-received' ||
      (demo ? symbol !== 'ALFA@MISX' : series.source !== 'FINAM') || rows.length > 288) {
    throw new ArchiveIssue('Ряд не соответствует запросу M5.');
  }
  if (!rows.length) throw new ArchiveIssue('В архиве нет свечей за этот день. Сначала загрузите их в настройках Finam.');
  const segments: number[][] = [];
  let previous = -Infinity;
  for (const {candle, revision} of rows) {
    if (!Number.isSafeInteger(revision) || revision < 1 ||
        !Number.isSafeInteger(candle.start) || candle.start % 300 || candle.start <= previous ||
        candle.start < from || candle.start >= from + 86400 || candle.end !== candle.start + 300 ||
        candle.state !== (demo ? 'closed' : 'elapsed') || candle.price_unit !== (demo ? 'RUB' : 'native') ||
        typeof candle.close !== 'string' || !/^\d+(\.\d+)?$/.test(candle.close) ||
        !Number.isFinite(Number(candle.close)) || Number(candle.close) <= 0) {
      throw new ArchiveIssue('Проверьте время, состояние и цены свечей в архиве.');
    }
    if (candle.start !== previous + 300) segments.push([]);
    segments.at(-1)!.push(Number(candle.close));
    previous = candle.start;
  }
  // Start a fresh kernel after every discontinuity. Never fill missing M5 with D1.
  const columns = await Promise.all(variants.map(async variant => {
    const stage = variant.stages.at(-1)!;
    const values: (number | null)[] = [];
    for (const closes of segments) {
      const result = await calculate(variant, closes, signal);
      values.push(...result[stage.id]!.map(row => row.value));
    }
    return { label: variant.id + ' · ' + stage.method + '(' + stage.period + ')', values };
  }));
  return { series, rows, columns, breaks: segments.length - 1 };
}
