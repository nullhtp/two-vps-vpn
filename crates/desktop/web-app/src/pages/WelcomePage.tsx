import { useState } from "react";
import { ArrowRight, ArchiveRestore, BookOpen } from "lucide-react";
import { useLocation } from "wouter";
import { VpsGuideModal } from "@/components/VpsGuideModal";
import { Button } from "@/components/ui/Button";
import { Card, CardContent } from "@/components/ui/Card";
import { Disclosure } from "@/components/ui/Disclosure";
import { useApp } from "@/context/AppContext";

export function WelcomePage() {
  const { tr, trList } = useApp();
  const [, setLocation] = useLocation();
  const [guideOpen, setGuideOpen] = useState(false);
  const items = trList("checklist_items");

  return (
    <section className="mx-auto max-w-xl px-4 py-10 sm:py-16 animate-view-enter">
      <Card>
        <CardContent className="flex flex-col gap-6 p-7 sm:p-8">
          <div className="flex flex-col gap-3">
            <div
              className="inline-flex h-10 w-24 items-center justify-center rounded-xl border border-border bg-muted/50 px-2"
              aria-hidden="true"
            >
              <svg viewBox="0 0 96 22" fill="none" className="h-5 w-full">
                <circle className="fill-primary" cx="10" cy="11" r="4" />
                <path
                  className="stroke-primary animate-route-arc"
                  d="M18 11 C 36 2, 60 2, 78 11"
                  strokeWidth="1.8"
                  strokeLinecap="round"
                />
                <circle className="fill-secondary-accent" cx="86" cy="11" r="4" />
              </svg>
            </div>
            <h1 className="text-2xl font-semibold tracking-tight text-foreground m-0 sm:text-3xl">
              {tr("welcome_title")}
            </h1>
            <p className="text-sm leading-relaxed text-muted-foreground m-0 sm:text-base">
              {tr("welcome_sub")}
            </p>
          </div>

          <div className="flex flex-wrap items-center gap-3">
            <Button variant="default" onClick={() => setLocation("/setup")}>
              <span>{tr("welcome_setup_btn")}</span>
              <ArrowRight className="h-4 w-4" />
            </Button>
            <Button variant="outline" onClick={() => setLocation("/backup")}>
              <ArchiveRestore className="h-4 w-4" />
              <span>{tr("welcome_restore_btn")}</span>
            </Button>
            <Button variant="ghost" onClick={() => setGuideOpen(true)}>
              <BookOpen className="h-4 w-4" />
              <span>{tr("welcome_guide_btn")}</span>
            </Button>
          </div>

          <Disclosure summary={tr("checklist_title")}>
            <ul className="m-0 flex flex-col gap-2 pl-4 text-xs text-muted-foreground sm:text-sm">
              {items.map((item) => (
                <li key={item} className="leading-relaxed">
                  {item}
                </li>
              ))}
            </ul>
          </Disclosure>
        </CardContent>
      </Card>
      <VpsGuideModal open={guideOpen} onClose={() => setGuideOpen(false)} />
    </section>
  );
}
