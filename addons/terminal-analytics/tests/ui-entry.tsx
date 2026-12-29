import React from 'react';
import { createRoot } from 'react-dom/client';
import { variantStore } from '../src/variants';
import { Variants } from '../src/ui/variants';
const originalTimeout = window.setTimeout.bind(window);
window.setTimeout = ((fn: TimerHandler, delay?: number, ...args: unknown[]) => originalTimeout(fn, delay === 0 ? 500 : delay, ...args)) as typeof window.setTimeout;
const storage = { get: async (k:string) => localStorage.getItem(k), set: async (k:string,v:string) => { localStorage.setItem(k,v) } };
variantStore(storage as never).then(store => createRoot(document.getElementById('root')!).render(<Variants store={store} />));
