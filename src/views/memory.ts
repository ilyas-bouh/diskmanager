import { api, errorMessage } from "../api";
import { Gauge } from "../components/gauge";
import { toast } from "../components/toast";
import { $, h, icon, setChildren } from "../dom";
import { bytes, count, duration, percent } from "../format";
import type { AppInfo, MemoryArea, MemoryClearReport, MemoryStatus } from "../types";

interface AreaInfo {
  id: MemoryArea;
  name: string;
  description: string;
  needsAdmin: boolean;
  /** Ticked when the page opens (admin areas only when elevated). */
  preselect: boolean;
}

/** Listed in the order the backend runs them. */
const AREAS: AreaInfo[] = [
  {
    id: "workingSets",
    name: "Program working sets",
    description: "Ask running programs to give back memory they are not actively using. They take it back when needed, so the first click in each may be slightly slower.",
    needsAdmin: false,
    preselect: true,
  },
  {
    id: "systemCache",
    name: "System file cache",
    description: "Release the memory Windows uses to cache files.",
    needsAdmin: true,
    preselect: true,
  },
  {
    id: "modifiedList",
    name: "Modified page list",
    description: "Write changed pages to disk so their memory can be reused. Can take a while on a slow drive.",
    needsAdmin: true,
    preselect: false,
  },
  {
    id: "standbyList",
    name: "Standby list",
    description: "Drop cached copies of recently used data. It is read from disk again the next time it is needed.",
    needsAdmin: true,
    preselect: true,
  },
];

const REFRESH_MS = 2000;

export class MemoryView {
  readonly el: HTMLElement;

  private selected = new Set<MemoryArea>();
  private clearing = false;
  private gauge = new Gauge({ fill: null, badge: "", caption: "Installed memory", value: "—" });

  constructor(private info: AppInfo) {
    this.el = h(
      "section",
      { class: "view", "data-view": "memory", hidden: true },
      h(
        "header",
        { class: "hero" },
        h("p", {
          class: "lede",
          text: "See how much RAM is in use and free some up. No files are deleted and no programs are closed.",
        }),
        this.gauge.el,
      ),
      h(
        "div",
        { class: "sheet" },
      h("div", { class: "banner", id: "memory-elevation", hidden: true }),
      h("div", { class: "stats", id: "memory-totals" }),
      h("div", { class: "card", id: "memory-usage" }),
      h("div", { class: "card rules-card", id: "memory-areas" }),
      h(
        "div",
        { class: "action-bar" },
        h("span", { class: "muted small", text: "Windows fills memory again as you work, so the gain is temporary." }),
        h("span", { class: "spacer" }),
        h("button", { class: "btn btn-primary", id: "memory-clear", type: "button" }, icon("broom", 16), "Clear RAM"),
      ),
      h("div", { class: "card report-card", id: "memory-report", hidden: true }),
      ),
    );

    for (const a of AREAS) if (a.preselect && (!a.needsAdmin || info.elevated)) this.selected.add(a.id);

    $("#memory-clear", this.el).addEventListener("click", () => void this.clear());
    this.renderElevation();
    this.renderAreas();

    // Poll only while the page is on screen.
    window.setInterval(() => {
      if (!this.el.hidden && !document.hidden) void this.refresh();
    }, REFRESH_MS);
  }

  /** Called when the page is opened, so numbers show without waiting a tick. */
  async refresh(): Promise<void> {
    try {
      this.renderStatus(await api.memoryStatus());
    } catch (e) {
      // Repeats every tick, so report it in place instead of stacking toasts.
      $("#memory-usage", this.el).replaceChildren(h("p", { class: "muted", text: errorMessage(e) }));
    }
  }

  private renderElevation(): void {
    const el = $("#memory-elevation", this.el);
    if (this.info.elevated) {
      el.hidden = true;
      return;
    }
    el.hidden = false;
    const btn = h("button", { class: "btn btn-sm btn-accent", type: "button" }, icon("shield", 14), "Restart as administrator");
    btn.disabled = !this.info.canRelaunchElevated;
    btn.title = this.info.canRelaunchElevated ? "" : "Not available in development builds: start the dev server from an administrator terminal.";
    btn.addEventListener("click", () => {
      api.relaunchAsAdmin().catch((e: unknown) => toast(errorMessage(e), "error"));
    });
    el.replaceChildren(
      icon("shield", 18),
      h("span", {}, h("strong", { text: "Running without administrator rights. " }), "Only your own programs can be trimmed, and areas marked ", h("span", { class: "pill pill-admin", text: "Admin" }), " are unavailable."),
      btn,
    );
  }

  private renderStatus(s: MemoryStatus): void {
    const used = s.total - s.available;
    const ratio = s.total ? used / s.total : 0;
    this.gauge.set({ fill: ratio, badge: bytes(used), caption: "Installed memory", value: bytes(s.total) });
    $("#memory-totals", this.el).replaceChildren(
      tile("In use", bytes(used), `${percent(used, s.total)} of RAM`, "tint-a"),
      tile("Available", bytes(s.available), "ready for programs", "tint-b"),
      tile("Cached", bytes(s.cached), "reusable file data", "tint-c"),
      tile("Installed", bytes(s.total), `${count(s.processes)} processes`, "tint-d"),
    );
    const tone = ratio >= 0.9 ? " meter-danger" : ratio >= 0.75 ? " meter-warn" : "";
    const fill = h("span");
    fill.style.width = `${Math.round(ratio * 100)}%`;
    setChildren($("#memory-usage", this.el),
      h("div", { class: "card-title" }, h("h2", { text: "Memory load" }), h("strong", { text: percent(used, s.total) })),
      h("span", { class: `meter${tone}` }, fill),
      h("p", { class: "muted small", text: `Committed ${bytes(s.committed)} of ${bytes(s.commitLimit)} (RAM plus page file).` }),
    );
  }

  private renderAreas(): void {
    const rows = AREAS.map((a) => {
      const locked = a.needsAdmin && !this.info.elevated;
      const box = h("input", { type: "checkbox", "aria-label": `Select ${a.name}` });
      box.checked = this.selected.has(a.id);
      box.disabled = locked;
      box.addEventListener("change", () => {
        if (box.checked) this.selected.add(a.id);
        else this.selected.delete(a.id);
        this.renderButton();
      });
      return h(
        "div",
        { class: `rule${locked ? " rule-empty" : ""}` },
        h("label", { class: "rule-check" }, box),
        h(
          "div",
          { class: "rule-main" },
          h("div", { class: "rule-title" }, h("strong", { text: a.name }), a.needsAdmin ? h("span", { class: "pill pill-admin", text: "Admin" }) : null),
          h("p", { class: "muted small", text: a.description }),
        ),
      );
    });
    $("#memory-areas", this.el).replaceChildren(h("h3", { class: "group-title", text: "What to clear" }), ...rows);
    this.renderButton();
  }

  private renderButton(): void {
    ($("#memory-clear", this.el) as HTMLButtonElement).disabled = this.clearing || this.selected.size === 0;
  }

  private async clear(): Promise<void> {
    if (this.clearing || this.selected.size === 0) return;
    this.clearing = true;
    this.renderButton();
    const btn = $("#memory-clear", this.el);
    btn.replaceChildren(h("span", { class: "spinner" }), "Clearing…");
    try {
      const report = await api.clearMemory([...this.selected]);
      this.renderReport(report);
      this.renderStatus(report.after);
      const freed = report.after.available - report.before.available;
      const failed = report.outcomes.filter((o) => !o.ok).length;
      if (failed === report.outcomes.length) toast("RAM could not be cleared; see the result below", "error");
      else toast(freed > 0 ? `Freed ${bytes(freed)} of RAM` : "Done, but no memory was gained", freed > 0 ? "success" : "info");
    } catch (e) {
      toast(errorMessage(e), "error");
    } finally {
      this.clearing = false;
      btn.replaceChildren(icon("broom", 16), "Clear RAM");
      this.renderButton();
    }
  }

  private renderReport(r: MemoryClearReport): void {
    const host = $("#memory-report", this.el);
    host.hidden = false;
    const name = (id: MemoryArea): string => AREAS.find((a) => a.id === id)?.name ?? id;
    setChildren(host,
      h("div", { class: "card-title" }, h("h2", { text: "Result" }), h("span", { class: "muted", text: duration(r.elapsedMs) })),
      h(
        "p",
        { class: "report-lede" },
        "Available memory went from ",
        h("strong", { text: bytes(r.before.available) }),
        " to ",
        h("strong", { text: bytes(r.after.available) }),
        ".",
      ),
      h("ul", { class: "issue-list" }, ...r.outcomes.map((o) => h("li", {}, h("strong", { text: name(o.area) }), h("span", { class: o.ok ? "" : "warn", text: o.ok ? o.message : `Failed: ${o.message}` })))),
    );
  }
}

function tile(label: string, value: string, sub: string, tint: string): HTMLElement {
  return h("div", { class: `stat ${tint}` }, h("span", { class: "stat-label", text: label }), h("strong", { class: "stat-value", text: value }), h("small", { text: sub }));
}
