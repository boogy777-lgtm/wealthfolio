import { wasm } from '../kernel/generated.ts';
import type { StorageAPI } from '@wealthfolio/addon-sdk';

export type Method = 'EMA' | 'SMA';
export interface Stage { id: string; method: Method; period: number; input: string }
export interface Variant { id: 'A' | 'B'; revision: number; stages: Stage[] }
export interface Configuration { schema: 1; variants: Variant[] }
export interface Output { value: number | null; cross: -1 | 0 | 1 }

const defaults = (): Configuration => ({ schema: 1, variants: [
  { id: 'A', revision: 1, stages: [{ id: 'first', method: 'EMA', period: 3, input: 'close' }] },
  { id: 'B', revision: 1, stages: [{ id: 'first', method: 'SMA', period: 3, input: 'close' }] },
] });
const fail = (field: string): never => { throw new Error(`Некорректное поле: ${field}`); };
const object = (v: unknown): v is Record<string, unknown> => !!v && typeof v === 'object' && !Array.isArray(v);
export function validateVariant(raw: unknown): Variant {
  if (!object(raw)) return fail('вариант');
  if (raw.id !== 'A' && raw.id !== 'B') return fail('id');
  if (!Number.isSafeInteger(raw.revision) || (raw.revision as number) < 1) return fail('revision');
  if (!Array.isArray(raw.stages) || raw.stages.length < 1 || raw.stages.length > 16) return fail('stages');
  const stages: Stage[] = Array.from(raw.stages, (s: unknown, i: number) => {
    if (!object(s)) return fail(`stages[${i}]`);
    if (typeof s.id !== 'string' || !/^[a-z][a-z0-9_-]{0,31}$/.test(s.id) || s.id === 'close') return fail(`stages[${i}].id`);
    if (s.method !== 'EMA' && s.method !== 'SMA') return fail(`stages[${i}].method`);
    if (!Number.isInteger(s.period) || (s.period as number) < 1 || (s.period as number) > 65536) return fail(`stages[${i}].period`);
    if (typeof s.input !== 'string') return fail(`stages[${i}].input`);
    return { id: s.id, method: s.method, period: s.period as number, input: s.input };
  });
  const seen = new Set<string>();
  for (const [i, s] of stages.entries()) {
    if (seen.has(s.id)) fail(`stages[${i}].id`);
    seen.add(s.id);
  }
  const byId = new Map(stages.map(s => [s.id, s]));
  const visiting = new Set<string>(); const done = new Set<string>();
  const visit = (s: Stage) => {
    if (visiting.has(s.id)) fail(`stages.${s.id}.input (цикл)`);
    if (done.has(s.id)) return;
    visiting.add(s.id);
    if (s.input !== 'close') {
      const dep = byId.get(s.input);
      if (!dep) return fail(`stages.${s.id}.input`);
      visit(dep);
    }
    visiting.delete(s.id); done.add(s.id);
  };
  stages.forEach(visit);
  return { id: raw.id, revision: raw.revision as number, stages };
}
function validateConfig(raw: unknown): Configuration {
  if (!object(raw) || raw.schema !== 1 || !Array.isArray(raw.variants) || raw.variants.length !== 2) return fail('schema');
  const variants = raw.variants.map(validateVariant);
  if (new Set(variants.map(v => v.id)).size !== 2) return fail('variants.id');
  return { schema: 1, variants };
}
interface Kernel { begin_series(n: number): number; push_close(v: number): number; ema(): number; sma(): number }
function kernel(): Kernel {
  const bytes = Uint8Array.from(atob(wasm), c => c.charCodeAt(0));
  return new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports as unknown as Kernel;
}
// Each run owns a Wasm instance; yielding cannot interleave another run's series.
export async function calculate(raw: unknown, closes: readonly number[], signal?: AbortSignal): Promise<Record<string, Output[]>> {
  const variant = validateVariant(raw);
  if (!Array.isArray(closes) || closes.length > 20000) return fail('closes');
  for (let i = 0; i < closes.length; i++) if (!(i in closes) || !Number.isFinite(closes[i])) fail(`closes[${i}]`);
  const check = () => { if (signal?.aborted) throw new DOMException('Расчёт отменён', 'AbortError'); };
  check();
  const api = kernel(); const outputs: Record<string, Output[]> = {};
  const byId = new Map(variant.stages.map(s => [s.id, s]));
  const ordered: Stage[] = []; const done = new Set<string>();
  const visit = (s: Stage) => { if (done.has(s.id)) return; if (s.input !== 'close') visit(byId.get(s.input)!); done.add(s.id); ordered.push(s); };
  variant.stages.forEach(visit);
  for (const stage of ordered) {
    check(); api.begin_series(stage.period);
    const inputs = stage.input === 'close' ? closes : outputs[stage.input]!.map(row => row.value);
    let started = false;
    const rows: Output[] = [];
    for (let i = 0; i < inputs.length; i++) {
      if (i % 256 === 0) { await new Promise<void>(resolve => setTimeout(resolve, 0)); check(); }
      const value = inputs[i];
      if (value === null) { if (started) fail(`stages.${stage.id}.input (пропуск)`); rows.push({ value: null, cross: 0 }); continue; }
      if (typeof value !== 'number' || !Number.isFinite(value)) fail(`stages.${stage.id}.input`);
      started = true;
      const status = api.push_close(value);
      if (status === 2) rows.push({ value: null, cross: 0 });
      else if (status === -1 || status === 0 || status === 1) rows.push({ value: stage.method === 'EMA' ? api.ema() : api.sma(), cross: stage.method === 'EMA' ? status : 0 });
      else fail(`stages.${stage.id}.input`);
    }
    outputs[stage.id] = rows;
  }
  check(); return outputs;
}

const key = 'calculation.v1';
export async function variantStore(storage: StorageAPI) {
  let snapshot: { config: Configuration; error?: string } = { config: defaults() };
  let writable = false;
  try { const raw = await storage.get(key); if (raw != null) snapshot = { config: validateConfig(JSON.parse(raw)) }; writable = true; }
  catch { snapshot = { ...snapshot, error: 'Настройки расчёта недоступны или повреждены; исходные данные сохранены. Изменения действуют только до закрытия.' }; }
  const listeners = new Set<() => void>(); const notify = () => listeners.forEach(fn => fn());
  let pending = Promise.resolve();
  return {
    subscribe(fn: () => void) { listeners.add(fn); return () => { listeners.delete(fn); }; },
    read: () => snapshot,
    save(raw: unknown) {
      const candidate = validateVariant(raw);
      const previous = snapshot.config.variants.find(v => v.id === candidate.id)!;
      const same = JSON.stringify(previous.stages) === JSON.stringify(candidate.stages);
      if (same && !snapshot.error) return;
      const variant = { ...candidate, revision: previous.revision + (same ? 0 : 1) };
      if (!Number.isSafeInteger(variant.revision)) fail('revision');
      const config: Configuration = { schema: 1, variants: snapshot.config.variants.map(v => v.id === variant.id ? variant : v) };
      snapshot = { ...snapshot, config }; notify();
      if (!writable) return;
      pending = pending.then(() => storage.set(key, JSON.stringify(config))).then(
        () => { if (snapshot.error) { snapshot = { config: snapshot.config }; notify(); } },
        () => { snapshot = { ...snapshot, error: 'Не удалось сохранить варианты. Повторите изменение.' }; notify(); },
      );
    },
    settled: () => pending,
  };
}
