import { h, icon } from "../dom";

type Tone = "info" | "success" | "error";

let host: HTMLElement | null = null;

function container(): HTMLElement {
  if (!host) {
    host = h("div", { class: "toasts", role: "status", "aria-live": "polite" });
    document.body.append(host);
  }
  return host;
}

export function toast(message: string, tone: Tone = "info", ms = 4500): void {
  const el = h(
    "div",
    { class: `toast toast-${tone}` },
    icon(tone === "error" ? "alert" : tone === "success" ? "check" : "shield", 16),
    h("span", { text: message }),
  );
  container().append(el);
  // Errors stay a little longer; they're usually what the user needs to read.
  window.setTimeout(() => {
    el.classList.add("leaving");
    window.setTimeout(() => el.remove(), 250);
  }, tone === "error" ? ms * 2 : ms);
}
