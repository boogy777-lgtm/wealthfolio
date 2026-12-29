// Test host only. Uses the checkout's own router, add-on loader, navigation,
// permission guard, SDK bridge, Tauri adapter, CSS and isolated iframe.
import React, { useEffect } from 'react';
import { createRoot } from 'react-dom/client';
import { BrowserRouter, Routes, Route, useNavigate } from 'react-router-dom';
import { installProfileSession } from '@/features/profiles/session';
import { loadInstalledAddons } from '@/addons/addons-core';
import { getDynamicRoutes, setAddonNavigationHandler } from '@/addons/addons-runtime-context';
import { AddonIframeRoute } from '@/addons/iframe/addon-iframe-route';
import { useNavigation } from '@/pages/layouts/navigation/app-navigation';
import { MobileNavBar } from '@/pages/layouts/navigation/mobile-navbar';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import AddonSettingsPage from '@/pages/settings/addons/addon-settings';
import settings from '@/i18n/locales/en/settings.json';
import { TooltipProvider } from '@wealthfolio/ui';
import i18n from 'i18next';
import { initReactI18next } from 'react-i18next';
import common from '@/i18n/locales/en/common.json';

function IntegrationView() {
  const navigate = useNavigate();
  const navigation = useNavigation();
  useEffect(() => {
    setAddonNavigationHandler(navigate);

  }, [navigation,navigate]);
  return <>
    <div style={{height:'calc(100dvh - var(--mobile-nav-ui-height))'}}>
      <Routes>
        {getDynamicRoutes().map(({path, addonId, routeId}) =>
          <Route key={routeId} path={path} element={<AddonIframeRoute addonId={addonId} routeId={routeId} />} />)}
        <Route path="/settings/addons" element={<div className="p-3 overflow-auto h-full"><AddonSettingsPage/></div>}/>
        <Route path="*" element={<div />} />
      </Routes>
    </div>
    <MobileNavBar navigation={navigation}/>
  </>;
}

async function start() {
  installProfileSession({profileId: 'rnd-demo', scopeId:'rnd-scope'});
  await i18n.use(initReactI18next).init({lng:'en', resources:{en:{common,settings}}, defaultNS:'common', interpolation:{escapeValue:false}});
  const client = new QueryClient({defaultOptions:{queries:{refetchOnWindowFocus:false,staleTime:5*60*1000,gcTime:30*60*1000,retry:false}}});
  await loadInstalledAddons();
  createRoot(document.querySelector('#root')!).render(<QueryClientProvider client={client}><TooltipProvider>
    <BrowserRouter><IntegrationView/></BrowserRouter>
  </TooltipProvider></QueryClientProvider>);
}
start().catch(e=>{ console.error(e); window.startFailed = String(e); });
