import { open } from "@tauri-apps/plugin-dialog";

import { api, errorMessage, EVENTS, on } from "../api";
import { confirmDialog } from "../components/dialog";
import { Gauge } from "../components/gauge";
import { toast } from "../components/toast";
import { $, clear, h, icon, setChildren } from "../dom";
import { bytes, count, duration, middleEllipsis } from "../format";
import type {
  AppInfo,
  Category,
  CleanProgress,
  CleanReport,
  CleanScanDone,
  CleanScanProgress,
  FailureKind,
  Risk,
  RuleInfo,
  RuleSummary,
} from "../types";

const CATEGORY_LABEL: Record<Category, string> = {
  temp: "Temporary files",
  cache: "System & app caches",
  browser: "Browsers",
  logs: "Logs",
  crashDumps: "Crash dumps & reports",
  updates: "Windows Update",
  developer: "Developer caches",
  buildArtifacts: "Build artifacts",
  recycleBin: "Recycle Bin",
};

const RISK_LABEL: Record<Risk, string> = { safe: "Safe", moderate: "Moderate", expert: "Expert" };

const FAILURE_LABEL: Record<FailureKind, string> = {
  inUse: "In use by another program",
  permissionDenied: "Access denied",
  notFound: "Already gone",
  protected: "Blocked by safety rules",
  other: "Other error",
};

export class CleanerView {
  readonly el: HTMLElement;

  private rules: RuleInfo[] = [];
  private summaries = new Map<string, RuleSummary>();
  private selected = new Set<string>();
  private artifactRoots: string[] = [];
  private scanJob: number | null = null;
  private earlyDone = new Map<number, CleanScanDone>();
  private lastScanId: number | null = null;
  private cleaning = false;
  private cleanJob: number | null = null;
  private gauge = new Gauge({ fill: null, badge: "", caption: "Recoverable", value: "—" });

  constructor(private info: AppInfo) {
    this.el = h(
      "section",
      { class: "view", "data-view": "clean", hidden: true },
      h(
        "header",
        { class: "hero" },
        h("p", {
          class: "lede",
          text: "Find temporary files, caches and leftovers that are safe to remove. Nothing is deleted until you review and confirm.",
        }),
        this.gauge.el,
      ),
      h(
        "div",
        { class: "sheet" },
      h("div", { class: "card-title" }, h("h2", { text: "Junk files" }), h("button", { class: "btn btn-primary", id: "clean-scan", type: "button" }, icon("search", 16), "Scan for junk")),
      h("div", { class: "banner", id: "clean-elevation", hidden: true }),
      h("div", { class: "stats", id: "clean-totals" }),
      h(
        "div",
        { class: "card" },
        h("div", { class: "card-title" }, h("h2", { text: "Project folders" }), h("span", { class: "pill pill-expert", text: "Expert" })),
        h("p", {
          class: "muted",
          text: "Optional. Add folders that contain code projects to look for node_modules, Rust target, __pycache__ and other rebuildable output.",
        }),
        h("div", { class: "chips", id: "clean-roots" }),
        h("button", { class: "btn btn-ghost btn-sm", id: "clean-add-root", type: "button" }, icon("folder", 14), "Add folder"),
      ),
      h(
        "div",
        { class: "card progress-card", id: "clean-progress", hidden: true },
        h("div", { class: "progress-head" }, h("div", { class: "spinner" }), h("strong", { id: "clean-progress-title", text: "Scanning…" }), h("span", { class: "muted", id: "clean-progress-detail" }), h("button", { class: "btn btn-ghost btn-sm", id: "clean-cancel", type: "button" }, icon("stop", 14), "Stop")),
        h("div", { class: "determinate" }, h("span", { id: "clean-progress-bar" })),
      ),
      h("div", { class: "card rules-card", id: "clean-rules" }),
      h(
        "div",
        { class: "action-bar", id: "clean-actions", hidden: true },
        h("span", { id: "clean-selection" }),
        h("span", { class: "spacer" }),
        h("button", { class: "btn btn-ghost", id: "clean-dry", type: "button" }, "Preview (dry run)"),
        h("button", { class: "btn btn-danger", id: "clean-run", type: "button" }, icon("broom", 16), "Clean selected"),
      ),
      h("div", { class: "card report-card", id: "clean-report", hidden: true }),
      ),
    );

    this.bind();
    this.renderElevation();
    this.renderRoots();
    void this.loadRules();
    void on(EVENTS.cleanScanProgress, (p) => this.onScanProgress(p));
    void on(EVENTS.cleanScanDone, (d) => this.onScanDone(d));
    void on(EVENTS.cleanProgress, (p) => this.onCleanProgress(p));
  }

  setInfo(info: AppInfo): void {
    this.info = info;
    this.renderElevation();
  }

  private bind(): void {
    $("#clean-scan", this.el).addEventListener("click", () => void this.scan());
    $("#clean-add-root", this.el).addEventListener("click", () => void this.addRoot());
    $("#clean-cancel", this.el).addEventListener("click", () => {
      const job = this.cleaning ? this.cleanJob : this.scanJob;
      if (job !== null) void api.cancelJob(job);
    });
    $("#clean-dry", this.el).addEventListener("click", () => void this.clean(true));
    $("#clean-run", this.el).addEventListener("click", () => void this.clean(false));
  }

  private renderElevation(): void {
    const el = $("#clean-elevation", this.el);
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
      h("span", {}, h("strong", { text: "Running without administrator rights. " }), "Rules marked ", h("span", { class: "pill pill-admin", text: "Admin" }), " can only be partly scanned and cleaned."),
      btn,
    );
  }

  private async loadRules(): Promise<void> {
    try {
      this.rules = await api.cleanRules();
      for (const r of this.rules) if (r.risk === "safe" && (!r.needsAdmin || this.info.elevated)) this.selected.add(r.id);
      this.renderRules();
    } catch (e) {
      toast(errorMessage(e), "error");
    }
  }

  private async addRoot(): Promise<void> {
    const picked = await open({ directory: true, multiple: true, title: "Folders with code projects" });
    const list = Array.isArray(picked) ? picked : typeof picked === "string" ? [picked] : [];
    for (const p of list) if (!this.artifactRoots.includes(p)) this.artifactRoots.push(p);
    this.renderRoots();
  }

  private renderRoots(): void {
    const host = $("#clean-roots", this.el);
    clear(host);
    if (this.artifactRoots.length === 0) {
      host.append(h("span", { class: "muted small", text: "No folders added." }));
      return;
    }
    for (const r of this.artifactRoots) {
      const x = h("button", { class: "chip-x", type: "button", title: "Remove", text: "×" });
      x.addEventListener("click", () => {
        this.artifactRoots = this.artifactRoots.filter((p) => p !== r);
        this.renderRoots();
      });
      host.append(h("span", { class: "chip mono" }, middleEllipsis(r, 60), x));
    }
  }

  private async scan(): Promise<void> {
    if (this.scanJob !== null || this.cleaning) return;
    this.summaries.clear();
    $("#clean-report", this.el).hidden = true;
    this.showProgress("Scanning…", "", 0);
    ($("#clean-scan", this.el) as HTMLButtonElement).disabled = true;
    this.renderRules();
    try {
      const id = await api.startCleanScan({ ruleIds: null, artifactRoots: this.artifactRoots });
      this.scanJob = id;
      const early = this.earlyDone.get(id);
      if (early) {
        this.earlyDone.delete(id);
        this.onScanDone(early);
      }
    } catch (e) {
      this.hideProgress();
      ($("#clean-scan", this.el) as HTMLButtonElement).disabled = false;
      toast(errorMessage(e), "error");
    }
  }

  private onScanProgress(p: CleanScanProgress): void {
    // Progress can arrive before start_clean_scan resolves; accept it as long
    // as no other scan is known to be running.
    if (this.scanJob !== null && p.scanId !== this.scanJob) return;
    this.summaries.set(p.summary.rule.id, p.summary);
    this.showProgress("Scanning…", `${p.completed} / ${p.total} · ${p.summary.rule.name}`, p.completed / Math.max(p.total, 1));
    this.renderRules();
  }

  private onScanDone(d: CleanScanDone): void {
    if (this.scanJob === null) {
      this.earlyDone.set(d.scanId, d);
      return;
    }
    if (d.scanId !== this.scanJob) return;
    this.scanJob = null;
    this.lastScanId = d.scanId;
    this.summaries = new Map(d.rules.map((r) => [r.rule.id, r]));
    this.hideProgress();
    ($("#clean-scan", this.el) as HTMLButtonElement).disabled = false;
    this.renderRules();
    toast(`${d.cancelled ? "Scan stopped" : "Scan complete"}: ${bytes(d.totalBytes)} can be recovered (${duration(d.elapsedMs)})`, d.cancelled ? "info" : "success");
  }

  private showProgress(title: string, detail: string, ratio: number | null): void {
    $("#clean-progress", this.el).hidden = false;
    $("#clean-progress-title", this.el).textContent = title;
    $("#clean-progress-detail", this.el).textContent = detail;
    const bar = $("#clean-progress-bar", this.el);
    bar.style.width = ratio === null ? "100%" : `${Math.round(ratio * 100)}%`;
  }

  private hideProgress(): void {
    $("#clean-progress", this.el).hidden = true;
  }

  private selectedSummaries(): RuleSummary[] {
    return [...this.selected].map((id) => this.summaries.get(id)).filter((s): s is RuleSummary => !!s && s.files > 0);
  }

  private renderTotals(): void {
    const host = $("#clean-totals", this.el);
    if (this.summaries.size === 0) {
      clear(host);
      return;
    }
    const by = (risk: Risk): number => [...this.summaries.values()].filter((s) => s.rule.risk === risk).reduce((a, s) => a + s.bytes, 0);
    const total = [...this.summaries.values()].reduce((a, s) => a + s.bytes, 0);
    const files = [...this.summaries.values()].reduce((a, s) => a + s.files, 0);
    host.replaceChildren(
      tile("Recoverable", bytes(total), `${count(files)} items`, "tint-a"),
      tile("Safe", bytes(by("safe")), "regenerated automatically", "tint-b"),
      tile("Moderate", bytes(by("moderate")), "re-downloaded or rebuilt", "tint-c"),
      tile("Expert", bytes(by("expert")), "opt-in only", "tint-d"),
    );
  }

  private renderRules(): void {
    this.renderTotals();
    const host = $("#clean-rules", this.el);
    clear(host);
    const groups = new Map<Category, RuleInfo[]>();
    for (const r of this.rules) {
      if (r.needsRoots && this.artifactRoots.length === 0 && !this.summaries.has(r.id)) continue;
      const list = groups.get(r.category) ?? [];
      list.push(r);
      groups.set(r.category, list);
    }
    for (const [cat, rules] of groups) {
      host.append(h("h3", { class: "group-title", text: CATEGORY_LABEL[cat] }));
      for (const r of rules) host.append(this.ruleRow(r));
    }
    this.renderActions();
  }

  private ruleRow(r: RuleInfo): HTMLElement {
    const s = this.summaries.get(r.id);
    const box = h("input", { type: "checkbox", "aria-label": `Select ${r.name}` });
    box.checked = this.selected.has(r.id);
    box.disabled = !!s && s.files === 0;
    box.addEventListener("change", () => {
      if (box.checked) this.selected.add(r.id);
      else this.selected.delete(r.id);
      this.renderActions();
    });

    const size = s ? (s.present ? (s.files > 0 ? bytes(s.bytes) : "Clean") : "Not found") : this.scanJob !== null ? "…" : "—";
    const details = h("details", { class: "rule-details" });
    if (s && (s.samples.length > 0 || s.issueCount > 0 || s.skippedRecent > 0)) {
      setChildren(details,
        h("summary", { text: "Details" }),
        s.samples.length ? h("ul", { class: "samples" }, ...s.samples.map((x) => h("li", {}, h("code", { title: x.path, text: middleEllipsis(x.path, 90) }), h("span", { text: bytes(x.size) })))) : null,
        s.skippedRecent ? h("p", { class: "muted small", text: `${count(s.skippedRecent)} recently modified files were skipped to avoid disturbing running programs.` }) : null,
        s.issueCount ? h("p", { class: "muted small", text: `${count(s.issueCount)} locations could not be read${s.limitedByElevation ? " (needs administrator)" : ""}.` }) : null,
        s.issues.length ? h("ul", { class: "issue-list" }, ...s.issues.map((i) => h("li", {}, h("code", { text: middleEllipsis(i.path, 80) }), h("span", { text: i.message })))) : null,
      );
    }

    return h(
      "div",
      { class: `rule${s && s.files === 0 ? " rule-empty" : ""}` },
      h("label", { class: "rule-check" }, box),
      h(
        "div",
        { class: "rule-main" },
        h(
          "div",
          { class: "rule-title" },
          h("strong", { text: r.name }),
          h("span", { class: `pill pill-${r.risk}`, text: RISK_LABEL[r.risk] }),
          r.needsAdmin ? h("span", { class: `pill pill-admin${s?.limitedByElevation ? " pill-warn" : ""}`, text: "Admin" }) : null,
        ),
        h("p", { class: "muted small", text: r.description }),
        details.childElementCount ? details : null,
      ),
      h("div", { class: "rule-size" }, h("strong", { text: size }), s && s.files > 0 ? h("small", { text: `${count(s.files)} items` }) : null),
    );
  }

  private renderActions(): void {
    const bar = $("#clean-actions", this.el);
    const sel = this.selectedSummaries();
    bar.hidden = this.summaries.size === 0 || this.scanJob !== null;
    const total = sel.reduce((a, s) => a + s.bytes, 0);
    this.renderGauge(total);
    $("#clean-selection", this.el).replaceChildren(h("strong", { text: bytes(total) }), ` selected in ${sel.length} ${sel.length === 1 ? "rule" : "rules"}`);
    ($("#clean-run", this.el) as HTMLButtonElement).disabled = sel.length === 0 || this.cleaning;
    ($("#clean-dry", this.el) as HTMLButtonElement).disabled = sel.length === 0 || this.cleaning;
  }

  /** The dial shows how much of what was found is ticked for cleaning. */
  private renderGauge(selected: number): void {
    const found = [...this.summaries.values()].reduce((a, s) => a + s.bytes, 0);
    this.gauge.set(
      this.summaries.size === 0
        ? { fill: null, badge: "", caption: "Recoverable", value: "—" }
        : { fill: found ? selected / found : 0, badge: bytes(selected), caption: "Recoverable", value: bytes(found) },
    );
  }

  private async clean(dryRun: boolean): Promise<void> {
    if (this.lastScanId === null || this.cleaning) return;
    const sel = this.selectedSummaries();
    if (sel.length === 0) return;
    const expert = sel.filter((s) => s.rule.risk === "expert");

    if (!dryRun) {
      const total = sel.reduce((a, s) => a + s.bytes, 0);
      const ok = await confirmDialog({
        title: "Permanently delete these files?",
        body: h(
          "div",
          {},
          h("p", { text: `About ${bytes(total)} in ${count(sel.reduce((a, s) => a + s.files, 0))} items will be deleted. This does not use the Recycle Bin and cannot be undone.` }),
          h("ul", { class: "confirm-list" }, ...sel.map((s) => h("li", {}, h("span", { text: s.rule.name }), h("b", { text: bytes(s.bytes) })))),
        ),
        confirmLabel: "Delete",
        danger: true,
        ...(expert.length ? { acknowledge: "I understand project folders (node_modules, target, …) will be deleted and must be reinstalled or rebuilt." } : {}),
      });
      if (!ok) return;
    }

    this.cleaning = true;
    this.cleanJob = null;
    this.renderActions();
    this.showProgress(dryRun ? "Checking…" : "Cleaning…", "", 0);
    let rescan = false;
    try {
      const report = await api.runClean({
        scanId: this.lastScanId,
        ruleIds: sel.map((s) => s.rule.id),
        dryRun,
        // A real run only reaches here after the acknowledgement checkbox in
        // the dialog; a dry run deletes nothing, so it may always include them.
        allowExpert: dryRun || expert.length > 0,
      });
      this.renderReport(report);
      if (!dryRun) {
        toast(`Freed ${bytes(report.bytes)}`, "success");
        // Findings are stale after a real clean; rescan so sizes are honest.
        this.lastScanId = null;
        rescan = true;
      }
    } catch (e) {
      toast(errorMessage(e), "error");
    } finally {
      this.cleaning = false;
      this.cleanJob = null;
      this.hideProgress();
      this.renderActions();
    }
    if (rescan) {
      const report = $("#clean-report", this.el);
      await this.scan();
      // scan() hides the previous report; the user still wants to read it.
      report.hidden = false;
    }
  }

  private onCleanProgress(p: CleanProgress): void {
    if (!this.cleaning) return;
    this.cleanJob = p.jobId;
    this.showProgress(p.dryRun ? "Checking…" : "Cleaning…", `${count(p.processed)} / ${count(p.total)} · ${bytes(p.bytes)}${p.failed ? ` · ${count(p.failed)} failed` : ""}`, p.total ? p.processed / p.total : null);
  }

  private renderReport(r: CleanReport): void {
    const host = $("#clean-report", this.el);
    host.hidden = false;
    const fc = r.failureCounts;
    const failures = (Object.keys(FAILURE_LABEL) as FailureKind[]).filter((k) => fc[k] > 0);
    const name = (id: string): string => this.rules.find((x) => x.id === id)?.name ?? id;
    setChildren(host,
      h("div", { class: "card-title" }, h("h2", { text: r.dryRun ? "Preview result" : "Clean result" }), h("span", { class: "muted", text: duration(r.elapsedMs) })),
      h(
        "p",
        { class: "report-lede" },
        r.dryRun ? "Would delete " : "Deleted ",
        h("strong", { text: count(r.files) }),
        " files, ",
        r.dryRun ? "freeing " : "freed ",
        h("strong", { text: bytes(r.bytes) }),
        r.dirsRemoved ? `, removed ${count(r.dirsRemoved)} empty folders` : "",
        r.cancelled ? " (stopped early)" : "",
        ".",
      ),
      h(
        "table",
        { class: "table compact" },
        h("thead", {}, h("tr", {}, h("th", { text: "Rule" }), h("th", { class: "num", text: "Files" }), h("th", { class: "num", text: "Size" }), h("th", { class: "num", text: "Failed" }))),
        h("tbody", {}, ...r.rules.map((o) => h("tr", {}, h("td", { text: name(o.ruleId) }), h("td", { class: "num", text: count(o.files) }), h("td", { class: "num", text: bytes(o.bytes) }), h("td", { class: `num${o.failed ? " warn" : ""}`, text: count(o.failed) })))),
      ),
      failures.length
        ? h(
            "div",
            { class: "failures" },
            h("h3", { text: "Not removed" }),
            h("div", { class: "chips" }, ...failures.map((k) => h("span", { class: `chip chip-${k}` }, `${FAILURE_LABEL[k]}: `, h("b", { text: count(fc[k]) })))),
            fc.inUse ? h("p", { class: "muted small", text: "Files in use are held open by a running program. Close it (or reboot) and clean again." }) : null,
            h("ul", { class: "issue-list" }, ...r.failures.slice(0, 120).map((f) => h("li", {}, h("code", { title: f.path, text: middleEllipsis(f.path, 90) }), h("span", { text: `${FAILURE_LABEL[f.kind]} — ${f.message}` })))),
          )
        : null,
    );
  }
}

function tile(label: string, value: string, sub: string, tint: string): HTMLElement {
  return h("div", { class: `stat ${tint}` }, h("span", { class: "stat-label", text: label }), h("strong", { class: "stat-value", text: value }), h("small", { text: sub }));
}
