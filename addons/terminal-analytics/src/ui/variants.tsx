import { useEffect, useState, useSyncExternalStore } from 'react';
import { Button, Card } from '@wealthfolio/ui';
import { calculate, type Output, type Variant, type variantStore } from '../variants';
import { candles, openTimes } from './demo';
import { closedPrices } from '../candles';

type Store = Awaited<ReturnType<typeof variantStore>>;
const initial = [100, 100, 100, 104, 101];
const demoStart = Date.parse('2025-01-01T10:00:00Z');
const demoPrices = (values: number[]) => closedPrices(candles.map((bar, i) => ({
  ...bar, close: values[i]!, source: 'DEMO', instrument: 'ALFA', session: 'demo', priceBasis: 'RUB', calendar: 'demo-v1',
  intervalMs: 300000, start: demoStart + i * 300000, end: demoStart + (i + 1) * 300000, availableAt: demoStart + (i + 1) * 300000,
  state: 'closed' as const, revision: values[3] === 100 && i === 3 ? 2 : 1,
})), demoStart + 1500000);
const show = (v: number | null) => v === null ? '—' : Number(v.toFixed(10)).toString();
function Editor({ variant, save, closes, generation }: { variant: Variant; save: Store['save']; closes: number[]; generation: number }) {
  const [method, setMethod] = useState(variant.stages[0]!.method);
  const [period, setPeriod] = useState(String(variant.stages[0]!.period));
  const [chain, setChain] = useState(variant.stages.length > 1);
  const [secondMethod, setSecondMethod] = useState(variant.stages[1]?.method ?? 'SMA');
  const [secondPeriod, setSecondPeriod] = useState(String(variant.stages[1]?.period ?? 2));
  const [error, setError] = useState('');
  const [rows, setRows] = useState<{ variant: Variant; closes: number[]; generation: number; run: number; output: Record<string, Output[]> } | null>(null);
  const [running, setRunning] = useState(false);
  const [controller, setController] = useState<AbortController | null>(null);
  const [cancelled, setCancelled] = useState(false);
  const [run, setRun] = useState(0);
  useEffect(() => {
    const abort = new AbortController(); setController(abort); setRunning(true); setCancelled(false); setRows(null);
    calculate(variant, demoPrices(closes), abort.signal).then(result => { if (abort.signal.aborted) return; setRows({ variant, closes, generation, run, output: result }); setRunning(false); }, e => {
      if (abort.signal.aborted) return;
      if (e.name !== 'AbortError') setError(String(e.message));
      if (!abort.signal.aborted) setRunning(false);
    });
    return () => abort.abort();
  }, [variant, closes, generation, run]);
  function submit() {
    try {
      const stages = [{ id: 'first', method, period: Number(period), input: 'close' }];
      if (chain) stages.push({ id: 'second', method: secondMethod, period: Number(secondPeriod), input: 'first' });
      save({ ...variant, stages }); setError('');
    } catch (e) { setError(e instanceof Error ? e.message : 'Ошибка настроек'); }
  }
  const last = variant.stages.at(-1)!;
  return <Card className="block" data-testid={`variant-${variant.id}`}>
    <h3>Вариант {variant.id} · ревизия {variant.revision}</h3>
    <div role="group" aria-label={`Настройки варианта ${variant.id}`}>
      <label>Метод <select aria-label={`Метод ${variant.id}`} value={method} onChange={e => setMethod(e.target.value as 'EMA' | 'SMA')}><option>EMA</option><option>SMA</option></select></label>{' '}
      <label>Период <input aria-label={`Период ${variant.id}`} type="number" style={{ width: "6em" }} min="1" max="65536" step="1" value={period} onChange={e => setPeriod(e.target.value)} /></label>{' '}
      <label><input type="checkbox" checked={chain} onChange={e => setChain(e.target.checked)} /> Цепочка</label>{' '}
      {chain && <><label>Метод 2 <select aria-label={`Метод 2 ${variant.id}`} value={secondMethod} onChange={e => setSecondMethod(e.target.value as 'EMA' | 'SMA')}><option>EMA</option><option>SMA</option></select></label>{' '}
        <label>Период 2 <input aria-label={`Период 2 ${variant.id}`} type="number" style={{ width: "6em" }} min="1" max="65536" step="1" value={secondPeriod} onChange={e => setSecondPeriod(e.target.value)} /></label>{' '}</>}
      <Button type="button" onClick={submit}>Сохранить {variant.id}</Button>
    </div>
    {error && <p role="alert">{error}</p>}
    <p>{variant.stages.map(s => `${s.method}(${s.period})`).join(' → ')} · вход: закрытие M5</p>
    {running && <p>Расчёт… <Button onClick={() => { controller?.abort(); setCancelled(true); setRunning(false); setRows(null); }}>Отменить расчёт</Button></p>}
    {cancelled && <p>Расчёт отменён. <Button onClick={() => setRun(n => n + 1)}>Повторить расчёт</Button></p>}
    {rows && rows.variant === variant && rows.closes === closes && rows.generation === generation && rows.run === run && <div style={{ overflowX: 'auto', width: '100%', minWidth: 0 }}><table><thead><tr><th>Начало UTC</th><th>Закрытие</th><th>Значение</th><th>Пересечение входа</th></tr></thead>
      <tbody>{rows.output[last.id]!.map((row, i) => <tr key={openTimes[i]}><td>{openTimes[i]}</td><td>{closes[i]}</td><td>{show(row.value)}</td><td>{last.method === 'EMA' ? (row.cross === 1 ? '↑' : row.cross === -1 ? '↓' : '—') : '—'}</td></tr>)}</tbody></table></div>}
  </Card>;
}
export function Variants({ store }: { store: Store }) {
  const { config, error } = useSyncExternalStore(store.subscribe, store.read);
  const [corrected, setCorrected] = useState(false);
  const [generation, setGeneration] = useState(0);
  const [closes, setCloses] = useState(initial);
  function correction() { const next = !corrected; setCorrected(next); setCloses(next ? [100, 100, 100, 100, 101] : initial); setGeneration(n => n + 1); }
  return <section className="analytics" lang="ru" aria-label="Варианты расчёта">
    <h2>Варианты расчёта · контрольный ряд M5</h2>
    <p>Демо: пять закрытых свечей. Изменение варианта не влияет на другой. Пустое значение означает прогрев.</p>
    {error && <p role="alert">{error}</p>}
    <Button variant="outline" onClick={correction}>{corrected ? 'Вернуть исходную свечу 10:15' : 'Исправить закрытие 10:15 на 100'}</Button>
    <p>Ревизия демо-ряда: {corrected ? 'исправленная' : 'исходная'}. Исправление действует до закрытия страницы.</p>
    {config.variants.map(v => <Editor key={v.id} variant={v} save={store.save} closes={closes} generation={generation} />)}
  </section>;
}
