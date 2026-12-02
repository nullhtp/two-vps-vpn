import { useEffect, useState } from "react";
import { createPortal } from "react-dom";
import {
  CheckCircle2,
  ChevronLeft,
  ChevronRight,
  ExternalLink,
  Info,
  X,
  ZoomIn,
} from "lucide-react";
import { Badge } from "@/components/ui/Badge";
import { Button } from "@/components/ui/Button";
import {
  Dialog,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/Dialog";
import { useApp } from "@/context/AppContext";
import type { DictKey } from "@/lib/i18n";
import { cn } from "@/lib/utils";

interface VpsGuideModalProps {
  open: boolean;
  onClose: () => void;
}

interface VisualStep {
  tabKey: DictKey;
  titleKey: DictKey;
  descKey: DictKey;
  image: string;
  altKey: DictKey;
  capKey: DictKey;
  hasLink?: boolean;
}

const REQUIREMENT_ITEMS: ReadonlyArray<{ labelKey: DictKey; descKey: DictKey }> = [
  { labelKey: "guide_req_1_label", descKey: "guide_req_1_desc" },
  { labelKey: "guide_req_2_label", descKey: "guide_req_2_desc" },
  { labelKey: "guide_req_3_label", descKey: "guide_req_3_desc" },
  { labelKey: "guide_req_4_label", descKey: "guide_req_4_desc" },
  { labelKey: "guide_req_5_label", descKey: "guide_req_5_desc" },
  { labelKey: "guide_req_6_label", descKey: "guide_req_6_desc" },
  { labelKey: "guide_req_7_label", descKey: "guide_req_7_desc" },
];

const RECOMMENDATION_KEYS: ReadonlyArray<DictKey> = [
  "guide_rec_1",
  "guide_rec_2",
  "guide_rec_3",
  "guide_rec_4",
];

const VISUAL_STEPS: ReadonlyArray<VisualStep> = [
  {
    tabKey: "guide_step2_tab",
    titleKey: "guide_step2_title",
    descKey: "guide_step2_desc",
    image: "/guide/step-1-order.webp",
    altKey: "guide_step2_alt",
    capKey: "guide_step2_cap",
    hasLink: true,
  },
  {
    tabKey: "guide_step3_tab",
    titleKey: "guide_step3_title",
    descKey: "guide_step3_desc",
    image: "/guide/step-2-datacenter.webp",
    altKey: "guide_step3_alt",
    capKey: "guide_step3_cap",
  },
  {
    tabKey: "guide_step4_tab",
    titleKey: "guide_step4_title",
    descKey: "guide_step4_desc",
    image: "/guide/step-3-tariff.webp",
    altKey: "guide_step4_alt",
    capKey: "guide_step4_cap",
  },
  {
    tabKey: "guide_step5_tab",
    titleKey: "guide_step5_title",
    descKey: "guide_step5_desc",
    image: "/guide/step-4-os-network.webp",
    altKey: "guide_step5_alt",
    capKey: "guide_step5_cap",
  },
  {
    tabKey: "guide_step6_tab",
    titleKey: "guide_step6_title",
    descKey: "guide_step6_desc",
    image: "/guide/step-5-email.webp",
    altKey: "guide_step6_alt",
    capKey: "guide_step6_cap",
  },
];

const TOTAL_STEPS = 1 + VISUAL_STEPS.length;

export function VpsGuideModal({ open, onClose }: VpsGuideModalProps) {
  const { tr } = useApp();
  const [step, setStep] = useState(0);
  const [zoomed, setZoomed] = useState<{ src: string; alt: string; caption: string } | null>(null);

  useEffect(() => {
    if (open) {
      setStep(0);
      setZoomed(null);
    }
  }, [open]);

  useEffect(() => {
    setZoomed(null);
  }, [step]);

  const handleDialogClose = () => {
    if (zoomed) {
      setZoomed(null);
      return;
    }
    onClose();
  };

  const tabKeys: ReadonlyArray<DictKey> = [
    "guide_step1_tab",
    ...VISUAL_STEPS.map((s) => s.tabKey),
  ];

  const visual = step > 0 ? VISUAL_STEPS[step - 1] : null;

  return (
    <>
      <Dialog
        open={open}
        onClose={handleDialogClose}
        closeLabel={tr("guide_close")}
        className="max-w-3xl max-h-[90vh] flex flex-col overflow-hidden"
      >
        <DialogHeader className="shrink-0">
          <div className="flex items-center gap-2 mb-1">
            <Badge variant="accent">
              {tr("guide_step_counter", { i: step + 1, n: TOTAL_STEPS })}
            </Badge>
          </div>
          <DialogTitle>{tr("guide_title")}</DialogTitle>
          <DialogDescription>{tr("guide_subtitle")}</DialogDescription>
        </DialogHeader>

        <nav
          aria-label={tr("guide_title")}
          className="mt-4 flex flex-wrap gap-1.5 shrink-0 border-b border-border pb-3"
        >
          {tabKeys.map((tabKey, idx) => {
            const active = idx === step;
            return (
              <button
                key={tabKey}
                type="button"
                aria-current={active ? "step" : undefined}
                onClick={() => setStep(idx)}
                className={cn(
                  "inline-flex items-center gap-1.5 rounded-lg px-2.5 py-1.5 text-xs font-medium transition-colors cursor-pointer border",
                  active
                    ? "border-primary bg-primary-soft text-primary"
                    : "border-border bg-muted/40 text-muted-foreground hover:text-foreground hover:bg-muted",
                )}
              >
                <span className="tabular-nums opacity-75">{idx + 1}.</span>
                <span>{tr(tabKey)}</span>
              </button>
            );
          })}
        </nav>

        <div className="mt-4 flex-1 overflow-y-auto pr-1 flex flex-col gap-4">
          {step === 0 ? (
            <>
              <div>
                <h3 className="text-base font-semibold m-0">{tr("guide_step1_title")}</h3>
                <p className="text-sm text-muted-foreground mt-1 mb-0 leading-relaxed">
                  {tr("guide_step1_intro")}
                </p>
              </div>

              <div className="flex flex-col gap-2">
                <div className="text-xs font-semibold uppercase tracking-wider text-primary">
                  {tr("guide_req_heading")}
                </div>
                <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
                  {REQUIREMENT_ITEMS.map((item) => (
                    <div
                      key={item.labelKey}
                      className="flex items-start gap-2.5 rounded-xl border border-border bg-muted/35 p-3"
                    >
                      <CheckCircle2
                        className="h-4 w-4 text-primary shrink-0 mt-0.5"
                        aria-hidden="true"
                      />
                      <div className="flex flex-col gap-0.5 min-w-0">
                        <strong className="text-xs font-semibold text-foreground">
                          {tr(item.labelKey)}
                        </strong>
                        <span className="text-xs text-muted-foreground leading-relaxed">
                          {tr(item.descKey)}
                        </span>
                      </div>
                    </div>
                  ))}
                </div>
              </div>

              <div className="rounded-xl border border-border bg-muted/40 p-3.5 flex flex-col gap-2">
                <div className="flex items-center gap-2 text-xs font-semibold text-foreground">
                  <Info className="h-4 w-4 text-primary shrink-0" aria-hidden="true" />
                  <span>{tr("guide_rec_heading")}</span>
                </div>
                <ul className="m-0 flex flex-col gap-1.5 pl-4 text-xs text-muted-foreground">
                  {RECOMMENDATION_KEYS.map((key) => (
                    <li key={key} className="leading-relaxed">
                      {tr(key)}
                    </li>
                  ))}
                </ul>
              </div>
            </>
          ) : (
            visual && (
              <>
                <div className="flex flex-col gap-2">
                  <h3 className="text-base font-semibold m-0">{tr(visual.titleKey)}</h3>
                  <p className="text-sm text-muted-foreground m-0 leading-relaxed">
                    {tr(visual.descKey)}
                  </p>
                  {visual.hasLink && (
                    <div>
                      <a
                        href="https://firstbyte.ru/"
                        target="_blank"
                        rel="noopener noreferrer"
                        className="inline-flex items-center gap-1.5 text-sm font-medium text-primary hover:underline underline-offset-4"
                      >
                        <span>{tr("guide_step2_link")}</span>
                        <ExternalLink className="h-3.5 w-3.5" aria-hidden="true" />
                      </a>
                    </div>
                  )}
                </div>

                <figure className="m-0 flex flex-col gap-2">
                  <button
                    type="button"
                    onClick={() =>
                      setZoomed({
                        src: visual.image,
                        alt: tr(visual.altKey),
                        caption: tr(visual.capKey),
                      })
                    }
                    className="group relative block w-full overflow-hidden rounded-xl border border-border bg-muted/30 p-0 text-left cursor-zoom-in focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-primary"
                  >
                    <img
                      src={visual.image}
                      alt={tr(visual.altKey)}
                      className="block w-full max-h-[46vh] object-contain"
                    />
                    <span className="absolute right-2.5 bottom-2.5 inline-flex items-center gap-1 rounded-lg border border-border bg-card/90 px-2 py-1 text-[11px] font-medium text-foreground shadow-xs backdrop-blur-xs">
                      <ZoomIn className="h-3.5 w-3.5 text-primary" aria-hidden="true" />
                      <span>{tr("guide_zoom_hint")}</span>
                    </span>
                  </button>
                  <figcaption className="text-xs text-muted-foreground leading-relaxed">
                    {tr(visual.capKey)}
                  </figcaption>
                </figure>
              </>
            )
          )}
        </div>

        <DialogFooter className="shrink-0">
          <div className="flex items-center gap-2">
            {step > 0 && (
              <Button variant="outline" size="sm" onClick={() => setStep((s) => Math.max(0, s - 1))}>
                <ChevronLeft className="h-4 w-4" />
                <span>{tr("guide_prev")}</span>
              </Button>
            )}
          </div>
          <div className="flex items-center gap-2">
            <Button variant="ghost" size="sm" onClick={onClose}>
              {tr("guide_close")}
            </Button>
            {step < TOTAL_STEPS - 1 ? (
              <Button
                variant="default"
                size="sm"
                onClick={() => setStep((s) => Math.min(TOTAL_STEPS - 1, s + 1))}
              >
                <span>{tr("guide_next")}</span>
                <ChevronRight className="h-4 w-4" />
              </Button>
            ) : (
              <Button variant="default" size="sm" onClick={onClose}>
                {tr("guide_done")}
              </Button>
            )}
          </div>
        </DialogFooter>
      </Dialog>

      {zoomed &&
        createPortal(
          <div
            role="dialog"
            aria-modal="true"
            aria-label={zoomed.alt}
            className="fixed inset-0 z-[60] flex flex-col items-center justify-center gap-3 bg-black/85 p-4 backdrop-blur-xs"
            onClick={() => setZoomed(null)}
          >
            <button
              type="button"
              onClick={() => setZoomed(null)}
              aria-label={tr("guide_zoom_close")}
              className="absolute right-4 top-4 inline-flex h-10 w-10 items-center justify-center rounded-full bg-card/90 text-foreground shadow-md hover:bg-card cursor-pointer"
            >
              <X className="h-5 w-5" />
            </button>
            <img
              src={zoomed.src}
              alt={zoomed.alt}
              onClick={(e) => e.stopPropagation()}
              className="max-h-[85vh] max-w-[95vw] rounded-xl border border-border/40 bg-card object-contain shadow-2xl"
            />
            <p
              onClick={(e) => e.stopPropagation()}
              className="max-w-3xl text-center text-xs text-white/90 m-0 px-3 py-1.5 rounded-lg bg-black/50"
            >
              {zoomed.caption}
            </p>
          </div>,
          document.body,
        )}
    </>
  );
}
