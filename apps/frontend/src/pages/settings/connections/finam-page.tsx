import { useQueryClient } from "@tanstack/react-query";
import {
  Badge,
  Button,
  Card,
  CardContent,
  Icons,
  Switch,
  useDateFormatting,
} from "@wealthfolio/ui";
import { Input } from "@wealthfolio/ui/components/ui/input";
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { Link } from "react-router-dom";
import { finam } from "@/adapters";
import type { FinamStatus } from "@/adapters/tauri/finam";
import { useM5 } from "@/features/finam/m5-context";
import { useBalancePrivacy } from "@/hooks/use-balance-privacy";
import { QueryKeys } from "@/lib/query-keys";
import { BackendError } from "@/lib/backend-error";
import { FinamArchive } from "./finam-archive";
import { FinamM5 } from "./finam-m5";
import { SettingsHeader } from "../settings-header";

const ERROR_KEYS: Record<string, string> = {
  unauthorized: "settings:finam.error_revoked",
  provider_unavailable: "settings:finam.error_expired",
  forbidden: "settings:finam.error_rights",
  RATE_LIMITED: "settings:finam.error_rate",
  SECRET_STORE_UNAVAILABLE: "settings:finam.error_storage",
  invalid_input: "common:backendErrors.invalidInput",
  conflict: "common:backendErrors.conflict",
};

type Operation = "status" | "settings" | "read" | "liveQuote";

export function ConnectionsPage() {
  const { t } = useTranslation();
  return (
    <div className="space-y-4">
      <SettingsHeader heading={t("settings:nav.sections.connections")} />
      <Card>
        <Link to="/settings/connections/finam" className="flex items-center gap-3 p-4">
          <Icons.Globe className="size-5" />
          <span className="flex-1 font-medium">Finam</span>
          <Icons.ChevronRight className="size-5 rtl:rotate-180" />
        </Link>
      </Card>
    </div>
  );
}

export function FinamPage() {
  const { t } = useTranslation();
  const client = useQueryClient();
  const formatting = useDateFormatting();
  const { isBalanceHidden } = useBalancePrivacy();
  // Never put a broker snapshot or credential in a query or browser storage.
  const [status, setStatus] = useState<FinamStatus>();
  const [error, setError] = useState<string>();
  const [pending, setPending] = useState<Operation | null>(null);
  const [sample, setSample] = useState("");
  const request = useRef({ sequence: 0 }).current;
  const sessionRevision = useM5()?.sessionRevision;
  const observed = useRef(sessionRevision);
  const keyInput = useRef<HTMLInputElement | null>(null);
  const symbolInput = useRef<HTMLInputElement>(null);
  const attachKeyInput = useCallback((input: HTMLInputElement | null) => {
    if (!input) return;
    keyInput.current = input;
    return () => {
      input.value = "";
      keyInput.current = null;
    };
  }, []);

  const run = useCallback(
    async (action: () => Promise<FinamStatus | string>, operation: Operation = "settings") => {
      const id = ++request.sequence;
      let checkingStatus = operation === "status";
      setError(undefined);
      setSample("");
      setPending(operation);
      try {
        const result = await action();
        if (request.sequence !== id) return;
        if (typeof result === "string") {
          if (operation === "liveQuote") {
            // The quote may have renewed the session and withdrawn account access.
            checkingStatus = true;
            const current = await finam.status();
            if (request.sequence !== id) return;
            setStatus(current);
            if (!current.connected || !current.quotesEnabled || current.delaySeconds == null)
              return;
          }
          setSample(result);
        } else setStatus(result);
        if (operation === "settings")
          void client.invalidateQueries({ queryKey: [QueryKeys.MARKET_DATA_PROVIDER_SETTINGS] });
      } catch (cause) {
        if (request.sequence !== id) return;
        setStatus(undefined);
        const code = cause instanceof BackendError ? cause.errorCode : "internal_error";
        setError(ERROR_KEYS[code] ?? "settings:finam.error");
        if (!checkingStatus) {
          // A failed deletion can still have disconnected the client. Reconcile
          // local status once without replaying the action or any account read.
          void client.invalidateQueries({ queryKey: [QueryKeys.MARKET_DATA_PROVIDER_SETTINGS] });
          const current = await finam.status().catch(() => undefined);
          if (current && request.sequence === id) setStatus({ ...current, snapshot: null });
        }
      } finally {
        if (request.sequence === id) setPending(null);
      }
    },
    [client, request],
  );

  // A mobile Activity can retain state while hidden. Clear it before the
  // screen is painted again, and ignore results from the previous visit.
  useLayoutEffect(() => {
    setStatus(undefined);
    if (finam) void run(finam.status, "status");
    return () => {
      request.sequence++;
    };
  }, [run, request]);

  // An authorized automatic run can reconnect the demo session on cold open.
  useEffect(() => {
    if (observed.current === sessionRevision || pending) return;
    observed.current = sessionRevision;
    if (sessionRevision && status && !status.readOnlyMode && !status.connected)
      void run(finam.status, "status");
  }, [sessionRevision, status, pending, run]);

  const retryAt = status?.retryAt;
  const retryTime = Date.parse(retryAt ?? "");
  const waiting = retryTime > Date.now();
  useEffect(() => {
    if (!waiting) return;
    // Expire the local notice only. No timer can issue a broker request.
    let timer: ReturnType<typeof setTimeout>;
    const expire = () => {
      const remaining = retryTime - Date.now();
      if (remaining > 0) {
        timer = setTimeout(expire, Math.min(remaining, 2_147_483_647));
        return;
      }
      setStatus((current) =>
        current && current.retryAt === retryAt ? { ...current, retryAt: null } : current,
      );
    };
    expire();
    return () => clearTimeout(timer);
  }, [retryAt, retryTime, waiting]);

  if (!finam) return null;
  const live = status?.readOnlyMode === true;
  const locked = pending === "settings" || pending === "status";
  const selected =
    status?.connected &&
    status.accountEnabled &&
    status.selectionVersion &&
    status.selectedAccount &&
    status.accounts.includes(status.selectedAccount)
      ? status.selectedAccount
      : null;
  const snapshot =
    selected &&
    selected === status?.snapshot?.accountId &&
    Number.isFinite(Date.parse(status.snapshot.asOf))
      ? status.snapshot
      : null;
  const features = [
    {
      label: live ? t("settings:finam.latest") : t("settings:finam.quotes"),
      key: "quotesEnabled",
      allowed: status?.delaySeconds != null,
    },
    {
      label: t("settings:finam.stream"),
      key: "streamEnabled",
      allowed: status?.delaySeconds != null,
    },
    {
      label: t("settings:finam.snapshot"),
      key: "accountEnabled",
      allowed: !!status?.accounts.length,
    },
  ] as const;
  return (
    <div className="max-w-3xl space-y-4">
      <SettingsHeader heading="Finam" backTo="/settings/connections" />
      <Card>
        <CardContent className="space-y-4 p-4">
          {status && (
            <>
              <Badge variant="secondary">
                {live ? t("settings:finam.live") : t("settings:finam.simulator")}
              </Badge>
              <p className="text-muted-foreground text-sm">
                {live ? t("settings:finam.live_notice") : t("settings:finam.offline")}
              </p>
            </>
          )}
          {(error || waiting) && (
            <div role="alert" className="space-y-3">
              <p>{t(error ?? "settings:finam.error_rate")}</p>
              {waiting && (
                <p>
                  {t("settings:finam.retry_at", {
                    time: formatting.formatDateTime(new Date(retryTime), {
                      dateStyle: "medium",
                      timeStyle: "medium",
                    }),
                  })}
                </p>
              )}
              {!status && !pending && (
                <Button variant="outline" onClick={() => run(finam.status, "status")}>
                  {t("common:retry")}
                </Button>
              )}
            </div>
          )}
          {!status && pending && <p role="status">{t("common:loading")}</p>}
          {status && !status.connected && (
            <div className="space-y-3">
              {live && !status.hasKey && (
                <label className="block space-y-1 text-sm font-medium">
                  {t("settings:market_data_page.api_key")}
                  <Input
                    ref={attachKeyInput}
                    type="password"
                    dir="ltr"
                    autoComplete="off"
                    autoCapitalize="none"
                    spellCheck={false}
                    disabled={locked}
                  />
                </label>
              )}
              <Button
                disabled={locked || waiting}
                onClick={() => {
                  const input = keyInput.current;
                  const key = status.hasKey
                    ? undefined
                    : live
                      ? input?.value.trim()
                      : "demo-readonly";
                  if (input) input.value = "";
                  if (!status.hasKey && !key) {
                    setError("common:backendErrors.invalidInput");
                    return;
                  }
                  void run(() => finam.connect(status.hasKey, key));
                }}
              >
                {t("settings:finam.connect")}
              </Button>
            </div>
          )}
          {status?.connected && (
            <>
              {status.delaySeconds != null && (
                <p className="text-sm">
                  {t("settings:finam.delay", { seconds: status.delaySeconds })}
                </p>
              )}
              {features.map(({ label, key, allowed }) =>
                live && key === "streamEnabled" ? null : (
                  <label key={key} className="flex min-h-11 items-center justify-between gap-3">
                    {label}
                    <Switch
                      aria-label={label}
                      checked={allowed && status[key]}
                      disabled={locked || !allowed}
                      onCheckedChange={(on) => {
                        const next = { ...status, [key]: on };
                        void run(() =>
                          finam.permissions(
                            status.delaySeconds != null && next.quotesEnabled,
                            !live && status.delaySeconds != null && next.streamEnabled,
                            !!status.accounts.length && next.accountEnabled,
                          ),
                        );
                      }}
                    />
                  </label>
                ),
              )}
              <div className="flex flex-wrap items-end gap-2">
                {status.quotesEnabled && status.delaySeconds != null && (
                  <>
                    {live && (
                      <label className="min-w-0 flex-1 basis-44 space-y-1 text-sm font-medium">
                        {t("common:symbol")}
                        <Input
                          ref={symbolInput}
                          dir="ltr"
                          placeholder="SBER@MISX"
                          autoComplete="off"
                          autoCapitalize="characters"
                          spellCheck={false}
                          disabled={!!pending}
                          onChange={() => setSample("")}
                        />
                      </label>
                    )}
                    <Button
                      variant="outline"
                      disabled={!!pending || waiting}
                      onClick={() => {
                        const symbol = symbolInput.current?.value.trim();
                        if (live && (!symbol || !/^[A-Z0-9][A-Z0-9._-]{0,31}@MISX$/.test(symbol))) {
                          setError("settings:finam.symbol_error");
                          return;
                        }
                        void run(
                          async () => {
                            const q = await finam.quote(live ? symbol : undefined);
                            return q.symbol + " · " + q.last;
                          },
                          live ? "liveQuote" : "read",
                        );
                      }}
                    >
                      {t("settings:finam.test_quote")}
                    </Button>
                  </>
                )}
                {!live && status.streamEnabled && status.delaySeconds != null && (
                  <Button
                    variant="outline"
                    disabled={!!pending || waiting}
                    onClick={() =>
                      run(async () => {
                        const s = await finam.stream();
                        return "QUOTES " + s.last + " · BARS " + s.close;
                      }, "read")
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
      {status && !live && (
        <FinamM5
          allowed={status.connected && status.quotesEnabled && status.delaySeconds != null}
          locked={!!pending || waiting}
        />
      )}
      {status && (
        <FinamArchive
          key={status.readOnlyMode ? "live" : "demo"}
          live={live}
          canImport={
            status.connected &&
            status.quotesEnabled &&
            status.delaySeconds != null &&
            !pending &&
            !waiting
          }
          importM5={async (symbol, day) => {
            const id = ++request.sequence;
            setPending("read");
            setSample("");
            try {
              return await finam.importM5(symbol, day);
            } finally {
              // Renewal can revoke account access even on a successful download.
              // Never revive an old visit or supersede a later disconnect.
              if (id === request.sequence) await run(finam.status, "status");
            }
          }}
        />
      )}
      {status?.connected && status.accountEnabled && status.accounts.length > 0 && (
        <Card>
          <CardContent className="space-y-4 p-4">
            <h2 className="font-semibold">{t("common:account")}</h2>
            <div className="flex flex-wrap gap-2">
              {status.accounts.map((id, index) => (
                <Button
                  key={id}
                  disabled={locked}
                  aria-pressed={selected === id}
                  variant={selected === id ? "default" : "outline"}
                  onClick={() => run(() => finam.select(id))}
                >
                  <bdi>
                    {t("common:account")} {index + 1}
                    {live && !isBalanceHidden && id.length > 4 && (
                      <bdi dir="ltr"> · ••••{id.slice(-4)}</bdi>
                    )}
                  </bdi>
                </Button>
              ))}
            </div>
            <Button
              disabled={!!pending || waiting || !selected}
              onClick={() => {
                if (!selected) return;
                void run(async () => {
                  const result = await finam.refresh(selected, status.selectionVersion);
                  if (
                    result.selectedAccount !== selected ||
                    result.selectionVersion !== status.selectionVersion
                  ) {
                    throw new BackendError("conflict");
                  }
                  return result;
                }, "read");
              }}
            >
              {t("settings:finam.refresh")}
            </Button>
            {snapshot && !pending && (
              <div className="space-y-2 border-t pt-3 text-sm tabular-nums" aria-live="polite">
                {isBalanceHidden ? (
                  <p>••••</p>
                ) : (
                  <>
                    <time className="text-muted-foreground" dateTime={snapshot.asOf}>
                      {formatting.formatDateTime(new Date(snapshot.asOf), {
                        dateStyle: "medium",
                        timeStyle: "medium",
                      })}
                    </time>
                    {live && (
                      <p className="text-muted-foreground text-xs">
                        {t("settings:finam.positions_notice")}
                      </p>
                    )}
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
