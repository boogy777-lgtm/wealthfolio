import { Component, useLayoutEffect, useSyncExternalStore, type ReactNode } from 'react';
import { QueryClientProvider, type QueryClient } from '@tanstack/react-query';
import type { AddonEnableFunction } from '@wealthfolio/addon-sdk';
import { Button } from '@wealthfolio/ui';
import manifest from '../manifest.json';
import { preferences } from './platform';
import { Archive } from './archive';
import { Daily } from './daily';
import { variantStore } from './variants';
import { Variants } from './ui/variants';
import { Screen } from './ui';

class CalculationBoundary extends Component<{ children: ReactNode; home: () => void }, { failed: boolean }> {
  state = { failed: false };
  static getDerivedStateFromError() { return { failed: true }; }
  render() {
    if (!this.state.failed) return this.props.children;
    return <section role="alert" style={{padding: 20}}>
      <h2>Экран недоступен</h2>
      <p>Откройте раздел ещё раз. Если расчёт не запускается, проверьте поддержку WebAssembly в WebView.</p>
      <Button onClick={this.props.home}>В каталог</Button>
    </section>;
  }
}

const enable: AddonEnableFunction = async ctx => {
  const prefs = await preferences(ctx.api.storage);
  const variants = await variantStore(ctx.api.storage);
  const scroll = new Map<string, number>();
  const root = '/addons/' + manifest.id;
  const routes = manifest.contributes.routes.map(({id, path}) => ({
    id, slug: path ?? '', href: path ? root + '/' + path : root,
  }));
  function go(slug: string) {
    const route = routes.find(entry => entry.slug === slug);
    if (!route) return;
    void ctx.api.navigation.navigate(route.href).catch(() => {
      void ctx.api.toast.error('Переход не выполнен. Откройте «Аналитику» в меню Wealthfolio.');
    });
  }
  await Promise.all(routes.map(({id, slug, href}) => {
    function Page() {
      const current = useSyncExternalStore(prefs.subscribe, prefs.read);
      useLayoutEffect(() => {
        window.scrollTo(0, scroll.get(slug) ?? 0);
        const remember = () => scroll.set(slug, window.scrollY);
        window.addEventListener('scroll', remember, { passive: true });
        return () => { window.removeEventListener('scroll', remember); };
      }, []);
      return <QueryClientProvider client={ctx.api.query.getClient() as QueryClient}>
        <CalculationBoundary home={() => go('')}>
          {slug === 'm5'
            ? <Archive store={variants} getCandles={(s, d) => ctx.api.quotes.getCandles!(s, d)} home={() => go('')} />
            : slug === 'daily'
            ? <Daily getHistory={assetId => ctx.api.quotes.getHistory(assetId)} home={() => go('')} />
            : <><Screen {...current} save={prefs.save} slug={slug} go={go} />{slug === 'bt-01' && <Variants store={variants} />}</>}
        </CalculationBoundary>
      </QueryClientProvider>;
    }
    return ctx.router.add({ id, path: href, component: Page });
  }));
  ctx.onDisable(() => { scroll.clear(); return Promise.all([prefs.settled(), variants.settled()]).then(() => undefined); });
};
export default enable;
