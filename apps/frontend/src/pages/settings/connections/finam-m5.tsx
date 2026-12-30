import { Button, Card, CardContent, Switch } from "@wealthfolio/ui";
import { useTranslation } from "react-i18next";
import { useM5 } from "@/features/finam/m5-context";
import { M5Result } from "@/features/finam/m5-result";

export function FinamM5({ allowed, locked }: { allowed: boolean; locked: boolean }) {
  const { t } = useTranslation();
  const model = useM5();
  if (!model) return null;
  const { status, run, busy, failed, reload } = model;
  const disabled = locked || busy || !allowed;
  return (
    <Card>
      <CardContent className="space-y-3 p-4 text-sm">
        <h2 className="text-base font-semibold">{t("settings:finam.m5_title")}</h2>
        {failed && (
          <div role="alert" className="space-y-2">
            <p>{t("settings:finam.m5_failed")}</p>
            {!status && <Button onClick={reload}>{t("common:retry")}</Button>}
          </div>
        )}
        {status && !status.available && <p>{t("settings:finam.m5_disabled")}</p>}
        {status?.available && (
          <>
            <fieldset>
              <legend className="sr-only">{t("settings:finam.m5_symbol")}</legend>
              <div className="grid grid-cols-2 gap-2">
                {(["ALFA@MISX", "BETA@MISX"] as const).map((symbol) => (
                  <Button
                    key={symbol}
                    dir="ltr"
                    className="min-h-11 px-1"
                    aria-pressed={status.symbol === symbol}
                    variant={status.symbol === symbol ? "default" : "outline"}
                    disabled={busy || locked}
                    onClick={() => {
                      if (status.symbol !== symbol)
                        run({ symbol, days: status.days, enabled: false });
                    }}
                  >
                    {symbol}
                  </Button>
                ))}
              </div>
            </fieldset>
            <fieldset>
              <legend className="mb-1.5">{t("settings:finam.m5_days")}</legend>
              <div className="grid grid-cols-3 gap-2">
                {([1, 7, 30] as const).map((days) => (
                  <Button
                    key={days}
                    className="min-h-11"
                    aria-pressed={status.days === days}
                    variant={status.days === days ? "secondary" : "outline"}
                    disabled={busy || locked}
                    onClick={() => {
                      if (status.days !== days)
                        run({ symbol: status.symbol, days, enabled: status.enabled });
                    }}
                  >
                    {days}
                  </Button>
                ))}
              </div>
            </fieldset>
            <div role="status">
              <M5Result status={status} />
            </div>
            <div className="space-y-1 border-t pt-2">
              <label className="flex min-h-11 items-center justify-between gap-3 font-medium">
                {t("settings:finam.m5_auto", { symbol: status.symbol })}
                <Switch
                  aria-label={t("settings:finam.m5_auto", { symbol: status.symbol })}
                  checked={status.enabled}
                  disabled={busy || (disabled && !status.enabled)}
                  onCheckedChange={(enabled) =>
                    run({ symbol: status.symbol, days: status.days, enabled })
                  }
                />
              </label>
              <p className="text-muted-foreground">
                {t(
                  allowed || status.enabled
                    ? "settings:finam.m5_notice"
                    : "settings:finam.m5_required",
                )}
              </p>
            </div>
            {status.running ? (
              <Button
                className="min-h-11 w-full"
                variant="outline"
                disabled={busy}
                onClick={() => run("stop")}
              >
                {t("settings:finam.m5_stop")}
              </Button>
            ) : (
              <Button
                className="min-h-11 w-full"
                disabled={disabled || !navigator.onLine}
                onClick={() => run("manual")}
              >
                {t("common:refresh")}
              </Button>
            )}
          </>
        )}
      </CardContent>
    </Card>
  );
}
