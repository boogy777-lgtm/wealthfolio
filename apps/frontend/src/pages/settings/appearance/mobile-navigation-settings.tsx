import { useBackNavigation } from "@/pages/layouts/mobile-stack/use-mobile-stack";
import { getAddonNavPinKey as itemId } from "@/pages/layouts/navigation/addon-navigation-pins";
import { useNavigation } from "@/pages/layouts/navigation/app-navigation";
import {
  MOBILE_NAV_LIMIT,
  useMobileNavigation,
} from "@/pages/layouts/navigation/mobile-navigation";
import { Button, Card, Checkbox, useNumberFormatting } from "@wealthfolio/ui";
import { Item } from "@wealthfolio/ui/components/ui/item";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { SettingsHeader } from "../settings-header";

export function MobileNavigationSettings() {
  const { t } = useTranslation();
  const { formatDecimal } = useNumberFormatting();
  const goBack = useBackNavigation("/settings");
  const navigation = useNavigation();
  const { items, defaults, visibleItems, save } = useMobileNavigation(navigation);
  const [draft, setDraft] = useState<string[] | "default">();
  const [rejected, setRejected] = useState<string>();
  const selected =
    draft === "default"
      ? defaults.map(itemId)
      : (draft?.filter((id) => items.some((item) => itemId(item) === id)) ??
        visibleItems.map(itemId));

  function toggle(id: string, checked: boolean) {
    if (checked && selected.length >= MOBILE_NAV_LIMIT) {
      setRejected(id);
      return;
    }
    setRejected(undefined);
    setDraft(checked ? [...selected, id] : selected.filter((key) => key !== id));
  }

  return (
    <div className="max-w-4xl space-y-4">
      <SettingsHeader heading={t("settings:mobile_navigation.title")} />
      <p className="text-muted-foreground text-sm">{t("settings:mobile_navigation.description")}</p>
      <Card className="divide-border divide-y">
        {items.map((item) => {
          const id = itemId(item);
          const position = selected.indexOf(id);
          return (
            <div key={id}>
              <Item
                render={<label />}
                size="sm"
                className="hover:bg-muted/40 min-h-12 cursor-pointer"
              >
                <Checkbox
                  aria-label={item.title}
                  checked={position >= 0}
                  onCheckedChange={(checked) => toggle(id, checked)}
                />
                <bdi className="min-w-0 flex-1 font-medium wrap-anywhere">{item.title}</bdi>
                {position >= 0 && (
                  <span className="bg-muted grid size-6 place-items-center rounded-full text-xs font-semibold">
                    {formatDecimal(position + 1)}
                  </span>
                )}
              </Item>
              {rejected === id && (
                <p role="alert" className="text-destructive px-4 pb-3 text-sm">
                  {t("settings:mobile_navigation.limit")}
                </p>
              )}
            </div>
          );
        })}
      </Card>
      <div className="flex flex-wrap items-center justify-end gap-2">
        <Button
          className="me-auto"
          variant="ghost"
          onClick={() => {
            setRejected(undefined);
            setDraft("default");
          }}
        >
          {t("common:reset")}
        </Button>
        <Button variant="outline" onClick={goBack}>
          {t("common:cancel")}
        </Button>
        <Button
          disabled={!draft || selected.length === 0}
          onClick={() => {
            save(draft === "default" ? [] : selected);
            goBack();
          }}
        >
          {t("common:save")}
        </Button>
      </div>
    </div>
  );
}
