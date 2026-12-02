import { LogOut, Monitor, Moon, Shield, Sun } from "lucide-react";
import { useLocation } from "wouter";
import { Button } from "@/components/ui/Button";
import { useApp } from "@/context/AppContext";
import { cn } from "@/lib/utils";

export function Topbar() {
  const { configured, lang, theme, cycleTheme, setLanguage, shutdown, tr, stopHandshakeWatch } =
    useApp();
  const [location, setLocation] = useLocation();

  const navItems = [
    { path: "/devices", label: tr("nav_devices") },
    { path: "/route", label: tr("nav_route") },
    { path: "/backup", label: tr("nav_backup") },
    { path: "/settings", label: tr("nav_settings") },
  ];

  const themeLabel =
    theme === "auto" ? tr("theme_auto") : theme === "light" ? tr("theme_light") : tr("theme_dark");

  const ThemeIcon = theme === "dark" ? Moon : theme === "light" ? Sun : Monitor;

  const navigate = (path: string) => {
    stopHandshakeWatch(true);
    setLocation(path);
  };

  return (
    <header className="sticky top-0 z-30 border-b border-border bg-background/85 backdrop-blur-md">
      <div className="mx-auto flex max-w-5xl flex-wrap items-center justify-between gap-3 px-4 py-3 sm:px-6">
        <button
          type="button"
          onClick={() => navigate(configured ? "/devices" : "/welcome")}
          className="flex items-center gap-2.5 text-sm font-semibold tracking-tight text-foreground cursor-pointer"
        >
          <span className="inline-flex h-7 w-7 items-center justify-center rounded-lg bg-primary text-primary-foreground shadow-xs">
            <Shield className="h-4 w-4" />
          </span>
          <span>{tr("brand")}</span>
        </button>

        {configured && (
          <nav aria-label="Primary" className="flex flex-wrap items-center gap-1">
            {navItems.map((item) => {
              const active = location === item.path;
              return (
                <button
                  key={item.path}
                  type="button"
                  onClick={() => navigate(item.path)}
                  className={cn(
                    "rounded-lg px-3 py-1.5 text-xs font-medium transition-colors cursor-pointer sm:text-sm",
                    active
                      ? "bg-muted text-foreground font-semibold"
                      : "text-muted-foreground hover:text-foreground hover:bg-muted/60",
                  )}
                >
                  {item.label}
                </button>
              );
            })}
          </nav>
        )}

        <div className="flex items-center gap-1.5">
          <Button
            variant="ghost"
            size="icon"
            onClick={cycleTheme}
            title={themeLabel}
            aria-label={themeLabel}
          >
            <ThemeIcon className="h-4 w-4" />
          </Button>
          <Button
            variant="ghost"
            size="sm"
            onClick={() => void setLanguage(lang === "ru" ? "en" : "ru")}
          >
            {lang === "ru" ? "EN" : "RU"}
          </Button>
          <span className="mx-1 h-5 w-px bg-border" aria-hidden="true" />
          <Button variant="ghost" size="sm" onClick={() => void shutdown()}>
            <LogOut className="h-4 w-4" />
            <span className="hidden sm:inline">{tr("quit")}</span>
          </Button>
        </div>
      </div>
    </header>
  );
}
