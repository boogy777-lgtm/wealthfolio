import { ChartContainer } from "@wealthfolio/ui";
import {
  Area, CartesianGrid, ComposedChart, Line, ReferenceDot, ReferenceLine,
  Tooltip, XAxis, YAxis,
} from "recharts";
import type { indicators } from "../engine";
import { endTimes, fmt } from "./demo";

const config = {
  close: { label: "Цена", color: "var(--price)" },
  ema: { label: "EMA(3)", color: "var(--average)" },
  sma: { label: "SMA(3)", color: "var(--simple)" },
  pnl: { label: "Результат", color: "var(--price)" },
};
const ticks = { fill: "var(--muted-foreground)", fontSize: 11 };
const popover = { background: "var(--card)", border: "1px solid var(--border)", borderRadius: 8 };

interface PriceChartProps {
  closes: number[];
  rows?: ReturnType<typeof indicators>;
  sma?: boolean;
  focus?: number;
  compact?: boolean;
  label?: string;
}

// All timestamps on these charts are close times. Event details also show bar starts.
export function PriceChart({ closes, rows, sma, focus, compact, label = "Цена, ₽" }: PriceChartProps) {
  const values = closes.map((close, i) => ({ ...rows?.[i], time: endTimes[i], close }));
  return (
    <ChartContainer
      config={config}
      className={compact ? "plot compact" : "plot"}
      aria-label={`${label} по времени закрытия свечи, UTC`}
      dir="ltr"
    >
      <ComposedChart data={values} margin={{ top: 8, right: 3, left: 3, bottom: 0 }}>
        <CartesianGrid vertical={false} stroke="var(--border)" />
        <XAxis dataKey="time" tick={ticks} axisLine={false} tickLine={false} height={24}
          padding={{ left: 16, right: 14 }} minTickGap={2} />
        <YAxis orientation="right" width={32} tick={ticks} axisLine={false} tickLine={false}
          domain={["dataMin - 0.5", "dataMax + 0.5"]} allowDecimals={false} tickCount={4} />
        <Tooltip contentStyle={popover} formatter={value => fmt(Number(value))} />
        <Area dataKey="close" name={label} type="linear" baseValue="dataMin"
          stroke="var(--color-close)" strokeWidth={2.5} fill="var(--color-close)" fillOpacity={0.09}
          dot={{ r: 3, fill: "var(--color-close)" }} isAnimationActive={false} />
        {rows && <Line dataKey="ema" name="EMA(3)" type="linear" stroke="var(--color-ema)"
          strokeWidth={2} dot={{ r: 2 }} isAnimationActive={false} />}
        {sma && rows && <Line dataKey="sma" name="SMA(3)" type="linear" stroke="var(--color-sma)"
          strokeDasharray="4 3" strokeWidth={2} dot={{ r: 2 }} isAnimationActive={false} />}
        {focus !== undefined && <>
          <ReferenceLine x={endTimes[focus]} stroke="var(--muted-foreground)" strokeDasharray="3 4" />
          <ReferenceDot x={endTimes[focus]} y={closes[focus]} r={5} fill="var(--price)"
            stroke="var(--card)" strokeWidth={2} />
        </>}
      </ComposedChart>
    </ChartContainer>
  );
}

export function PositionChart({ data }: { data: { spot: number; pnl: number }[] }) {
  return (
    <ChartContainer config={config} className="plot" aria-label="Результат на экспирации, ₽" dir="ltr">
      <ComposedChart data={data} margin={{ top: 6, right: 0, left: 2, bottom: 0 }}>
        <CartesianGrid vertical={false} stroke="var(--border)" />
        <XAxis dataKey="spot" type="number" domain={["dataMin", "dataMax"]} padding={{ left: 10, right: 14 }}
          tick={ticks} axisLine={false} tickLine={false} height={24} ticks={[80, 90, 100, 110, 120]} />
        <YAxis orientation="right" width={44} tick={ticks} axisLine={false} tickLine={false} />
        <Tooltip contentStyle={popover} labelFormatter={value => `${value} п.`} />
        <ReferenceLine y={0} stroke="var(--muted-foreground)" strokeDasharray="3 3" />
        <Line dataKey="pnl" name="Результат, ₽" type="linear" stroke="var(--color-pnl)"
          strokeWidth={2.5} dot={{ r: 3, fill: "var(--color-pnl)" }} isAnimationActive={false} />
      </ComposedChart>
    </ChartContainer>
  );
}
