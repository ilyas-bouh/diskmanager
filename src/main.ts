import { api, errorMessage } from "./api";
import { Backdrop } from "./components/backdrop";
import { toast } from "./components/toast";
import { $, h, icon, setChildren, type IconName } from "./dom";
import { currentTheme, initTheme, toggleTheme } from "./theme";
import type { AppInfo } from "./types";
import { CleanerView } from "./views/cleaner";
import { MemoryView } from "./views/memory";
import { VisualizerView } from "./views/visualizer";

type ViewName = "tree" | "clean" | "memory";

const NAV_ICON: Record<ViewName, IconName> = { tree: "tree", clean: "broom", memory: "chip" };

const TITLE: Record<ViewName, string> = { tree: "Disk tree", clean: "Cleaner", memory: "Memory" };

/** The big round button in the dock runs the main action of the open page. */
const ACTION: Record<ViewName, { target: string; label: string; icon: IconName }> = {
  tree: { target: "#tree-scan", label: "Scan", icon: "search" },
  clean: { target: "#clean-scan", label: "Scan for junk", icon: "search" },
  memory: { target: "#memory-clear", label: "Clear RAM", icon: "broom" },
};

function renderThemeButton(): void {
  const btn = $("#theme-toggle");
  const dark = currentTheme() === "dark";
  btn.replaceChildren(icon(dark ? "sun" : "moon", 22));
  btn.setAttribute("aria-label", dark ? "Switch to light theme" : "Switch to dark theme");
  btn.title = dark ? "Switch to light theme" : "Switch to dark theme";
}

function renderSession(info: AppInfo): void {
  const title = info.elevated
    ? "Running as administrator"
    : info.canRelaunchElevated
      ? "Restart with administrator rights"
      : "Restarting as administrator is unavailable in development builds";
  const btn = h("button", { class: `avatar${info.elevated ? " on" : ""}`, type: "button", title, "aria-label": title }, icon("shield", 22));
  btn.disabled = info.elevated || !info.canRelaunchElevated;
  btn.addEventListener("click", () => {
    api.relaunchAsAdmin().catch((e: unknown) => toast(errorMessage(e), "error"));
  });
  setChildren($("#session"), btn);
  const name = $("#session-name");
  name.textContent = info.elevated ? "Administrator" : "Standard user";
  name.title = `v${info.version}${info.debugBuild ? " · dev" : ""}`;
}

async function boot(): Promise<void> {
  initTheme();
  renderThemeButton();
  const backdrop = new Backdrop($("#backdrop") as HTMLCanvasElement);
  $("#theme-toggle").addEventListener("click", () => {
    toggleTheme();
    renderThemeButton();
  });

  let info: AppInfo;
  try {
    info = await api.appInfo();
  } catch (e) {
    // Running the Vite page in a plain browser has no backend; say so plainly.
    document.body.replaceChildren(h("p", { class: "fatal", text: `Backend unavailable: ${errorMessage(e)}` }));
    return;
  }
  renderSession(info);

  const views = $("#views");
  const tree = new VisualizerView();
  const clean = new CleanerView(info);
  const memory = new MemoryView(info);
  views.append(tree.el, clean.el, memory.el);

  const add = $("#primary-action") as HTMLButtonElement;
  let current: ViewName = "tree";
  const target = (): HTMLButtonElement => $(ACTION[current].target) as HTMLButtonElement;
  const syncAction = (): void => {
    add.disabled = target().disabled;
  };
  const renderAction = (): void => {
    const { label, icon: name } = ACTION[current];
    add.replaceChildren(icon(name, 25));
    add.title = label;
    add.setAttribute("aria-label", label);
    syncAction();
  };
  add.addEventListener("click", () => target().click());
  new MutationObserver(syncAction).observe(views, { subtree: true, attributes: true, attributeFilter: ["disabled"] });
  renderAction();

  const show = (name: ViewName): void => {
    if (name === current) return;
    current = name;
    tree.el.hidden = name !== "tree";
    clean.el.hidden = name !== "clean";
    memory.el.hidden = name !== "memory";
    if (name === "memory") void memory.refresh();
    for (const b of document.querySelectorAll<HTMLButtonElement>(".nav-item")) {
      b.classList.toggle("active", b.dataset.target === name);
    }
    $("#page-title").textContent = TITLE[name];
    views.scrollTop = 0;
    backdrop.wave();
    renderAction();
  };
  for (const b of document.querySelectorAll<HTMLButtonElement>(".nav-item")) {
    const name = b.dataset.target as ViewName;
    b.prepend(icon(NAV_ICON[name], 22));
    b.addEventListener("click", () => show(name));
  }
}

void boot();
