import { usePersistentState } from "@/hooks/use-persistent-state";
import { Icons } from "@wealthfolio/ui/components/ui/icons";
import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { getAddonNavPinKey } from "./addon-navigation-pins";
import type { NavigationProps, NavLink } from "./app-navigation";

export const MOBILE_NAV_STORAGE_KEY = "wealthfolio:mobile-nav-items";
export const MOBILE_NAV_LIMIT = 4;

/** Filter only the buttons. Hidden destinations keep their routes and screen stacks. */
export function useMobileNavigation(
  navigation: NavigationProps,
  isLandscape = false,
  connectIcon?: ReactNode,
) {
  const { t } = useTranslation();
  const [saved, save] = usePersistentState<string[]>(MOBILE_NAV_STORAGE_KEY, []);
  const search = {
    title: t("common:search"),
    href: "#search",
    icon: <Icons.Search2 className="size-6" />,
  };
  const connect = { title: t("common:connect"), href: "/connect", icon: connectIcon };
  const standard = [...navigation.primary, search, ...(navigation.secondary ?? []), connect];
  const pinned = navigation.pinnedAddons ?? [];
  const addons = [...pinned, ...(navigation.addonMenuItems ?? navigation.addons ?? [])];
  const items = [...new Map([...standard, ...addons].map((item) => [item.href, item])).values()];

  // Keep the installed version's pin and extra landscape slot until a custom order is saved.
  const primaryCount = (pinned.length ? 2 : 3) + Number(isLandscape);
  const defaults = [...navigation.primary.slice(0, primaryCount), ...pinned.slice(0, 1), search];

  // Never write on load. A saved add-on can register after the first render.
  const byId = new Map(items.map((item) => [getAddonNavPinKey(item), item]));
  const custom = [...new Set(Array.isArray(saved) ? saved : [])]
    .map((id) => byId.get(id))
    .filter((item): item is NavLink => !!item)
    .slice(0, MOBILE_NAV_LIMIT);
  const visibleItems = custom.length ? custom : defaults;
  const visible = new Set(visibleItems.map((item) => item.href));
  const hidden = items.filter((item) => !visible.has(item.href));

  return {
    items,
    defaults,
    visibleItems,
    standardMenuItems: hidden.filter((item) => standard.includes(item)),
    addonItems: hidden.filter((item) => !standard.includes(item)),
    save,
  };
}
