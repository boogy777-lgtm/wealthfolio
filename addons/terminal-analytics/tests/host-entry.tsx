// Test host only. Uses the checkout's own router, add-on loader, navigation,
// permission guard, SDK bridge, Tauri adapter, CSS and isolated iframe.
import React, { useEffect } from 'react';
import { createRoot } from 'react-dom/client';
import { BrowserRouter, Routes, Route, useNavigate } from 'react-router-dom';
import { installProfileSession } from '@/features/profiles/session';
import { loadInstalledAddons } from '@/addons/addons-core';
import { getDynamicRoutes, getDynamicNavItems, setAddonNavigationHandler } from '@/addons/addons-runtime-context';
import { AddonIframeRoute } from '@/addons/iframe/addon-iframe-route';
import { useNavigation } from '@/pages/layouts/navigation/app-navigation';
import { MobileNavBar } from '@/pages/layouts/navigation/mobile-navbar';
import { validateManifest, isCompatibleVersion } from '@wealthfolio/addon-sdk';
import i18n from 'i18next';
import { initReactI18next } from 'react-i18next';
import common from '@/i18n/locales/en/common.json';

function IntegrationView() {
  const navigate = useNavigate();
  const navigation = useNavigation();
  useEffect(() => {
    setAddonNavigationHandler(navigate);
    window.testPin = (pin) => navigation.setAddonPinned(navigation.addons[0], pin);
  }, [navigation,navigate]);
  return <>
    <div style={{height:'calc(100dvh - var(--mobile-nav-ui-height))'}}>
      <Routes>
        {getDynamicRoutes().map(({path, addonId, routeId}) =>
          <Route key={routeId} path={path} element={<AddonIframeRoute addonId={addonId} routeId={routeId} />} />)}
        <Route path="*" element={<div />} />
      </Routes>
    </div>
    <MobileNavBar navigation={navigation}/>
  </>;
}

async function start() {
  installProfileSession({profileId: 'rnd-demo', scopeId:'rnd-scope'});
  await i18n.use(initReactI18next).init({lng:'en', resources:{en:{common}}, defaultNS:'common', interpolation:{escapeValue:false}});
  const m = window.testAddon.metadata;
  window.checked = { ...validateManifest(m), compatible: isCompatibleVersion(m.sdkVersion) };
  await loadInstalledAddons();
  window.routes = getDynamicRoutes();
  window.links = getDynamicNavItems();
  createRoot(document.querySelector('#root')!).render(<BrowserRouter><IntegrationView/></BrowserRouter>);
}
start().catch(e=>{ console.error(e); window.startFailed = String(e); });
