import {
  Button,
  Card,
  CardContent,
  Input,
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@wealthfolio/ui";
import { useLayoutEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { finam } from "@/adapters";
import { BackendError } from "@/lib/backend-error";

type Page = Awaited<ReturnType<NonNullable<typeof finam>["archive"]>>;

function previousDay() {
  const date = new Date();
  do {
    date.setUTCDate(date.getUTCDate() - 1);
  } while ([6, 0].includes(date.getUTCDay()));
  return date.toISOString().slice(0, 10);
}

interface Props {
  live: boolean;
  canImport: boolean;
  onFailure: () => void;
}

// The same local read works without a session. Only the save button can reach Finam.
export function FinamArchive({ live, canImport, onFailure }: Props) {
  const { t } = useTranslation();
  const [ticker, setTicker] = useState(live ? "SBER@MISX" : "ALFA@MISX");
  const [day, setDay] = useState(() => (live ? previousDay() : "2026-12-28"));
  const [page, setPage] = useState<Page>();
  const [received, setReceived] = useState<number>();
  const [pending, setPending] = useState(false);
  const [error, setError] = useState("");
  const sequence = useRef(0);
  useLayoutEffect(() => {
    sequence.current++;
    setPending(false);
    setError("");
    setPage(undefined);
    setReceived(undefined);
    return () => {
      sequence.current++;
    };
  }, [day, ticker, live]);
  if (!finam) return null;
  const symbol = ticker.trim().toUpperCase();
  const valid = !!day && /^[A-Z0-9][A-Z0-9._-]{0,31}@MISX$/.test(symbol);
  async function load(download: boolean) {
    if (!finam || !valid || pending || (download && !canImport)) return;
    const id = ++sequence.current;
    setError("");
    setPage(undefined);
    setReceived(undefined);
    setPending(true);
    try {
      if (download) {
        const result = await finam.importM5(symbol, day);
        if (id !== sequence.current) return;
        setReceived(result.inserted + result.corrected + result.unchanged);
      }
      const result = await finam.archive(symbol, day);
      if (
        id === sequence.current &&
        result.series.instrument === symbol &&
        result.series.interval === "M5"
      )
        setPage(result);
    } catch (cause) {
      if (id !== sequence.current) return;
      const code = cause instanceof BackendError ? cause.errorCode : "";
      setError(
        code === "RATE_LIMITED"
          ? "error_rate"
          : code === "forbidden"
            ? "error_rights"
            : code === "invalid_input"
              ? "symbol_error"
              : "error",
      );
      if (download) onFailure();
    } finally {
      if (id === sequence.current) setPending(false);
    }
  }
  return (
    <Card>
      <CardContent className="space-y-3 p-4">
        <h2 className="font-semibold">{t("settings:finam.archive")}</h2>
        <div className="flex flex-wrap gap-3">
          <label className="min-w-0 flex-1 basis-36">
            {t("settings:finam.m5_symbol")}
            <Input
              dir="ltr"
              value={ticker}
              readOnly={!live}
              maxLength={37}
              spellCheck={false}
              autoComplete="off"
              autoCapitalize="characters"
              onChange={(e) => setTicker(e.target.value)}
            />
          </label>
          <label className="min-w-0 flex-1 basis-36">
            {t("common:date")} · UTC
            <Input
              dir="ltr"
              type="date"
              value={day}
              readOnly={!live}
              max={live ? new Date().toISOString().slice(0, 10) : undefined}
              onChange={(e) => setDay(e.target.value)}
            />
          </label>
        </div>
        {!valid && <p role="alert">{t("settings:finam.symbol_error")}</p>}
        <p className="text-muted-foreground text-sm">
          {t(live ? "settings:finam.archive_info" : "settings:finam.offline")}
        </p>
        <div className="flex flex-wrap gap-2">
          <Button disabled={!canImport || pending || !valid} onClick={() => void load(true)}>
            {t("settings:finam.import_m5")}
          </Button>
          <Button variant="outline" disabled={pending || !valid} onClick={() => void load(false)}>
            {t("settings:finam.read_m5")}
          </Button>
        </div>
        {pending && <p role="status">{t("common:loading")}</p>}
        {error && <p role="alert">{t("settings:finam." + error)}</p>}
        {page && (
          <>
            <p role="status" className="text-sm tabular-nums">
              <bdi>
                {page.series.source} · {page.series.instrument} · M5
              </bdi>
              <br />
              {received !== undefined && (
                <>
                  {t("settings:finam.fetched")} {received} ·{" "}
                </>
              )}
              {t("settings:finam.stored")} {page.rows.length}
            </p>
            {page.gaps.length > 0 && (
              <p role="alert">
                {t("settings:finam.gaps")} {page.gaps.length}
              </p>
            )}
            {page.rows.length > 0 && (
              <div className="max-h-80 overflow-auto" dir="ltr">
                <Table className="text-xs tabular-nums">
                  <TableHeader>
                    <TableRow>
                      {["UTC", "O", "H", "L", "C", "V", "Rev."].map((h) => (
                        <TableHead key={h}>{h}</TableHead>
                      ))}
                    </TableRow>
                  </TableHeader>
                  <TableBody>
                    {page.rows
                      .slice()
                      .reverse()
                      .map(({ candle: c, revision }) => (
                        <TableRow key={c.start}>
                          <TableCell>
                            {new Date(c.start * 1000).toISOString().slice(11, 16)}
                          </TableCell>
                          {[c.open, c.high, c.low, c.close, c.volume, revision].map((v, i) => (
                            <TableCell key={i}>{v}</TableCell>
                          ))}
                        </TableRow>
                      ))}
                  </TableBody>
                </Table>
              </div>
            )}
          </>
        )}
      </CardContent>
    </Card>
  );
}
