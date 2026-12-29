import type { HostAPI, Quote } from '@wealthfolio/addon-sdk';
import { indicators } from './engine.ts';

type Row = Pick<Quote, 'assetId' | 'timestamp' | 'dataSource' | 'currency'> & { close: number | string };
export class HistoryIssue extends Error {}

export function normalize(rows: readonly Row[], assetId: string) {
  if (!Array.isArray(rows) || rows.length === 0) throw new HistoryIssue('Для этого ID нет сохранённых цен.');
  if (rows.length > 20000) throw new HistoryIssue('В ряду больше 20 000 записей. Расчёт остановлен.');
  const dates = new Set<string>();
  const data = rows.map(row => {
    if (!row || row.assetId !== assetId) throw new HistoryIssue('В ответе другой инструмент.');
    if (typeof row.currency !== 'string' || !row.currency.trim() ||
        typeof row.dataSource !== 'string' || !row.dataSource.trim() ||
        row.dataSource !== rows[0].dataSource || row.currency !== rows[0].currency)
      throw new HistoryIssue('Источник или валюта не указаны либо меняются внутри ряда.');
    const iso = row.timestamp;
    if (typeof iso !== 'string' || !/^\d{4}-\d{2}-\d{2}(?:T\d{2}:\d{2}:\d{2}(?:\.\d+)?(?:Z|[+-]\d{2}:\d{2}))?$/.test(iso)
        || !Number.isFinite(Date.parse(iso)) || new Date(iso.slice(0, 10)).toISOString().slice(0,10) !== iso.slice(0,10))
      throw new HistoryIssue('Не удалось определить дату цены.');
    const day = new Date(iso).toISOString().slice(0, 10);
    if (dates.has(day)) throw new HistoryIssue('Несколько цен за один день UTC. Проверьте ряд.');
    dates.add(day);
    const value = row.close;
    const close = typeof value === 'string' && /^-?\d+(?:\.\d+)?$/.test(value) ? Number(value) : value;
    if (typeof close !== 'number' || !Number.isFinite(close)) throw new HistoryIssue('Нет корректной цены закрытия.');
    return { day, timestamp: iso, close, source: row.dataSource, currency: row.currency, assetId };
  });
  return data.sort((a,b) => a.day.localeCompare(b.day));
}

// D1 uses only the stored rows returned by the host. Never merges the M5 demo.
export async function inspectDaily(getHistory: HostAPI['quotes']['getHistory'], assetId: string) {
  const data = normalize(await getHistory(assetId), assetId);
  const values = indicators(data.map(row => row.close));
  const check = normalize(await getHistory(assetId), assetId);
  if (JSON.stringify(data) !== JSON.stringify(check))
    throw new HistoryIssue('За время расчёта ряд изменился. Повторите проверку.');
  return data.map((row, i) => ({...row, ...values[i]}));
}
