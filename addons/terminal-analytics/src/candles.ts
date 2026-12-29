// A provisional, local closed-bar boundary. The future host contract is not yet fixed.
export interface ClosedBar {
  source: string; instrument: string; session: string; priceBasis: string; calendar: string;
  intervalMs: number; start: number; end: number; availableAt: number;
  state: 'closed'; revision: number; open: number; high: number; low: number; close: number; volume: number;
}
export function closedPrices(bars: readonly ClosedBar[], asOf: number, maxAgeMs?: number): number[] {
  const bad = (field: string): never => { throw new Error(`Некорректное поле: ${field}`); };
  if (!Array.isArray(bars) || bars.length === 0) return bad('bars');
  if (!Number.isSafeInteger(asOf)) return bad('asOf');
  if (maxAgeMs !== undefined && (!Number.isSafeInteger(maxAgeMs) || maxAgeMs < 0)) return bad('maxAgeMs');
  const identity = ['source', 'instrument', 'session', 'priceBasis', 'calendar'] as const;
  let previous: ClosedBar | undefined;
  return Array.from(bars, (bar, i) => {
    if (!bar || typeof bar !== 'object') return bad(`bars[${i}]`);
    for (const field of identity) if (typeof bar[field] !== 'string' || !bar[field] || (previous && bar[field] !== previous[field])) return bad(`bars[${i}].${field}`);
    if (!Number.isSafeInteger(bar.intervalMs) || bar.intervalMs <= 0 || (previous && bar.intervalMs !== previous.intervalMs)) return bad(`bars[${i}].intervalMs`);
    if (!Number.isSafeInteger(bar.start) || !Number.isSafeInteger(bar.end) || bar.end - bar.start !== bar.intervalMs || (previous && bar.start !== previous.end)) return bad(`bars[${i}].start/end (пропуск или порядок)`);
    if (!Number.isSafeInteger(bar.availableAt) || bar.availableAt < bar.end || bar.availableAt > asOf || bar.end > asOf) return bad(`bars[${i}].availableAt`);
    if (bar.state !== 'closed') return bad(`bars[${i}].state`);
    if (!Number.isSafeInteger(bar.revision) || bar.revision < 1) return bad(`bars[${i}].revision`);
    for (const f of ['open','high','low','close','volume'] as const) if (!Number.isFinite(bar[f])) return bad(`bars[${i}].${f}`);
    if (bar.high < Math.max(bar.open, bar.close, bar.low) || bar.low > Math.min(bar.open, bar.close) || bar.volume < 0) return bad(`bars[${i}].OHLCV`);
    previous = bar; return bar.close;
  }).map((close, i, all) => {
    if (i === all.length - 1 && maxAgeMs !== undefined && asOf - bars[i]!.end > maxAgeMs) return bad('bars (устаревание)');
    return close;
  });
}
