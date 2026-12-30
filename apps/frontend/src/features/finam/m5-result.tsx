import { Badge, useDateFormatting, useNumberFormatting } from "@wealthfolio/ui";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { Link } from "react-router-dom";
import type { M5Status } from "@/adapters/tauri/finam";
import { useBalancePrivacy } from "@/hooks/use-balance-privacy";
import { useM5 } from "./m5-context";

export function M5Summary() {
  const status = useM5()?.status;
  if (!status?.available || !status.enabled) return null;
  return <M5Result status={status} compact />;
}

export function M5Result({ status, compact }: { status: M5Status; compact?: boolean }) {
  const { t } = useTranslation();
  const dates = useDateFormatting();
  const numbers = useNumberFormatting();
  const { isBalanceHidden } = useBalancePrivacy();
  const { snapshot, running, symbol } = status;
  const stamp = (seconds: number | null) =>
    seconds == null ? (
      "—"
    ) : (
      <bdi>
        {dates.formatDateTime(new Date(seconds * 1000), {
          dateStyle: "short",
          timeStyle: "short",
          timeZone: "UTC",
        })}{" "}
        UTC
      </bdi>
    );
  const value = (price: number | null) =>
    isBalanceHidden
      ? "••••"
      : price == null
        ? "—"
        : numbers.formatDecimal(price, { maximumFractionDigits: 6 });
  const validUntil = snapshot?.validUntil;
  const [expired, setExpired] = useState<number>();
  const fresh =
    snapshot?.fresh &&
    !running &&
    navigator.onLine &&
    (validUntil == null || (validUntil !== expired && validUntil * 1000 > Date.now()));
  // Expire only the label. Automatic updates remain lifecycle-driven.
  useEffect(() => {
    if (!fresh || validUntil == null) return;
    const timer = setTimeout(() => setExpired(validUntil), validUntil * 1000 - Date.now());
    return () => clearTimeout(timer);
  }, [fresh, validUntil]);
  const labels = snapshot && (
    <div className="flex flex-wrap gap-2">
      <Badge variant={fresh ? "success-subtle" : "secondary"}>
        {t(fresh ? "settings:finam.m5_fresh" : "settings:finam.m5_saved")}
      </Badge>
      <Badge variant={snapshot.complete ? "outline" : "warning-subtle"}>
        {t(snapshot.complete ? "settings:finam.m5_full" : "settings:finam.m5_partial")}
      </Badge>
    </div>
  );
  const empty = t(running ? "common:loading" : "settings:finam.m5_empty");
  if (compact) {
    if (isBalanceHidden) return null;
    return (
      <Link
        to="/settings/connections/finam"
        className="bg-card hover:bg-accent mb-3 flex flex-wrap items-center justify-between gap-2 rounded-lg border p-3 text-xs tabular-nums"
      >
        <span className="font-medium">
          {t("settings:finam.simulator")} · <bdi>{symbol} · M5</bdi>
        </span>
        {snapshot ? (
          <>
            {labels}
            <bdi className="font-medium [overflow-wrap:anywhere]">
              A {value(snapshot.a)} · B {value(snapshot.b)}
            </bdi>
            <span className="text-muted-foreground">
              {t("settings:finam.m5_last")} {stamp(snapshot.lastStart)}
            </span>
          </>
        ) : (
          <span>{empty}</span>
        )}
      </Link>
    );
  }
  return (
    <div className="space-y-2 tabular-nums">
      {!navigator.onLine && <p>{t("sync:quietStatus.offline")}</p>}
      {snapshot ? (
        <>
          {labels}
          <dl className="bg-muted flex flex-wrap gap-3 rounded-lg p-3">
            {(["a", "b"] as const).map((key) => (
              <div key={key} className="min-w-0 grow">
                <dt className="text-muted-foreground text-xs">{key.toUpperCase()}</dt>
                <dd className="text-lg font-semibold [overflow-wrap:anywhere]">
                  {value(snapshot[key])}
                </dd>
              </div>
            ))}
          </dl>
          {(snapshot.a == null || snapshot.b == null) && (
            <p className="text-muted-foreground">{t("settings:finam.m5_warming")}</p>
          )}
          <dl className="text-muted-foreground space-y-1">
            {(
              [
                [t("settings:finam.m5_last"), stamp(snapshot.lastStart)],
                [t("settings:finam.m5_calc"), stamp(snapshot.asOf)],
                [t("settings:finam.gaps"), numbers.formatDecimal(snapshot.gaps)],
              ] as const
            ).map(([label, displayed]) => (
              <div key={label} className="flex flex-wrap justify-between gap-x-2">
                <dt>{label}</dt>
                <dd>{displayed}</dd>
              </div>
            ))}
          </dl>
        </>
      ) : (
        <p>{empty}</p>
      )}
    </div>
  );
}
