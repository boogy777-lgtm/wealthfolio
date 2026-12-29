import type { StorageAPI } from '@wealthfolio/addon-sdk';

export interface ScreenProps {
  slug: string;
  go: (slug: string) => void;
  settings: Record<string, string>;
  save: (patch: Record<string, string>) => void;
  error?: string;
}

const allowed: Record<string, string[]> = {
  eventFilter: ['all', 'up', 'down'], event: ['3', '4'],
  sector: ['all', 'bank', 'energy'], asset: ['ALFA', 'BETA', 'GAMM', 'DELT'],
  sma: ['on', 'off'], strike: ['90', '100', '110'], kind: ['call', 'put'],
  qty: ['1', '2', '3', '4', '5'], start: ['catalog', 'bt-09', 'bt-01', 'bt-08', 'bt-05'],
};
function clean(input: unknown): ScreenProps['settings'] {
  if (!input || typeof input !== 'object' || Array.isArray(input)) throw new Error('settings');
  return Object.fromEntries(Object.entries(input).filter(([k, v]) =>
    Object.hasOwn(allowed, k) && typeof v === 'string' && allowed[k].includes(v)));
}

const key = 'display.v1';
export async function preferences(storage: StorageAPI) {
  let snapshot: Pick<ScreenProps, 'settings' | 'error'> = { settings: {} };
  let readable = false;
  try {
    const raw = await storage.get(key);
    if (raw != null) snapshot = { settings: clean(JSON.parse(raw)) };
    readable = true;
  } catch {
    snapshot = { settings: {}, error: 'Настройки недоступны. Выбор действует до закрытия расширения.' };
  }
  const listeners = new Set<() => void>();
  const notify = () => listeners.forEach(listener => listener());
  let pending = Promise.resolve();
  return {
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => { listeners.delete(listener); };
    },
    read: () => snapshot,
    save(patch: Record<string, string>) {
      const settings = { ...snapshot.settings, ...clean(patch) };
      snapshot = { ...snapshot, settings };
      notify();
      if (!readable) return;
      // Preserve the last intent when the host confirms earlier selections slowly.
      pending = pending.then(() => storage.set(key, JSON.stringify(settings))).then(
        () => { if (snapshot.error) { snapshot = { settings: snapshot.settings }; notify(); } },
        () => { snapshot = { ...snapshot, error: 'Не удалось сохранить выбор. Повторите изменение.' }; notify(); },
      );
    },
    settled: () => pending,
  };
}
