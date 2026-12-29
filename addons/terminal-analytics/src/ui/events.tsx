import { Badge, Button, Card, Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@wealthfolio/ui";
import { ArrowDownRight, ArrowUpRight, ChevronRight } from "lucide-react";
import { indicators } from "../engine";
import type { ScreenProps } from "../platform";
import { PriceChart } from "./charts";
import { candles, endTimes, fmt, market, openTimes, session, tone } from "./demo";

const filters = [
  ["all", "Все"],
  ["up", "Сигнал"],
  ["down", "Отмена"],
] as const;

export function Journal({ settings, save, go }: ScreenProps) {
  const filter = filters.find(([id]) => id === settings.eventFilter)?.[0] ?? "all";
  const rows = indicators(market[0]!.closes);
  return (
    <>
      <p className="sub">ALFA · M5 · {session}</p>
      <div className="choices" role="group" aria-label="Фильтр событий">
        {filters.map(([id, name]) =>
          <Button key={id} variant={id === filter ? "default" : "outline"}
            data-testid={`filter-${id}`} aria-pressed={id === filter}
            onClick={() => save({ eventFilter: id })}>{name}</Button>)}
      </div>
      <Card className="listing">
        {rows.map(({ cross, close, ema }, i) => {
          if (!cross || (filter === "up" && cross < 0) || (filter === "down" && cross > 0)) return null;
          const up = cross === 1;
          const Icon = up ? ArrowUpRight : ArrowDownRight;
          return (
            <Button className="item" variant="ghost" key={i} data-testid={`event-${i}`}
              aria-current={String(i) === settings.event ? "true" : undefined}
              onClick={() => { save({ event: String(i) }); go("basis"); }}>
              <span className={`symbol ${tone(cross)}`}><Icon /></span>
              <span className="copy">
                <strong>{up ? "Цена выше EMA" : "Отмена сигнала"}</strong>
                <span>Цена {fmt(close)} · EMA(3) {fmt(ema)}</span>
              </span>
              <bdi>{endTimes[i]}</bdi><ChevronRight className="forward" />
            </Button>
          );
        })}
      </Card>
      <p className="note">Журнал показывает время закрытия свечи. Выберите событие, чтобы проверить основание.</p>
    </>
  );
}

export function Basis({ settings, go }: ScreenProps) {
  const index = settings.event === "4" ? 4 : 3;
  const { closes } = market[0]!;
  // Evaluate the prefix only. The next bar cannot affect the recorded decision.
  const snapshot = closes.slice(0, index + 1);
  const rows = indicators(snapshot);
  const { close, ema, cross } = rows[index]!;
  const up = cross > 0;
  return (
    <>
      <p className="sub">ALFA · M5 · 01.01.2025 · {endTimes[index]} UTC</p>
      <div className="split">
        <Card className="block">
          <div className="between">
            <Badge variant={up ? "success-subtle" : "destructive-subtle"}>
              {up ? "Сигнал подтверждён" : "Сигнал отменён"}
            </Badge>
            <span className="note">Правило 1.0</span>
          </div>
          <div className="headline">
            <span className="price">Цена {fmt(close)}</span>
            <span>{up ? ">" : "<"}</span>
            <span className="average">EMA {fmt(ema)}</span>
          </div>
          <PriceChart closes={snapshot} rows={rows} focus={index} />
          <p className="note">Закрытие и EMA(3), ₽ · время закрытия, UTC</p>
        </Card>
        <div className="stack">
          <Card className="block">
            <h2>{up ? "Пересечение снизу вверх" : "Обратное пересечение"}</h2>
            <Table>
              <TableHeader><TableRow><TableHead>Время</TableHead><TableHead>Цена, ₽</TableHead>
                <TableHead>EMA(3)</TableHead><TableHead>SMA(3)</TableHead></TableRow></TableHeader>
              <TableBody>{[index - 1, index].map(i =>
                <TableRow key={i} data-state={i === index ? "selected" : undefined}>
                  <TableCell>{endTimes[i]}</TableCell><TableCell>{fmt(rows[i]!.close)}</TableCell>
                  <TableCell>{fmt(rows[i]!.ema)}</TableCell><TableCell>{fmt(rows[i]!.sma)}</TableCell>
                </TableRow>)}</TableBody>
            </Table>
            <p className="note">{up
              ? "На предыдущем закрытии цена совпадала с EMA(3). На этом закрытии цена выше средней."
              : "Цена опустилась ниже EMA(3). Событие в 10:20 осталось в журнале."}</p>
          </Card>
          <Button className="action" data-testid="open-candle" onClick={() => go("candle")}>
            Исходная свеча · {openTimes[index]}<ChevronRight className="forward" />
          </Button>
        </div>
      </div>
    </>
  );
}

export function Candle({ settings, go }: ScreenProps) {
  const index = settings.event === "4" ? 4 : 3;
  const bar = candles[index]!;
  return (
    <>
      <p className="sub">ALFA · M5 · 01.01.2025 · DEMO</p>
      <Card className="block">
        <div className="between">
          <h2>{openTimes[index]}–{endTimes[index]} UTC</h2>
          <Badge variant="success-subtle">Закрыта</Badge>
        </div>
        <Table>
          <TableBody>
            <TableRow><TableCell>Открытие</TableCell><TableCell>{fmt(bar.open)} ₽</TableCell></TableRow>
            <TableRow><TableCell>Максимум</TableCell><TableCell>{fmt(bar.high)} ₽</TableCell></TableRow>
            <TableRow><TableCell>Минимум</TableCell><TableCell>{fmt(bar.low)} ₽</TableCell></TableRow>
            <TableRow data-state="selected"><TableCell>Закрытие</TableCell>
              <TableCell><strong>{fmt(bar.close)} ₽</strong></TableCell></TableRow>
            <TableRow><TableCell>Объём</TableCell><TableCell>{fmt(bar.volume)} шт.</TableCell></TableRow>
          </TableBody>
        </Table>
        <p className="note">Основная сессия · ревизия 1 · без корректировок</p>
      </Card>
      <Button data-testid="to-events" className="action" onClick={() => go("events")}>
        Вернуться в журнал
      </Button>
    </>
  );
}
