import { open } from "@tauri-apps/plugin-dialog";
import { revealItemInDir } from "@tauri-apps/plugin-opener";

import { api, errorMessage, EVENTS, on } from "../api";
import { toast } from "../components/toast";
import { Treemap, type TreemapItem } from "../components/treemap";
import { $, clear, h, icon, setChildren } from "../dom";
import { bytes, count, duration, middleEllipsis, percent } from "../format";
import type { DirListing, DriveInfo, NodeId, NodeInfo, SearchHit, TreeDone, TreeProgress, TreeSummary } from "../types";

type Tab = "contents" | "types" | "issues";
type SortKey = "size" | "name" | "files";

const LIST_LIMIT = 400;

export function joinPath(dir: string, name: string): string {
  const sep = dir.includes("\\") ? "\\" : "/";
  return dir.endsWith(sep) ? dir + name : dir + sep + name;
}

function kindIcon(n: NodeInfo): SVGSVGElement {
  return icon(n.kind === "dir" ? "folder" : n.kind === "link" ? "link" : "file", 16);
}

export class VisualizerView {
  readonly el: HTMLElement;

  private running: number | null = null;
  /** Done events can beat the `start_tree_scan` reply for tiny folders. */
  private earlyDone = new Map<number, TreeDone>();
  private scanId: number | null = null;
  private summary: TreeSummary | null = null;
  private listing: DirListing | null = null;
  private tab: Tab = "contents";
  private sort: { key: SortKey; desc: boolean } = { key: "size", desc: true };
  private searchSeq = 0;
  private searchTimer = 0;
  private searchHits: SearchHit[] | null = null;
  private treemap: Treemap;

  constructor() {
    this.el = h(
      "section",
      { class: "view", "data-view": "tree" },
      h(
        "header",
        { class: "hero" },
        h("p", {
          class: "lede",
          text: "Scan a drive or folder to see where the space goes. Click a tile or row to drill in.",
        }),
        h("div", { class: "drives", id: "tree-drives" }),
      ),
      h(
        "div",
        { class: "sheet" },
      h(
        "div",
        { class: "card source-card" },
        h("div", { class: "card-title" }, h("h2", { text: "Source" })),
        h(
          "div",
          { class: "source-actions" },
          h("input", { class: "input path-input", id: "tree-path", placeholder: "Pick a drive or type a folder path", spellcheck: "false" }),
          h("button", { class: "btn btn-ghost", id: "tree-browse", type: "button" }, icon("folder", 16), "Browse"),
          h("button", { class: "btn btn-primary", id: "tree-scan", type: "button" }, icon("search", 16), "Scan"),
        ),
      ),
      h(
        "div",
        { class: "card progress-card", id: "tree-progress", hidden: true },
        h(
          "div",
          { class: "progress-head" },
          h("div", { class: "spinner" }),
          h("strong", { text: "Scanning…" }),
          h("span", { class: "muted", id: "tree-progress-elapsed" }),
          h("button", { class: "btn btn-ghost btn-sm", id: "tree-cancel", type: "button" }, icon("stop", 14), "Stop"),
        ),
        h("div", { class: "progress-stats", id: "tree-progress-stats" }),
        h("div", { class: "progress-path mono", id: "tree-progress-path" }),
        h("div", { class: "indeterminate" }),
      ),
      h(
        "div",
        { class: "card result-card", id: "tree-result", hidden: true },
        h(
          "div",
          { class: "toolbar" },
          h("button", { class: "btn btn-icon", id: "tree-up", type: "button", title: "Up one level" }, icon("up", 16)),
          h("nav", { class: "crumbs", id: "tree-crumbs", "aria-label": "Current folder" }),
          h(
            "label",
            { class: "search" },
            icon("search", 16),
            h("input", { id: "tree-search", type: "search", placeholder: "Search in this folder…", spellcheck: "false" }),
          ),
        ),
        h("div", { class: "stats", id: "tree-stats" }),
        h(
          "div",
          { class: "chart-head" },
          h("h2", { text: "Size map" }),
          h(
            "div",
            { class: "legend" },
            h("span", { class: "dot dot-dir" }),
            "Folder",
            h("span", { class: "dot dot-file" }),
            "File",
            h("span", { class: "dot dot-muted" }),
            "Other items",
          ),
        ),
        h("div", { class: "treemap-host", id: "tree-map" }),
        h(
          "div",
          { class: "tabs", role: "tablist" },
          h("button", { class: "tab active", "data-tab": "contents", role: "tab", type: "button", text: "Contents" }),
          h("button", { class: "tab", "data-tab": "types", role: "tab", type: "button", text: "File types" }),
          h("button", { class: "tab", "data-tab": "issues", role: "tab", type: "button" }, "Scan issues ", h("span", { class: "badge", id: "tree-issue-count", text: "0" })),
        ),
        h("div", { class: "tab-panel", id: "tree-panel" }),
      ),
      ),
    );

    this.treemap = new Treemap($("#tree-map", this.el), {
      onOpen: (key) => void this.navigate(Number(key)),
    });

    this.bind();
    void this.loadDrives();
    void on(EVENTS.treeProgress, (p) => this.onProgress(p));
    void on(EVENTS.treeDone, (d) => this.onDone(d));
  }

  private bind(): void {
    $("#tree-scan", this.el).addEventListener("click", () => void this.startScan());
    $("#tree-cancel", this.el).addEventListener("click", () => {
      if (this.running !== null) void api.cancelJob(this.running);
    });
    $("#tree-browse", this.el).addEventListener("click", () => void this.browse());
    $("#tree-path", this.el).addEventListener("keydown", (e) => {
      if (e.key === "Enter") void this.startScan();
    });
    $("#tree-up", this.el).addEventListener("click", () => this.goUp());
    $("#tree-search", this.el).addEventListener("input", () => this.scheduleSearch());
    for (const tab of this.el.querySelectorAll<HTMLButtonElement>(".tab")) {
      tab.addEventListener("click", () => {
        this.tab = (tab.dataset.tab as Tab | undefined) ?? "contents";
        for (const t of this.el.querySelectorAll(".tab")) t.classList.toggle("active", t === tab);
        void this.renderPanel();
      });
    }
    // Backspace / Alt+Up navigate up, like a file manager.
    this.el.addEventListener("keydown", (e) => {
      const target = e.target as HTMLElement;
      if (target.tagName === "INPUT") return;
      if ((e.key === "Backspace" || (e.altKey && e.key === "ArrowUp")) && this.listing) {
        e.preventDefault();
        this.goUp();
      }
    });
  }

  private async loadDrives(): Promise<void> {
    const host = $("#tree-drives", this.el);
    try {
      const drives = await api.listDrives();
      clear(host);
      for (const d of drives) host.append(this.driveChip(d));
      const first = drives.find((d) => d.kind === "fixed");
      const input = $("#tree-path", this.el) as HTMLInputElement;
      if (first && !input.value) input.value = first.path;
    } catch (e) {
      toast(`Could not list drives: ${errorMessage(e)}`, "error");
    }
  }

  private driveChip(d: DriveInfo): HTMLElement {
    const used = d.total !== null && d.free !== null ? d.total - d.free : null;
    const ratio = used !== null && d.total ? used / d.total : 0;
    const known = d.total !== null && d.free !== null;
    const chip = h(
      "button",
      { class: "drive", type: "button", title: d.path },
      h("span", { class: "art" }, icon("drive", 24)),
      h("span", { class: "drive-name", text: d.label ? `${d.label} (${d.path.replace(/\\$/, "")})` : d.path }),
      h("strong", { class: "drive-amount", text: d.free !== null ? `${bytes(d.free)} free` : d.kind }),
      h("small", { text: known ? `of ${bytes(d.total ?? 0)}` : "size unknown" }),
      h("span", { class: `meter ${ratio > 0.9 ? "meter-danger" : ratio > 0.75 ? "meter-warn" : ""}` }, h("span", { style: `width:${(ratio * 100).toFixed(1)}%` })),
      h("span", { class: "drive-action", text: "Scan" }),
    );
    chip.addEventListener("click", () => {
      ($("#tree-path", this.el) as HTMLInputElement).value = d.path;
      void this.startScan();
    });
    return chip;
  }

  private async browse(): Promise<void> {
    const picked = await open({ directory: true, multiple: false, title: "Choose a folder to scan" });
    if (typeof picked === "string") {
      ($("#tree-path", this.el) as HTMLInputElement).value = picked;
      void this.startScan();
    }
  }

  private async startScan(): Promise<void> {
    const path = ($("#tree-path", this.el) as HTMLInputElement).value.trim();
    if (!path) {
      toast("Choose a drive or folder first.");
      return;
    }
    if (this.running !== null) await api.cancelJob(this.running);

    // Free the previous tree on the Rust side before building a new one; a
    // full-drive tree can be hundreds of MB.
    if (this.scanId !== null) void api.releaseTree(this.scanId);
    this.scanId = null;
    this.listing = null;
    this.summary = null;
    $("#tree-result", this.el).hidden = true;
    $("#tree-progress", this.el).hidden = false;
    $("#tree-progress-stats", this.el).textContent = "Starting…";
    $("#tree-progress-path", this.el).textContent = path;
    ($("#tree-scan", this.el) as HTMLButtonElement).disabled = true;

    try {
      const id = await api.startTreeScan(path);
      this.running = id;
      const early = this.earlyDone.get(id);
      if (early) {
        this.earlyDone.delete(id);
        this.onDone(early);
      }
    } catch (e) {
      this.running = null;
      $("#tree-progress", this.el).hidden = true;
      ($("#tree-scan", this.el) as HTMLButtonElement).disabled = false;
      toast(errorMessage(e), "error");
    }
  }

  private onProgress(p: TreeProgress): void {
    if (p.scanId !== this.running) return;
    $("#tree-progress-elapsed", this.el).textContent = duration(p.elapsedMs);
    setChildren($("#tree-progress-stats", this.el),
      h("span", {}, h("b", { text: bytes(p.bytes) }), " found"),
      h("span", {}, h("b", { text: count(p.files) }), " files"),
      h("span", {}, h("b", { text: count(p.dirs) }), " folders"),
      p.errors ? h("span", { class: "warn" }, h("b", { text: count(p.errors) }), " skipped") : null,
    );
    $("#tree-progress-path", this.el).textContent = middleEllipsis(p.currentPath, 110);
  }

  private onDone(d: TreeDone): void {
    if (this.running === null) {
      this.earlyDone.set(d.scanId, d);
      return;
    }
    if (d.scanId !== this.running) return;
    this.running = null;
    $("#tree-progress", this.el).hidden = true;
    ($("#tree-scan", this.el) as HTMLButtonElement).disabled = false;

    if (!d.summary) {
      toast(d.error?.message ?? "Scan failed", "error");
      return;
    }
    this.summary = d.summary;
    this.scanId = d.summary.scanId;
    $("#tree-issue-count", this.el).textContent = count(d.summary.errors);
    $("#tree-result", this.el).hidden = false;
    const s = d.summary;
    toast(
      `${s.cancelled ? "Partial scan" : "Scanned"} ${bytes(s.totalBytes)} in ${count(s.files)} files (${duration(s.elapsedMs)})`,
      s.cancelled ? "info" : "success",
    );
    void this.navigate(0);
  }

  async navigate(nodeId: NodeId, highlight?: NodeId): Promise<void> {
    if (this.scanId === null) return;
    try {
      this.listing = await api.treeList(this.scanId, nodeId, LIST_LIMIT);
    } catch (e) {
      toast(errorMessage(e), "error");
      return;
    }
    const search = $("#tree-search", this.el) as HTMLInputElement;
    if (search.value) {
      search.value = "";
      this.searchHits = null;
    }
    this.renderHeader();
    this.renderMap();
    await this.renderPanel();
    if (highlight !== undefined) {
      const row = this.el.querySelector<HTMLElement>(`tr[data-id="${highlight}"]`);
      row?.classList.add("flash");
      row?.scrollIntoView({ block: "center" });
    }
  }

  private goUp(): void {
    const a = this.listing?.ancestors;
    if (a && a.length > 1) {
      const parent = a[a.length - 2];
      if (parent) void this.navigate(parent.id);
    }
  }

  private renderHeader(): void {
    const l = this.listing;
    const s = this.summary;
    if (!l || !s) return;
    const crumbs = $("#tree-crumbs", this.el);
    clear(crumbs);
    l.ancestors.forEach((c, i) => {
      if (i > 0) crumbs.append(h("span", { class: "sep", text: "›" }));
      const last = i === l.ancestors.length - 1;
      const b = h("button", { class: `crumb${last ? " current" : ""}`, type: "button", text: middleEllipsis(c.name, 40) });
      if (!last) b.addEventListener("click", () => void this.navigate(c.id));
      crumbs.append(b);
    });
    ($("#tree-up", this.el) as HTMLButtonElement).disabled = l.ancestors.length <= 1;

    const n = l.node;
    $("#tree-stats", this.el).replaceChildren(
      stat("Folder size", bytes(n.size), `${percent(n.size, s.totalBytes)} of scan`, "tint-a"),
      stat("Files", count(n.files), `${count(n.childCount)} direct items`, "tint-b"),
      stat("Folders", count(n.dirs), n.unreadable ? "partly unreadable" : "nested", "tint-c"),
      stat("Scan", duration(s.elapsedMs), `${count(s.errors)} skipped · ${s.cancelled ? "partial" : "complete"}`, "tint-d"),
    );
  }

  private renderMap(): void {
    const l = this.listing;
    if (!l) return;
    const items: TreemapItem[] = l.children.map((c) => ({
      key: String(c.id),
      size: c.size,
      label: c.name,
      drillable: c.kind === "dir" && c.childCount > 0,
    }));
    if (l.restCount > 0) {
      items.push({ key: "rest", size: l.restSize, label: `${count(l.restCount)} more items`, muted: true, drillable: false });
    }
    items.sort((a, b) => b.size - a.size);
    this.treemap.set(items, l.node.size);
  }

  private async renderPanel(): Promise<void> {
    const panel = $("#tree-panel", this.el);
    if (this.searchHits) {
      panel.replaceChildren(this.searchTable(this.searchHits));
      return;
    }
    switch (this.tab) {
      case "contents":
        panel.replaceChildren(this.contentsTable());
        break;
      case "types":
        panel.replaceChildren(await this.typesTable());
        break;
      case "issues":
        panel.replaceChildren(this.issuesList());
        break;
    }
  }

  private sortedChildren(): NodeInfo[] {
    const rows = [...(this.listing?.children ?? [])];
    const { key, desc } = this.sort;
    rows.sort((a, b) => {
      const v = key === "name" ? a.name.localeCompare(b.name, undefined, { numeric: true }) : key === "files" ? a.files - b.files : a.size - b.size;
      return desc ? -v : v;
    });
    return rows;
  }

  private header(label: string, key: SortKey | null, cls = ""): HTMLTableCellElement {
    if (!key) return h("th", { class: cls, text: label });
    const active = this.sort.key === key;
    const th = h("th", { class: `sortable ${cls}${active ? " active" : ""}`, "aria-sort": active ? (this.sort.desc ? "descending" : "ascending") : undefined }, label, active ? (this.sort.desc ? " ↓" : " ↑") : "");
    th.addEventListener("click", () => {
      this.sort = { key, desc: active ? !this.sort.desc : key !== "name" };
      void this.renderPanel();
    });
    return th;
  }

  private contentsTable(): HTMLElement {
    const l = this.listing;
    if (!l) return h("div");
    const total = Math.max(l.node.size, 1);
    const tbody = h("tbody");
    for (const c of this.sortedChildren()) {
      const tr = h(
        "tr",
        { "data-id": c.id, class: c.kind === "dir" ? "clickable" : "" },
        h("td", { class: "name" }, kindIcon(c), h("span", { text: c.name }), c.unreadable ? h("span", { class: "pill pill-warn", text: "no access" }) : null),
        h("td", { class: "num", text: bytes(c.size) }),
        h("td", { class: "bar-cell" }, h("span", { class: "bar" }, h("span", { style: `width:${((c.size / total) * 100).toFixed(2)}%` })), h("small", { text: percent(c.size, total) })),
        h("td", { class: "num", text: c.kind === "dir" ? count(c.files) : "" }),
        h("td", { class: "num", text: c.kind === "dir" ? count(c.dirs) : "" }),
        h("td", { class: "actions" }, this.rowActions(joinPath(l.path, c.name))),
      );
      if (c.kind === "dir") tr.addEventListener("click", () => void this.navigate(c.id));
      tbody.append(tr);
    }
    if (l.restCount > 0) {
      tbody.append(
        h("tr", { class: "rest" }, h("td", { class: "name", text: `${count(l.restCount)} smaller items not listed` }), h("td", { class: "num", text: bytes(l.restSize) }), h("td", { colspan: 4 })),
      );
    }
    return h(
      "table",
      { class: "table" },
      h("thead", {}, h("tr", {}, this.header("Name", "name"), this.header("Size", "size", "num"), this.header("Share", null), this.header("Files", "files", "num"), this.header("Folders", null, "num"), this.header("", null))),
      tbody,
    );
  }

  private rowActions(path: string): HTMLElement {
    const reveal = h("button", { class: "btn btn-icon btn-sm", type: "button", title: "Show in file manager" }, icon("external", 14));
    reveal.addEventListener("click", (e) => {
      e.stopPropagation();
      revealItemInDir(path).catch((err: unknown) => toast(errorMessage(err), "error"));
    });
    const copy = h("button", { class: "btn btn-icon btn-sm", type: "button", title: "Copy path" }, icon("copy", 14));
    copy.addEventListener("click", (e) => {
      e.stopPropagation();
      void navigator.clipboard.writeText(path).then(() => toast("Path copied"));
    });
    return h("span", { class: "row-actions" }, reveal, copy);
  }

  private async typesTable(): Promise<HTMLElement> {
    if (this.scanId === null || !this.listing) return h("div");
    let stats;
    try {
      stats = await api.treeExtensions(this.scanId, this.listing.node.id, 15);
    } catch (e) {
      return h("p", { class: "muted", text: errorMessage(e) });
    }
    const total = Math.max(this.listing.node.size, 1);
    return h(
      "table",
      { class: "table" },
      h("thead", {}, h("tr", {}, h("th", { text: "Type" }), h("th", { class: "num", text: "Size" }), h("th", { text: "Share" }), h("th", { class: "num", text: "Files" }))),
      h(
        "tbody",
        {},
        ...stats.map((s) =>
          h(
            "tr",
            {},
            h("td", { class: "name" }, icon("file", 16), h("span", { text: s.extension ? `.${s.extension}` : "(no extension)" })),
            h("td", { class: "num", text: bytes(s.size) }),
            h("td", { class: "bar-cell" }, h("span", { class: "bar bar-alt" }, h("span", { style: `width:${((s.size / total) * 100).toFixed(2)}%` })), h("small", { text: percent(s.size, total) })),
            h("td", { class: "num", text: count(s.files) }),
          ),
        ),
      ),
    );
  }

  private issuesList(): HTMLElement {
    const s = this.summary;
    if (!s || s.errors === 0) return h("p", { class: "empty", text: "No folders were skipped." });
    return h(
      "div",
      {},
      h("p", {
        class: "muted",
        text: `${count(s.errors)} entries could not be read and are not counted. Restarting as administrator usually fixes "access denied" on system folders.${s.errors > s.errorSamples.length ? ` Showing the first ${s.errorSamples.length}.` : ""}`,
      }),
      h("ul", { class: "issue-list" }, ...s.errorSamples.map((i) => h("li", {}, h("code", { text: i.path }), h("span", { text: i.message })))),
    );
  }

  private scheduleSearch(): void {
    window.clearTimeout(this.searchTimer);
    this.searchTimer = window.setTimeout(() => void this.runSearch(), 220);
  }

  private async runSearch(): Promise<void> {
    const q = ($("#tree-search", this.el) as HTMLInputElement).value.trim();
    const seq = ++this.searchSeq;
    if (!q || this.scanId === null || !this.listing) {
      this.searchHits = null;
      await this.renderPanel();
      return;
    }
    try {
      const hits = await api.treeSearch(this.scanId, q, this.listing.node.id, 300);
      // Ignore replies to queries the user has already typed past.
      if (seq !== this.searchSeq) return;
      this.searchHits = hits;
      await this.renderPanel();
    } catch (e) {
      toast(errorMessage(e), "error");
    }
  }

  private searchTable(hits: SearchHit[]): HTMLElement {
    if (hits.length === 0) return h("p", { class: "empty", text: "No matches in this folder." });
    return h(
      "table",
      { class: "table" },
      h("thead", {}, h("tr", {}, h("th", { text: `Name (${count(hits.length)} largest matches)` }), h("th", { text: "Location" }), h("th", { class: "num", text: "Size" }), h("th", { text: "" }))),
      h(
        "tbody",
        {},
        ...hits.map((hit) => {
          const tr = h(
            "tr",
            { class: "clickable" },
            h("td", { class: "name" }, kindIcon(hit.node), h("span", { text: hit.node.name })),
            h("td", { class: "path mono", title: hit.path, text: middleEllipsis(hit.path, 70) }),
            h("td", { class: "num", text: bytes(hit.node.size) }),
            h("td", { class: "actions" }, this.rowActions(hit.path)),
          );
          tr.addEventListener("click", () => {
            if (hit.node.kind === "dir") void this.navigate(hit.node.id);
            else void this.navigate(hit.parentId, hit.node.id);
          });
          return tr;
        }),
      ),
    );
  }
}

function stat(label: string, value: string, sub: string, tint: string): HTMLElement {
  return h("div", { class: `stat ${tint}` }, h("span", { class: "stat-label", text: label }), h("strong", { class: "stat-value", text: value }), h("small", { text: sub }));
}
