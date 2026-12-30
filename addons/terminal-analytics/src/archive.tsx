import { useEffect, useRef, useState, useSyncExternalStore } from 'react';
import { ArrowLeft } from 'lucide-react';
import { Button, Card, Input, Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@wealthfolio/ui';
import { ArchiveIssue, inspectM5, type ReadCandles } from './m5';
import type { variantStore } from './variants';

type Props = { getCandles: ReadCandles; store: Awaited<ReturnType<typeof variantStore>>; home: () => void };
function previousWeekday() {
  const d = new Date();
  do { d.setUTCDate(d.getUTCDate() - 1); } while ([0, 6].includes(d.getUTCDay()));
  return d.toISOString().slice(0, 10);
}

export function Archive({getCandles, store, home}: Props) {
  const {config, error} = useSyncExternalStore(store.subscribe, store.read);
  const [symbol, setSymbol] = useState('SBER@MISX');
  const [day, setDay] = useState(previousWeekday);
  const [result, setResult] = useState<Awaited<ReturnType<typeof inspectM5>>>();
  const [message, setMessage] = useState('');
  const [busy, setBusy] = useState(false);
  const request = useRef<AbortController | null>(null);
  function reset() {
    request.current?.abort();
    setResult(undefined); setMessage(''); setBusy(false);
  }
  useEffect(() => () => request.current?.abort(), []);
  async function read() {
    reset();
    const controller = new AbortController();
    request.current = controller;
    const {signal} = controller;
    setBusy(true);
    try {
      const page = await getCandles(symbol, day);
      if (signal.aborted) return;
      const next = await inspectM5(page, symbol, day, config.variants, signal);
      if (!signal.aborted) setResult(next);
    } catch (e) {
      if (!signal.aborted) setMessage(e instanceof ArchiveIssue ? e.message :
        'Не удалось прочитать архив. Проверьте сборку M5, разрешение quotes.getCandles, инструмент и дату.');
    } finally { if (!signal.aborted) setBusy(false); }
  }
  return <main data-testid="screen-m5" lang="ru" dir="ltr" style={{maxWidth:760, margin:'auto', padding:16, display:'grid', gridTemplateColumns:'minmax(0,1fr)', gap:14}}>
    <Button data-testid="back" variant="ghost" style={{justifySelf:'start'}} onClick={home}><ArrowLeft/>Аналитика</Button>
    <h1 style={{fontWeight:650, fontSize:24}}>Архив M5 · EMA и SMA</h1>
    <Card style={{display:'grid', gridTemplateColumns:'minmax(0,1fr)', padding:16, gap:10}}>
      <label htmlFor="instrument">Инструмент Finam</label>
      <Input id="instrument" data-testid="m5-symbol" value={symbol} maxLength={37} onChange={e => { reset(); setSymbol(e.target.value.trim().toUpperCase()); }} />
      <label htmlFor="day">Дата по UTC</label>
      <Input id="day" type="date" value={day} onChange={e => { reset(); setDay(e.target.value); }} />
      <Button data-testid="read-m5" disabled={!symbol || !day} onClick={busy ? reset : read}>{busy ? 'Отменить' : 'Прочитать архив и рассчитать'}</Button>
      <Button data-testid="demo-m5" variant="outline" onClick={() => { reset(); setSymbol('ALFA@MISX'); setDay('2026-12-28'); }}>Подставить реквизиты демо</Button>
      <p>Только данные профиля. Загрузка свечей доступна в настройках Finam. Варианты A и B задаются в BT-01.</p>
    </Card>
    {error && <p role="alert">{error}</p>}
    {message && <p role="alert">{message}</p>}
    {result && <section data-testid="m5-result">
      <h2>{result.series.source} · {symbol} · {day}</h2>
      <p>Свечей за день {result.rows.length}. Разрывов {result.breaks}. Прогрев начинается заново в начале дня и после разрыва. Прочерк означает, что данных пока недостаточно.</p>
      {result.series.source === 'FINAM' && <p>Время интервала истекло. Закрытие по календарю биржи не подтверждено.</p>}
      {result.rows.length > 10 && <p>Последние 10 свечей</p>}
      <Table style={{fontSize:12, fontVariantNumeric:'tabular-nums'}}>
        <TableHeader><TableRow>{['UTC','Цена',...result.columns.map(c => c.label)].map(label => <TableHead key={label}>{label}</TableHead>)}</TableRow></TableHeader>
        <TableBody>{result.rows.slice(-10).map(({candle}, i) => <TableRow key={candle.start}>
          <TableCell>{new Date(candle.start * 1000).toISOString().slice(11,16)}</TableCell>
          <TableCell>{candle.close.replace('.', ',')}</TableCell>
          {result.columns.map(c => <TableCell key={c.label}>{c.values[Math.max(0, result.rows.length - 10) + i]?.toLocaleString('ru-RU', {maximumFractionDigits:6}) ?? '—'}</TableCell>)}
        </TableRow>)}</TableBody>
      </Table>
    </section>}
  </main>;
}
