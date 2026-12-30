import { Badge, Button, Card } from "@wealthfolio/ui";
import {
  ArrowLeft, Bell, Bot, Calendar, ChartCandlestick, ChartLine, ChartSpline, ChevronRight,
  Clock, Coins, FileText, Layers, LayoutGrid, Percent, PiggyBank, Table as Grid, Users,
  type LucideIcon,
} from "lucide-react";
import type { ComponentType } from "react";
import type { ScreenProps } from "../platform";
import { PriceChart } from "./charts";
import { market, selectedAsset, selection, session, signed } from "./demo";
import { Journal, Basis, Candle } from "./events";
import { Market, Instrument, Technical, Futures } from "./market";
import { Board, Position, Contract } from "./options";
import { styles } from "./styles";

interface Tool {
  slug: string;
  name: string;
  icon: LucideIcon;
  detail: string;
  View?: ComponentType<ScreenProps>;
}

function catalog({ settings }: ScreenProps): Tool[] {
  const { asset, contract, qty } = selection(settings);
  return [
    { slug: "bt-09", name: "Карта рынка", icon: LayoutGrid, detail: "Выросли 2 из 4 акций", View: Market },
    { slug: "bt-01", name: "Технический анализ", icon: ChartCandlestick, detail: `${asset.ticker} · M5 · EMA и SMA`, View: Technical },
    { slug: "bt-08", name: "Опционная доска", icon: Grid, detail: `${asset.ticker}-03 · 3 страйка`, View: Board },
    { slug: "bt-05", name: "Опционы", icon: ChartSpline, detail: `${contract} × ${qty}`, View: Position },
    { slug: "bt-02", name: "Фьючерсы", icon: Layers, detail: "Два контрольных расчёта", View: Futures },
    { slug: "bt-03", name: "Акции", icon: ChartLine, detail: "Расчёт лотов и результата позиции по уровням цены." },
    { slug: "bt-04", name: "Облигации", icon: FileText, detail: "Расчёт цены, доходности и графика выплат по выпуску." },
    { slug: "bt-06", name: "Фандинг", icon: Percent, detail: "Проверка начислений и списаний по дням." },
    { slug: "bt-07", name: "Накопления", icon: PiggyBank, detail: "Расчёт суммы накоплений или ежемесячного взноса." },
    { slug: "bt-10", name: "Позиции участников", icon: Users, detail: "Сравнение длинных и коротких позиций по группам участников." },
    { slug: "bt-11", name: "Календарь", icon: Calendar, detail: "Рыночные события и выплаты по выбранному выпуску." },
    { slug: "bt-12", name: "Робо Трейдер", icon: Bot, detail: "Наблюдение за условиями и доставка уведомлений. В демо доступен только журнал двух событий." },
  ];
}

function Catalog(props: ScreenProps) {
  const { go, save } = props;
  const tools = catalog(props);
  const alfa = market[0]!;
  function toolRow({ slug, name, icon: Icon, detail, View }: Tool) {
    return (
      <Button key={slug} className="item" variant="ghost" data-testid={`open-${slug}`}
        onClick={() => { if (View) save({ start: slug === "bt-02" ? "catalog" : slug }); go(slug); }}>
        <span className="symbol"><Icon /></span>
        <span className="copy"><strong>{name}</strong>{View && <span>{detail}</span>}</span>
        <span className="code">{slug.toUpperCase()}</span>
        {View ? <ChevronRight className="forward" /> : <Clock className="pending" aria-label="Не реализовано" />}
      </Button>
    );
  }
  return (
    <>
      <p className="sub">Синтетические данные · {session}</p>
      <div className="split">
        <div className="stack">
          <Card className="block">
            <div className="between">
              <h2>{alfa.ticker} · M5</h2>
              <span className="note">Закрытие, UTC</span>
            </div>
            <div className="pair">
              <strong className="big">{alfa.closes.at(-1)} ₽</strong>
              <strong className="gain">{signed(alfa.change)} % за день</strong>
            </div>
            <PriceChart closes={alfa.closes} compact />
            <Button className="action" data-testid="open-events" onClick={() => go("events")}>
              <Bell />События · 2<ChevronRight className="forward" />
            </Button>
          </Card>
          <Button className="action" data-testid="open-m5" onClick={() => go("m5")}>
            <Coins />Архив M5 · EMA и SMA<ChevronRight className="forward" />
          </Button>
          <Button className="action" variant="outline" data-testid="open-daily" onClick={() => go("daily")}>
            <Coins />Дневные цены Wealthfolio<ChevronRight className="forward" />
          </Button>
        </div>
        <div className="stack">
          <div className="between"><h2>Инструменты</h2><span className="note">5 из 12 в демо</span></div>
          <Card className="listing">{tools.filter(tool => tool.View).map(toolRow)}</Card>
          <h2 className="unavailable">Не реализовано</h2>
          <Card className="listing disabled-tools">{tools.filter(tool => !tool.View).map(toolRow)}</Card>
        </div>
      </div>
    </>
  );
}

// These are links to named host pages. OS Back is left to the host history.
function parentLink({ slug, settings: { start } }: ScreenProps) {
  switch (slug) {
    case "basis": return "events";
    case "candle": return "basis";
    case "instrument": return "bt-09";
    case "bt-01": return start === "bt-09" ? "instrument" : "";
    case "bt-08": return start === "bt-08" ? "" : "bt-01";
    case "bt-05": return start === "bt-05" ? "" : "bt-08";
    case "contract": return "bt-05";
    default: return "";
  }
}

export function Screen(props: ScreenProps) {
  const { slug, settings, go, error } = props;
  const tool = catalog(props).find(entry => entry.slug === slug);
  const pages: Record<string, [string, ComponentType<ScreenProps>]> = {
    "": ["Аналитика", Catalog],
    events: ["События", Journal],
    basis: ["Основание события", Basis],
    candle: ["Исходная свеча", Candle],
    instrument: [selectedAsset(settings).ticker, Instrument],
    contract: ["График контракта", Contract],
  };
  const page = pages[slug];
  const title = page?.[0] ?? (slug === "bt-05" ? "Опционная позиция" : tool?.name);
  const View = page?.[1] ?? tool?.View;
  return (
    <main lang="ru" className="analytics" data-testid={`screen-${slug || "catalog"}`}>
      <style>{styles}</style>
      <header>
        {slug && <Button variant="ghost" size="icon" aria-label="Назад" data-testid="back"
          onClick={() => go(parentLink(props))}><ArrowLeft className="forward" /></Button>}
        <h1>{title}</h1>
        <Badge variant="info-subtle">Демо</Badge>
      </header>
      {error && <p role="alert">{error}</p>}
      {View ? <View {...props} /> :
        <Card className="block">
          <div className="between"><h2>Не реализовано</h2><Badge variant="outline">{slug.toUpperCase()}</Badge></div>
          <p>{tool?.detail}</p>
          <Button variant="outline" onClick={() => go("")}>В каталог</Button>
        </Card>}
    </main>
  );
}
