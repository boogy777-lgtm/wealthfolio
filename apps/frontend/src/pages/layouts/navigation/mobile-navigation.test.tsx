import { MobileNavigationSettings } from "@/pages/settings/appearance/mobile-navigation-settings";
import { act, fireEvent, render, renderHook, screen, within } from "@testing-library/react";
import { MemoryRouter, useLocation } from "react-router-dom";
import { beforeEach, expect, it, vi } from "vitest";
import { useNavigation, type NavLink } from "./app-navigation";
import { MobileNavBar } from "./mobile-navbar";
import { MOBILE_NAV_STORAGE_KEY, useMobileNavigation } from "./mobile-navigation";

vi.mock("@/addons/addons-runtime-context", () => ({
  getDynamicNavItems: () => [],
  subscribeToNavigationUpdates: () => () => undefined,
}));
vi.mock("@/features/profiles/session", () => ({
  selectedProfileId: () => "demo",
  usesLegacyPreferences: () => false,
}));
vi.mock("@/features/profiles/profile-context", () => ({ useProfile: () => null }));
vi.mock("@/features/profiles/mobile-profile-menu", () => ({ MobileProfileMenu: () => null }));
vi.mock("@/features/wealthfolio-connect/hooks", () => ({
  useAggregatedSyncStatus: () => ({ status: "not_connected" }),
}));
vi.mock("@/hooks/use-platform", () => ({ usePlatform: () => ({ isAndroid: true }) }));
vi.mock("@/hooks/use-haptic-feedback", () => ({
  useHapticFeedback: () => ({ triggerHaptic: vi.fn() }),
}));

const key = `profile:demo:${MOBILE_NAV_STORAGE_KEY}`;
const analytics = { id: "demo:home", href: "/addons/demo", title: "Analytics" };
const defaults = ["Dashboard", "Insights", "Holdings", "Search"];
const titles = (items: NavLink[]) => items.map((item) => item.title);
const checkbox = (name: string) => screen.getByLabelText(name, { selector: '[role="checkbox"]' });
const press = (name: string) => fireEvent.click(screen.getByRole("button", { name }));
const bar = () =>
  within(screen.getByRole("navigation"))
    .getAllByRole("link")
    .map((link) => link.getAttribute("aria-label"));

function Phone() {
  const navigation = useNavigation();
  const { pathname, hash } = useLocation();
  return (
    <>
      {pathname === "/settings/navigation" && <MobileNavigationSettings />}
      <output>{pathname + hash}</output>
      <MobileNavBar navigation={navigation} />
    </>
  );
}

function openEditor() {
  return render(
    <MemoryRouter initialEntries={["/settings/navigation"]}>
      <Phone />
    </MemoryRouter>,
  );
}

beforeEach(() => localStorage.clear());

it("rejects a fifth check and saves the tap order only on confirmation, including after reload", () => {
  const view = openEditor();
  expect(bar()).toEqual(defaults);
  fireEvent.click(screen.getByText("Goals"));
  expect(screen.getByRole("alert")).toBeVisible();
  expect(checkbox("Goals")).not.toBeChecked();
  for (const name of defaults) {
    expect(checkbox(name)).toBeChecked();
    fireEvent.click(checkbox(name));
  }
  expect(screen.queryByRole("alert")).toBeNull();
  const order = ["Goals", "Activities", "Holdings", "Dashboard"];
  for (const name of order) fireEvent.click(checkbox(name));
  expect(bar()).toEqual(defaults);
  expect(localStorage.getItem(key)).toBeNull();
  press("Save");
  expect(screen.getByText("/settings")).toBeVisible();
  expect(bar()).toEqual(order);
  expect(localStorage.getItem(key)).toBe(
    JSON.stringify(["/goals", "/activities", "/holdings", "/dashboard"]),
  );
  expect(localStorage.getItem(MOBILE_NAV_STORAGE_KEY)).toBeNull();
  view.unmount();
  openEditor();
  expect(bar()).toEqual(order);
  expect(checkbox("Search")).not.toBeChecked();
}, 15_000);

it("keeps a custom bar on cancel or screen back and restores the default only on reset and save", () => {
  localStorage.setItem(key, JSON.stringify(["/goals"]));
  for (const action of ["Cancel", "Back", "Save"]) {
    const view = openEditor();
    press("Reset");
    for (const name of defaults) expect(checkbox(name)).toBeChecked();
    expect(bar()).toEqual(["Goals"]);
    press(action);
    expect(bar()).toEqual(action === "Save" ? defaults : ["Goals"]);
    view.unmount();
  }
  expect(localStorage.getItem(key)).toBe("[]");
});

it("opens the launcher exactly once from More without navigating to a hash", async () => {
  localStorage.setItem(key, JSON.stringify(["/goals"]));
  openEditor();
  press("More options");
  const more = within(await screen.findByRole("dialog"));
  const links = more.getAllByRole("link").map((link) => link.getAttribute("href"));
  expect(links).toHaveLength(new Set(links).size);
  expect(links).not.toContain("/goals");
  expect(links).toContain("/holdings");
  const launch = vi.fn();
  document.addEventListener("keydown", launch);
  fireEvent.click(more.getByRole("link", { name: "Search" }));
  document.removeEventListener("keydown", launch);
  expect(launch).toHaveBeenCalledExactlyOnceWith(
    expect.objectContaining({ key: "k", ctrlKey: true }),
  );
  expect(screen.getByText("/settings/navigation")).toBeInTheDocument();
});

it("preserves pins and the extra landscape slot by default, then respects explicit choices", () => {
  const { result, rerender } = renderHook(
    ({ pinned, landscape }) => {
      const navigation = useNavigation();
      return useMobileNavigation(
        {
          ...navigation,
          pinnedAddons: pinned ? [analytics] : [],
          addonMenuItems: pinned ? [] : [analytics],
        },
        landscape,
      );
    },
    { initialProps: { pinned: true, landscape: false } },
  );
  expect(titles(result.current.visibleItems)).toEqual([
    "Dashboard",
    "Insights",
    "Analytics",
    "Search",
  ]);
  expect(titles(result.current.standardMenuItems)).toContain("Holdings");
  rerender({ pinned: true, landscape: true });
  expect(titles(result.current.visibleItems)).toEqual([
    "Dashboard",
    "Insights",
    "Holdings",
    "Analytics",
    "Search",
  ]);
  rerender({ pinned: false, landscape: false });
  expect(titles(result.current.visibleItems)).toEqual(defaults);
  expect(result.current.addonItems).toEqual([analytics]);
  act(() => result.current.save([analytics.id, "/goals", "#search", "/connect"]));
  rerender({ pinned: true, landscape: true });
  expect(titles(result.current.visibleItems)).toEqual(["Analytics", "Goals", "Search", "Connect"]);
  expect(result.current.addonItems).toEqual([]);
});

it("ignores stale IDs without deleting a late add-on, drops duplicates and limits corrupt preferences", () => {
  const stored = JSON.stringify([
    "missing",
    analytics.id,
    "/goals",
    "/goals",
    null,
    "#search",
    "/connect",
    "/holdings",
  ]);
  localStorage.setItem(key, stored);
  const { result, rerender } = renderHook(
    (addons: NavLink[]) => useMobileNavigation({ ...useNavigation(), addonMenuItems: addons }),
    { initialProps: [] as NavLink[] },
  );
  expect(titles(result.current.visibleItems)).toEqual(["Goals", "Search", "Connect", "Holdings"]);
  rerender([analytics]);
  expect(titles(result.current.visibleItems)).toEqual(["Analytics", "Goals", "Search", "Connect"]);
  rerender([]);
  expect(titles(result.current.visibleItems)).toEqual(["Goals", "Search", "Connect", "Holdings"]);
  expect(localStorage.getItem(key)).toBe(stored);
  act(() => result.current.save([analytics.id]));
  expect(titles(result.current.visibleItems)).toEqual(defaults);
});
