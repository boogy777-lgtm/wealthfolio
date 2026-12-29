import { useState } from 'react';
import type { HostAPI } from '@wealthfolio/addon-sdk';
import { useMutation } from '@tanstack/react-query';
import { ArrowLeft } from 'lucide-react';
import { Button, Card, Input, Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from '@wealthfolio/ui';
import { HistoryIssue, inspectDaily } from './history';

function numeric(n: number | null) {
  return n === null ? '—' : n.toLocaleString('ru-RU', {maximumFractionDigits: 6});
}

export function Daily({getHistory, home}: {getHistory: HostAPI['quotes']['getHistory']; home: () => void}) {
  const [id, setId] = useState('');
  const query = useMutation({
    mutationFn: (assetId: string) => inspectDaily(getHistory, assetId),
    gcTime: 0, retry: false, networkMode: 'always',
  });
  const result = query.data;
  const first = result?.[0];
  const last = result?.at(-1);
  return <main data-testid="screen-daily" lang="ru" dir="ltr" style={{maxWidth: 760, margin: 'auto', padding: '16px 16px 36px', display:'grid', gridTemplateColumns:'minmax(0,1fr)', gap:16, fontSize:14}}>
    <Button style={{justifySelf:'start'}} data-testid="back" variant="ghost" onClick={home}><ArrowLeft/>Аналитика</Button>
    <div>
      <h1 style={{fontWeight:650, fontSize:24}}>Дневные цены</h1>
      <p style={{color:'var(--muted-foreground)'}}>D1 · закрытие · локальная история Wealthfolio</p>
    </div>
    <Card style={{display:"grid", gridTemplateColumns:"minmax(0,1fr)", padding:16, gap:10}}>
      <label htmlFor="assetId">ID инструмента в тестовом профиле</label>
      <Input id="assetId" data-testid="daily-id" value={id} autoComplete="off" autoCapitalize="off" spellCheck={false} maxLength={128}
        placeholder="Например, SEC:DEMO:XMOS" onChange={event => { setId(event.target.value); query.reset(); }} />
      <Button style={{minHeight:44}} data-testid="read-daily" disabled={!id.trim() || query.isPending}
        onClick={() => query.mutate(id.trim())}>{query.isPending ? 'Читаем…' : 'Проверить ряд'}</Button>
      <p style={{fontSize:13, color:'var(--muted-foreground)'}}>Два чтения для сверки исходных данных. Котировки не обновляются. Демо M5 в расчёт не входит.</p>
    </Card>
    {query.isError && <p role="alert">{query.error instanceof HistoryIssue ? query.error.message : 'Чтение или расчёт недоступны. Проверьте ID, разрешение quotes.getHistory и поддержку Wasm.'}</p>}
    {result && first && last && <section data-testid="daily-result" style={{overflowWrap:'anywhere'}}>
      <h2 style={{fontSize:18,fontWeight:650}}>{first.source === "DEMO" ? "Демо · " : ""}{first.assetId} · {first.source} · {first.currency}</h2>
      <p>{first.day} — {last.day} · {result.length} дн. UTC</p>
      <p style={{margin:'8px 0'}}>Ряд совпал при повторном чтении. {result.length < 3 ? 'Недостаточно данных для EMA и SMA.' : 'Средние рассчитаны по всем ценам.'}</p>
      {result.length > 10 && <p>Последние 10 строк</p>}
      <Table style={{fontSize:12, fontVariantNumeric:'tabular-nums'}}>
        <TableHeader><TableRow>{['Дата','Цена','EMA(3)','SMA(3)'].map(title => <TableHead key={title}>{title}</TableHead>)}</TableRow></TableHeader>
        <TableBody>{result.slice(-10).map(row => <TableRow key={row.day}>
          <TableCell>{row.day.slice(5).split('-').reverse().join('.')}</TableCell>
          {[row.close,row.ema,row.sma].map((n,i) => <TableCell key={i}>{numeric(n)}</TableCell>)}
        </TableRow>)}</TableBody>
      </Table>
    </section>}
  </main>;
}
