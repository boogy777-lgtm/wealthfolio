import { useEffect, useState, type ReactNode } from "react";
import { finam } from "@/adapters";
import type { M5Status } from "@/adapters/tauri/finam";
import { hasProfileSession, matchesProfileScope, profileScope } from "@/features/profiles/session";
import { M5Context, type Action, type M5View } from "./m5-context";

// Mount once per admitted database. No account reads, timers or add-on runtime
// dependencies. Native code owns consent, the archive and the calculation.
export function M5Provider({ children }: { children: ReactNode }) {
  const [view, setView] = useState<M5View | null>(null);
  useEffect(() => {
    if (!finam || !hasProfileSession()) return;
    const scope = profileScope();
    let closed = false;
    let status: M5Status | null = null;
    let action: Action | undefined;
    let operation = 0;
    let read = 0;
    let sessionRevision = 0;
    let checkConnection = false;
    let failed = false;
    let wakePending = false;
    let suspended = false;
    let foreground = false;
    const active = () => !closed && matchesProfileScope(scope);
    const visible = () => !suspended && document.visibilityState === "visible";
    const refreshing = () => action === "automatic" || action === "manual";
    const publish = () => {
      if (!active()) return;
      // Automatic admission can restore a session even if calculation
      // subsequently fails or is stopped. Reconcile once after it settles.
      if (checkConnection && !action) {
        checkConnection = false;
        sessionRevision++;
      }
      setView({
        status: status && { ...status, running: status.running || refreshing() },
        busy: action !== undefined && !refreshing(),
        failed,
        sessionRevision,
        run,
        reload,
      });
    };

    // Coalesce wakeups even if a native invalidation overtakes the local read.
    async function reconcile(wake = false) {
      if (!active()) return;
      wakePending ||= wake && !refreshing();
      if (action && !refreshing()) return;
      const id = ++read;
      try {
        const next = await finam.m5Status();
        if (!active() || id !== read) return;
        if (
          refreshing() &&
          (!next?.available || next.symbol !== status?.symbol || (status?.enabled && !next.enabled))
        ) {
          ++operation;
          action = undefined;
        }
        if (!status || !next?.available || status.symbol !== next.symbol) failed = false;
        status = next;
        const launch = wakePending && next?.enabled && next.available && !next.running;
        wakePending = false;
        publish();
        if (launch && visible() && navigator.onLine) void run("automatic");
      } catch {
        if (id !== read) return;
        wakePending = false;
        status = null;
        failed = true;
        publish();
      }
    }

    async function run(next: Action) {
      if (!active() || (next !== "stop" && !visible())) return;
      const id = ++operation;
      ++read;
      action = next;
      checkConnection ||= next === "automatic";
      failed = false;
      wakePending = false;
      publish();
      try {
        let result: M5Status | null;
        if (next === "stop") {
          await finam.m5Stop();
          if (!active() || operation !== id) return;
          result = await finam.m5Status();
        } else if (typeof next === "object") {
          result = await finam.m5Configure(next);
        } else {
          result = await finam.m5Refresh(next === "automatic");
        }
        if (!active() || operation !== id) return;
        ++read;
        action = undefined;
        status = result;
        failed = false;
        publish();
        if (wakePending || (typeof next === "object" && next.enabled)) void reconcile(true);
      } catch {
        if (!active() || operation !== id) return;
        if (refreshing() && status) {
          const snapshot = status.snapshot && { ...status.snapshot, fresh: false };
          status = { ...status, running: false, snapshot };
        }
        action = undefined;
        failed = true;
        publish();
      }
    }

    const reload = () => void reconcile();
    // A native resume and a WebView visibility event describe one transition.
    const wake = () => {
      if (foreground || !visible()) return;
      foreground = navigator.onLine;
      void reconcile(true);
    };
    const inputsChanged = () => {
      // The native service has already cancelled the superseded calculation.
      if (refreshing()) {
        ++operation;
        action = undefined;
      }
      void reconcile(true);
    };
    const suspend = () => {
      foreground = false;
      wakePending = false;
      if (refreshing() || (!action && status?.running)) void run("stop");
      else publish();
    };
    const visibility = () => (visible() ? wake() : suspend());
    const lock = () => {
      closed = true;
      status = null;
      setView(null);
    };
    window.addEventListener("wealthfolio:profile-locked", lock);
    window.addEventListener("online", wake);
    window.addEventListener("offline", suspend);
    document.addEventListener("visibilitychange", visibility);
    const subscriptions = [
      finam.onM5Change(reload),
      finam.onM5Inputs(inputsChanged),
      finam.onSuspend(() => {
        suspended = true;
        suspend();
      }),
      finam.onResume(() => {
        suspended = false;
        wake();
      }),
    ];
    void Promise.allSettled(subscriptions).then(wake);
    return () => {
      if (active() && (refreshing() || status?.running)) void finam.m5Stop().catch(() => undefined);
      lock();
      for (const subscription of subscriptions) {
        void subscription.then((unsubscribe) => unsubscribe()).catch(() => undefined);
      }
      window.removeEventListener("wealthfolio:profile-locked", lock);
      window.removeEventListener("online", wake);
      window.removeEventListener("offline", suspend);
      document.removeEventListener("visibilitychange", visibility);
    };
  }, []);
  return <M5Context.Provider value={view}>{children}</M5Context.Provider>;
}
