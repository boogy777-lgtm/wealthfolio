import { Badge, Button, Card, Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@wealthfolio/ui";
import { Check, ChevronRight, Minus, Plus } from "lucide-react";
import { optionBreakEven, optionPnl } from "../engine";
import type { ScreenProps } from "../platform";
import { PositionChart, PriceChart } from "./charts";
import { endTimes, fmt, selection, session, signed, tone, type Kind } from "./demo";

const expiry = "01.03.2025";

export function Board({ settings, save, go }: ScreenProps) {
  const { asset, option, kind, label, premium } = selection(settings);
  return (
    <>
      <p className="sub">{asset.ticker}-03 · DEMO · {session}</p>
      <div className="split">
        <Card className="block">
          <div className="between">
            <h2>Фьючерс {asset.future} п.</h2>
            <Badge variant="outline">До {expiry}</Badge>
          </div>
          <Table className="board">
            <TableHeader><TableRow><TableHead>Call, п.</TableHead><TableHead>Страйк</TableHead>
              <TableHead>Put, п.</TableHead></TableRow></TableHeader>
            <TableBody>{asset.options.map(row => {
              const price = (side: Kind) => {
                const active = option === row && kind === side;
                const value = fmt(row[side].at(-1)!);
                return (
                  <TableCell>
                    <Button data-testid={`${side}-${row.strike}`} aria-pressed={active}
                      aria-label={`${side} ${row.strike}, премия ${value} п.`} variant={active ? "default" : "outline"}
                      onClick={() => save({ strike: String(row.strike), kind: side })}>
                      {active && <Check />}{value}
                    </Button>
                  </TableCell>
                );
              };
              return (
                <TableRow key={row.strike} data-state={row === option ? "selected" : undefined}>
                  {price("call")}<TableCell><strong>{row.strike}</strong></TableCell>{price("put")}
                </TableRow>
              );
            })}</TableBody>
          </Table>
          <p className="note">Выберите премию Call или Put. Цена базового фьючерса может отличаться от цены акции.</p>
        </Card>
        <div className="stack">
          <Card className="block" aria-live="polite">
            <h2>{label} {option.strike} · премия {fmt(premium)} п.</h2>
            <p>Покупка опциона на {asset.ticker}-03. Один пункт стоит 10 ₽. Комиссии не учитываются.</p>
          </Card>
          <Button className="action" data-testid="open-position" onClick={() => go("bt-05")}>
            Рассчитать позицию<ChevronRight className="forward" />
          </Button>
        </div>
      </div>
    </>
  );
}

export function Position({ settings, save, go }: ScreenProps) {
  const { contract, asset, option, kind, qty, premium } = selection(settings);
  const { strike } = option;
  const be = optionBreakEven(strike, premium, kind);
  const result = (spot: number) => optionPnl(spot, strike, premium, qty, kind);
  const points = [80, 90, 100, 110, 120];
  const curve = [...new Set([...points, be])].sort((a, b) => a - b).map(spot => ({ spot, pnl: result(spot) }));
  const scenario = kind === "call" ? 110 : 90;
  const pnl = result(scenario);
  return (
    <>
      <p className="sub">{contract} · до {expiry}</p>
      <div className="split">
        <Card className="block">
          <div className="between">
            <h2>Контракты</h2>
            <div className="pair">
              <Button variant="outline" size="icon" data-testid="qty-minus" aria-label="Уменьшить количество"
                disabled={qty === 1} onClick={() => save({ qty: String(qty - 1) })}><Minus /></Button>
              <strong aria-live="polite" data-testid="qty">{qty}</strong>
              <Button variant="outline" size="icon" data-testid="qty-plus" aria-label="Увеличить количество"
                disabled={qty === 5} onClick={() => save({ qty: String(qty + 1) })}><Plus /></Button>
            </div>
          </div>
          <div className="pair">
            <strong className={`big ${tone(pnl)}`} data-testid="pnl">{signed(pnl)} ₽</strong>
            <span className="sub">при цене {scenario} п.</span>
          </div>
          <PositionChart data={curve} />
          <p className="note">Результат на экспирации, ₽ · цена фьючерса, п.</p>
          <div className="between"><span>Безубыточность</span><strong>{fmt(be)} п.</strong></div>
          <div className="between"><span>Мин. результат</span><strong>{signed(result(strike))} ₽</strong></div>
        </Card>
        <div className="stack">
          <Card className="block">
            <h2>Покупка · премия {fmt(premium)} п.</h2>
            <p className="note">{asset.ticker}-03 · {asset.future} п. · {session}<br />Множитель 10 ₽/п. · без комиссий</p>
            <Table>
              <TableHeader><TableRow><TableHead>Фьючерс, п.</TableHead><TableHead>Результат, ₽</TableHead></TableRow></TableHeader>
              <TableBody>{curve.map(({ spot, pnl }) =>
                <TableRow key={spot} data-state={spot === scenario ? "selected" : undefined}>
                  <TableCell>{fmt(spot)}</TableCell><TableCell className={tone(pnl)}>{signed(pnl)}</TableCell>
                </TableRow>)}</TableBody>
            </Table>
          </Card>
          <Button className="action" data-testid="open-contract" onClick={() => go("contract")}>
            График контракта<ChevronRight className="forward" />
          </Button>
        </div>
      </div>
    </>
  );
}

export function Contract({ settings }: ScreenProps) {
  const { option, kind, contract, premium } = selection(settings);
  const closes = option[kind];
  return (
    <>
      <p className="sub">{contract} · до {expiry}</p>
      <div className="split">
        <Card className="block">
          <div className="between"><h2>Премия · {fmt(premium)} п.</h2><Badge variant="outline">M5</Badge></div>
          <PriceChart closes={closes} label="Премия, п." />
          <p className="note">DEMO · {session}</p>
        </Card>
        <Card className="block">
          <h2>Цена контракта</h2>
          <Table>
            <TableHeader><TableRow><TableHead>Закрытие, UTC</TableHead><TableHead>Премия, п.</TableHead></TableRow></TableHeader>
            <TableBody>{closes.map((value, i) =>
              <TableRow key={endTimes[i]}><TableCell>{endTimes[i]}</TableCell><TableCell>{fmt(value)}</TableCell></TableRow>
            )}</TableBody>
          </Table>
        </Card>
      </div>
    </>
  );
}
