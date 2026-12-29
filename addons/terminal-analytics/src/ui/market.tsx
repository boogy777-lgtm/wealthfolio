import { Badge, Button, Card, Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@wealthfolio/ui";
import { Check, ChevronRight } from "lucide-react";
import { futuresSize, indicators } from "../engine";
import type { ScreenProps } from "../platform";
import { PriceChart } from "./charts";
import { endTimes, fmt, market, sectors, selectedAsset, session, signed, tone } from "./demo";

const sectorNames = { all: "Все", ...sectors };

export function Market({ settings, save, go }: ScreenProps) {
  const sector = settings.sector === "bank" || settings.sector === "energy" ? settings.sector : "all";
  const shown = market.filter(asset => sector === "all" || asset.sector === sector);
  return (
    <>
      <p className="sub">Акции · DEMO · {session}</p>
      <div className="choices" role="group" aria-label="Отрасль">
        {Object.entries(sectorNames).map(([id, name]) =>
          <Button key={id} variant={id === sector ? "default" : "outline"}
            data-testid={`sector-${id}`} aria-pressed={id === sector}
            onClick={() => save({ sector: id })}>{name}</Button>)}
      </div>
      <div className="between">
        <h2>Выросли {shown.filter(asset => asset.change > 0).length} из {shown.length}</h2>
        <span className="note">За день</span>
      </div>
      <div className="market">
        {shown.map(asset => {
          const selected = settings.asset === asset.ticker;
          return (
            <Button className={`tile ${tone(asset.change)}`} variant="secondary" key={asset.ticker}
              style={{minHeight: (8 + Math.min(Math.abs(asset.change), 6) * 0.6) + "rem"}}
              aria-pressed={selected} data-testid={`asset-${asset.ticker}`}
              onClick={() => { save({ asset: asset.ticker, start: "bt-09" }); go("instrument"); }}>
              <span className="between"><strong>{asset.ticker}</strong>{selected && <Check />}</span>
              <span className="big">{signed(asset.change)} %</span>
              <span>{asset.closes.at(-1)} ₽ · {sectors[asset.sector]}</span>
            </Button>
          );
        })}
      </div>
      <p className="note">Выберите акцию, чтобы открыть её показатели и график. Изменение указано к предыдущему закрытию дня. Чем больше изменение по модулю, тем выше плитка, до предела 6 %.</p>
    </>
  );
}

export function Instrument({ settings, go }: ScreenProps) {
  const asset = selectedAsset(settings);
  return (
    <>
      <p className="sub">{sectors[asset.sector]} · DEMO · {session}</p>
      <Card className="block">
        <div className="between">
          <h2>{asset.name}</h2><Badge variant="outline">Акция</Badge>
        </div>
        <div className="pair">
          <span className="big">{asset.closes.at(-1)} ₽</span>
          <strong className={tone(asset.change)}>{signed(asset.change)} % за день</strong>
        </div>
        <Table>
          <TableBody>
            <TableRow><TableCell>Оборот</TableCell><TableCell>{asset.turnover} млн ₽</TableCell></TableRow>
            <TableRow><TableCell>Капитализация</TableCell><TableCell>{asset.cap} млрд ₽</TableCell></TableRow>
            <TableRow><TableCell>Сессия</TableCell><TableCell>Основная</TableCell></TableRow>
          </TableBody>
        </Table>
      </Card>
      <Button className="action" data-testid="open-chart" onClick={() => go("bt-01")}>
        Открыть график<ChevronRight className="forward" />
      </Button>
    </>
  );
}

export function Technical({ settings, save, go }: ScreenProps) {
  const asset = selectedAsset(settings);
  const rows = indicators(asset.closes);
  const sma = settings.sma !== "off";
  return (
    <>
      <p className="sub">{asset.ticker} · M5 · {session}</p>
      <div className="split">
        <Card className="block">
          <div className="between">
            <div className="pair">
              <strong className="big">{asset.closes.at(-1)} ₽</strong>
              <strong className={tone(asset.change)}>{signed(asset.change)} %</strong>
            </div>
            <Badge variant="outline">DEMO</Badge>
          </div>
          <PriceChart closes={asset.closes} rows={rows} sma={sma} />
          <div className="between legend">
            <strong className="price">Цена</strong>
            <strong className="average">EMA(3)</strong>
            <Button variant={sma ? "secondary" : "outline"} data-testid="toggle-sma"
              aria-pressed={sma} className={sma ? "simple" : ""} onClick={() => save({ sma: sma ? "off" : "on" })}>
              {sma && <Check />}SMA(3)
            </Button>
          </div>
        </Card>
        <div className="stack">
          <Card className="block">
            <h2>Закрытия свечей</h2>
            <Table>
              <TableHeader><TableRow><TableHead>UTC</TableHead><TableHead>Цена, ₽</TableHead>
                <TableHead>EMA(3)</TableHead>{sma && <TableHead>SMA(3)</TableHead>}</TableRow></TableHeader>
              <TableBody>{rows.map((row, i) =>
                <TableRow key={endTimes[i]} data-state={row.cross ? "selected" : undefined}>
                  <TableCell>{endTimes[i]}</TableCell>
                  <TableCell>{fmt(row.close)} {row.cross !== 0 &&
                    <strong className={tone(row.cross)} aria-label={row.cross > 0 ? "Пересечение вверх" : "Пересечение вниз"}>
                      {row.cross > 0 ? "↑" : "↓"}
                    </strong>}</TableCell>
                  <TableCell>{fmt(row.ema)}</TableCell>{sma && <TableCell>{fmt(row.sma)}</TableCell>}
                </TableRow>)}</TableBody>
            </Table>
            <p className="note">Средние доступны с третьей свечи. Стрелки показывают пересечения цены и EMA.</p>
          </Card>
          <Button className="action" data-testid="open-board" onClick={() => go("bt-08")}>
            Опционная доска<ChevronRight className="forward" />
          </Button>
        </div>
      </div>
    </>
  );
}

export function Futures() {
  return (
    <>
      <p className="sub">Контрольные примеры F01 и F04 · лонг</p>
      <Card className="block">
        <h2>Размер позиции</h2>
        <p>Вход 1 000 п. · цель 1 040 п. · стоп 980 п.</p>
        <Table>
          <TableHeader><TableRow><TableHead>Пример</TableHead><TableHead>Капитал, ₽</TableHead><TableHead>Контракты</TableHead></TableRow></TableHeader>
          <TableBody>{[100000, 4000].map((capital, i) =>
            <TableRow key={capital}><TableCell>{i === 0 ? "F01" : "F04"}</TableCell>
              <TableCell>{fmt(capital)}</TableCell><TableCell><strong>{futuresSize(capital)}</strong></TableCell>
            </TableRow>)}</TableBody>
        </Table>
        <p className="note">Риск 2 % капитала. Шаг 0,5 п. стоит 5 ₽. Обеспечение на контракт составляет 5 000 ₽.</p>
        <p>В F04 лимит риска равен 80 ₽. Возможный убыток на один контракт составляет 200 ₽. Оба ограничения исключают даже один контракт.</p>
      </Card>
      <p className="note">Доступна проверка на фиксированных данных. Редактирование уровней пока не реализовано.</p>
    </>
  );
}
