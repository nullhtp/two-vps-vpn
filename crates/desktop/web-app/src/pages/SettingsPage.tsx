import { RefreshCw } from "lucide-react";
import { useLocation } from "wouter";
import { Button } from "@/components/ui/Button";
import { Card, CardContent, CardFooter } from "@/components/ui/Card";
import { OptionCard } from "@/components/ui/OptionCard";
import { SegmentedTabs } from "@/components/ui/SegmentedTabs";
import { useApp } from "@/context/AppContext";

export function SettingsPage() {
  const {
    lang,
    theme,
    group,
    hosts,
    appKeyEnrolled,
    healthBusy,
    setLanguage,
    setTheme,
    setGroup,
    runHealthCheck,
    tr,
  } = useApp();
  const [, setLocation] = useLocation();

  return (
    <section className="mx-auto max-w-2xl px-4 py-8 animate-view-enter">
      <Card>
        <CardContent className="flex flex-col gap-5">
          <h1 className="text-xl font-semibold tracking-tight m-0">{tr("settings_title")}</h1>

          <div className="divide-y divide-border">
            <div className="flex flex-wrap items-center justify-between gap-4 py-3.5">
              <span className="text-sm font-medium">{tr("settings_lang_title")}</span>
              <SegmentedTabs
                value={lang}
                onChange={(next) => void setLanguage(next)}
                items={[
                  { value: "ru", label: "Русский" },
                  { value: "en", label: "English" },
                ]}
              />
            </div>

            <div className="flex flex-wrap items-center justify-between gap-4 py-3.5">
              <span className="text-sm font-medium">{tr("settings_theme_title")}</span>
              <SegmentedTabs
                value={theme}
                onChange={setTheme}
                items={[
                  { value: "auto", label: tr("theme_auto") },
                  { value: "light", label: tr("theme_light") },
                  { value: "dark", label: tr("theme_dark") },
                ]}
              />
            </div>
          </div>

          <hr className="border-0 border-t border-border m-0" />

          <div className="flex flex-col gap-2.5">
            <h2 className="text-sm font-semibold m-0">{tr("settings_mode_title")}</h2>
            <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-2">
              <OptionCard
                name="route_mode"
                value="direct"
                checked={group === "direct"}
                onChange={() => void setGroup("direct")}
                title={tr("mode_direct_title")}
                description={tr("mode_direct_desc")}
              />
              <OptionCard
                name="route_mode"
                value="original"
                checked={group === "original"}
                onChange={() => void setGroup("original")}
                title={tr("mode_original_title")}
                description={tr("mode_original_desc")}
              />
            </div>
          </div>

          <hr className="border-0 border-t border-border m-0" />

          <div className="flex flex-col gap-1.5">
            <h2 className="text-sm font-semibold m-0">{tr("settings_servers_title")}</h2>
            {hosts && (
              <div className="font-mono text-xs text-muted-foreground">
                A: {hosts.a_address}
                {hosts.a_port ? `:${hosts.a_port}` : ""} · B: {hosts.b_address}
                {hosts.b_port ? `:${hosts.b_port}` : ""}
              </div>
            )}
            <div className="text-xs text-muted-foreground">
              {appKeyEnrolled ? tr("settings_key_on") : tr("settings_key_off")}
            </div>
          </div>

          <CardFooter>
            <Button variant="outline" size="sm" onClick={() => setLocation("/setup")}>
              {tr("settings_rerun")}
            </Button>
            <Button
              variant="outline"
              size="sm"
              loading={healthBusy}
              onClick={() => void runHealthCheck()}
            >
              {!healthBusy && <RefreshCw className="h-3.5 w-3.5" />}
              <span>{tr("settings_diag_btn")}</span>
            </Button>
          </CardFooter>
        </CardContent>
      </Card>
    </section>
  );
}
