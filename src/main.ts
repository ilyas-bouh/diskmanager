import { api, errorMessage } from "./api";
import { toast } from "./components/toast";
import { $, h, icon, setChildren, type IconName } from "./dom";
import { currentTheme, initTheme, toggleTheme } from "./theme";
import type { AppInfo } from "./types";
import { CleanerView } from "./views/cleaner";
import { MemoryView } from "./views/memory";
import { VisualizerView } from "./views/visualizer";

type ViewName = "tree" | "clean" | "memory";

const NAV_ICON: Record<ViewName, IconName> = { tree: "tree", clean: "broom", memory: "chip" };

function renderThemeButton(): void {
  const btn = $("#theme-toggle");
  const dark = currentTheme() === "dark";
  btn.replaceChildren(icon(dark ? "sun" : "moon", 18));
  btn.title = dark ? "Switch to light theme" : "Switch to dark theme";
}

function renderSession(info: AppInfo): void {
  const host = $("#session");
  const btn = info.elevated
    ? null
    : h("button", { class: "btn btn-sm btn-ghost", type: "button", title: info.canRelaunchElevated ? "Restart with administrator rights" : "Unavailable in development builds" }, "Elevate");
  if (btn) {
    btn.disabled = !info.canRelaunchElevated;
    btn.addEventListener("click", () => {
      api.relaunchAsAdmin().catch((e: unknown) => toast(errorMessage(e), "error"));
    });
  }
  setChildren(host,
    h("span", { class: `session-dot ${info.elevated ? "on" : ""}` }),
    h("span", {}, h("strong", { text: info.elevated ? "Administrator" : "Standard user" }), h("small", { text: info.elevated ? "Full access" : "System folders limited" })),
    btn,
  );
  $("#version").textContent = `v${info.version}${info.debugBuild ? " · dev" : ""}`;
}

async function boot(): Promise<void> {
  initTheme();
  renderThemeButton();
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

  const show = (name: ViewName): void => {
    tree.el.hidden = name !== "tree";
    clean.el.hidden = name !== "clean";
    memory.el.hidden = name !== "memory";
    if (name === "memory") void memory.refresh();
    for (const b of document.querySelectorAll<HTMLButtonElement>(".nav-item")) {
      b.classList.toggle("active", b.dataset.target === name);
    }
  };
  for (const b of document.querySelectorAll<HTMLButtonElement>(".nav-item")) {
    const name = b.dataset.target as ViewName;
    b.prepend(icon(NAV_ICON[name], 18));
    b.addEventListener("click", () => show(name));
  }
}

void boot();
