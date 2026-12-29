import { useQueryClient } from "@tanstack/react-query";
import { Badge, Button, Card, CardContent, Icons, Switch } from "@wealthfolio/ui";
import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { Link } from "react-router-dom";
import { finam } from "@/adapters";
import type { FinamStatus } from "@/adapters/tauri/finam";
import { useBalancePrivacy } from "@/hooks/use-balance-privacy";
import { QueryKeys } from "@/lib/query-keys";
import { BackendError } from "@/lib/backend-error";
import { SettingsHeader } from "../settings-header";

export function ConnectionsPage() {
  const { t } = useTranslation();
  return (
    <div className="space-y-4">
      <SettingsHeader heading={t("settings:nav.sections.connections")} />
      <Card>
        <Link to="/settings/connections/finam" className="flex items-center gap-3 p-4">
          <Icons.Globe className="size-5" />
          <span className="flex-1 font-medium">{t("settings:finam.simulator")}</span>
          <Icons.ChevronRight className="size-5 rtl:rotate-180" />
        </Link>
      </Card>
    </div>
  );
}

export function FinamPage() {
  const { t } = useTranslation();
  const client = useQueryClient();
  const { isBalanceHidden } = useBalancePrivacy();
  // Never put a broker snapshot in a persisted query or browser storage.
  const [status, setStatus] = useState<FinamStatus>();
  const [error, setError] = useState<string>();
  const [pending, setPending] = useState<"settings" | "read" | null>(null);
  const [sample, setSample] = useState("");
  const request = useRef({ sequence: 0 }).current;

  const run = useCallback(
    async (action: () => Promise<FinamStatus | string>, read = false) => {
      const id = ++request.sequence;
      setError(undefined);
      setSample("");
      setPending(read ? "read" : "settings");
      try {
        const result = await action();
        if (request.sequence !== id) return;
        if (typeof result === "string") setSample(result);
        else {
          setStatus(result);
          if (!read)
            void client.invalidateQueries({ queryKey: [QueryKeys.MARKET_DATA_PROVIDER_SETTINGS] });
        }
      } catch (cause) {
        if (request.sequence !== id) return;
        setStatus(undefined);
        const code = cause instanceof BackendError ? cause.errorCode : "internal_error";
        const keys: Record<string, string> = {
          unauthorized: "settings:finam.error_revoked",
          provider_unavailable: "settings:finam.error_expired",
          forbidden: "settings:finam.error_rights",
          RATE_LIMITED: "settings:finam.error_rate",
          SECRET_STORE_UNAVAILABLE: "settings:finam.error_storage",
        };
        setError(keys[code] ?? "settings:finam.error");
      } finally {
        if (request.sequence === id) setPending(null);
      }
    },
    [client, request],
  );

  useEffect(() => {
    setStatus(undefined);
    if (finam) void run(finam.status, true);
    return () => {
      request.sequence++;
    };
  }, [run, request]);

  if (!finam) return null;
  const locked = pending === "settings";
  const snapshot =
    status?.accountEnabled && status.selectedAccount === status.snapshot?.accountId
      ? status.snapshot
      : null;
  const features = [
    {
      label: t("settings:finam.quotes"),
      checked: status?.quotesEnabled,
      allowed: status?.delaySeconds != null,
    },
    {
      label: t("settings:finam.stream"),
      checked: status?.streamEnabled,
      allowed: status?.delaySeconds != null,
    },
    {
      label: t("settings:finam.snapshot"),
      checked: status?.accountEnabled,
      allowed: !!status?.accounts.length,
    },
  ];
  return (
    <div className="max-w-3xl space-y-4">
      <SettingsHeader heading="Finam" backTo="/settings/connections" />
      <Card>
        <CardContent className="space-y-4 p-4">
          <Badge variant="secondary">{t("settings:finam.simulator")}</Badge>
          <p className="text-muted-foreground text-sm">{t("settings:finam.offline")}</p>
          {error && (
            <div role="alert" className="space-y-3">
              <p>{t(error)}</p>
              <Button variant="outline" onClick={() => run(finam.status, true)}>
                {t("common:retry")}
              </Button>
            </div>
          )}
          {!status && pending && <p role="status">{t("common:loading")}</p>}
          {status && !status.connected && (
            <Button disabled={locked} onClick={() => run(() => finam.connect(status.hasKey))}>
              {t("common:connect")} Finam
            </Button>
          )}
          {status?.connected && (
            <>
              <p className="text-sm">
                {t("settings:finam.delay", { seconds: status.delaySeconds ?? "—" })}
              </p>
              {features.map(({ label, checked, allowed }, index) => (
                <label key={label} className="flex min-h-11 items-center justify-between gap-3">
                  {label}
                  <Switch
                    aria-label={label}
                    checked={!!checked}
                    disabled={locked || !allowed}
                    onCheckedChange={(on) => {
                      const { quotesEnabled, streamEnabled, accountEnabled } = status;
                      void run(() =>
                        finam.permissions(
                          index === 0 ? on : quotesEnabled,
                          index === 1 ? on : streamEnabled,
                          index === 2 ? on : accountEnabled,
                        ),
                      );
                    }}
                  />
                </label>
              ))}
              <div className="flex flex-wrap gap-2">
                {status.quotesEnabled && (
                  <Button
                    variant="outline"
                    disabled={!!pending}
                    onClick={() =>
                      run(async () => {
                        const q = await finam.quote();
                        return q.symbol + " · " + q.last;
                      }, true)
                    }
                  >
                    {t("settings:finam.test_quote")}
                  </Button>
                )}
                {status.streamEnabled && (
                  <Button
                    variant="outline"
                    disabled={!!pending}
                    onClick={() =>
                      run(async () => {
                        const s = await finam.stream();
                        return "QUOTES " + s.last + " · BARS " + s.close;
                      }, true)
                    }
                  >
                    {t("settings:finam.test_stream")}
                  </Button>
                )}
              </div>
              {sample && (
                <p role="status" dir="ltr" className="text-sm tabular-nums">
                  {sample}
                </p>
              )}
            </>
          )}
        </CardContent>
      </Card>
      {status?.connected && status.accountEnabled && (
        <Card>
          <CardContent className="space-y-4 p-4">
            <h2 className="font-semibold">{t("common:account")}</h2>
            <div className="flex flex-wrap gap-2">
              {status.accounts.map((id, index) => (
                <Button
                  key={id}
                  disabled={locked}
                  aria-pressed={status.selectedAccount === id}
                  variant={status.selectedAccount === id ? "default" : "outline"}
                  onClick={() => run(() => finam.select(id))}
                >
                  <bdi>
                    {t("common:account")} {index + 1}
                  </bdi>
                </Button>
              ))}
            </div>
            <Button
              disabled={!!pending || !status.selectedAccount}
              onClick={() => {
                const account = status.selectedAccount;
                if (account) void run(() => finam.refresh(account), true);
              }}
            >
              {t("settings:finam.refresh")}
            </Button>
            {snapshot && !locked && (
              <div className="space-y-2 border-t pt-3 text-sm tabular-nums" aria-live="polite">
                <time className="text-muted-foreground" dateTime={snapshot.asOf}>
                  {snapshot.asOf}
                </time>
                {isBalanceHidden ? (
                  <p>••••</p>
                ) : (
                  <>
                    {snapshot.positions.map((p) => (
                      <p key={p.symbol}>
                        <bdi>
                          {p.symbol} × {p.quantity}
                        </bdi>
                      </p>
                    ))}
                    {snapshot.balances.map((b) => (
                      <p key={b.currency}>
                        <bdi>
                          {b.amount} {b.currency}
                        </bdi>
                      </p>
                    ))}
                  </>
                )}
              </div>
            )}
          </CardContent>
        </Card>
      )}
      <div className="flex flex-wrap gap-2">
        {status?.connected && (
          <Button variant="outline" disabled={locked} onClick={() => run(finam.disconnect)}>
            {t("settings:finam.disconnect")}
          </Button>
        )}
        {status?.hasKey && (
          <Button
            variant="ghost"
            className="text-destructive"
            disabled={locked}
            onClick={() => run(finam.remove)}
          >
            {t("settings:finam.remove")}
          </Button>
        )}
      </div>
      <Link
        to="/settings/market-data"
        className="inline-flex min-h-11 items-center gap-1 text-sm underline"
      >
        {t("settings:nav.items.market_data")}
        <Icons.ChevronRight className="size-4 rtl:rotate-180" />
      </Link>
    </div>
  );
}
