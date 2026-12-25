// The half-dial from the design: rounded ticks that light up, a needle with a
// badge, and a large figure in the middle. CSS transitions do the motion.

import { h } from "../dom";

const TICKS = 51;
const REACH = 111.5;
const SVG_NS = "http://www.w3.org/2000/svg";

function s(tag: string, attrs: Record<string, string | number>, ...children: SVGElement[]): SVGElement {
  const el = document.createElementNS(SVG_NS, tag);
  for (const [k, v] of Object.entries(attrs)) el.setAttribute(k, String(v));
  el.append(...children);
  return el;
}

export interface GaugeReading {
  /** Needle position from 0 to 1, or null when there is nothing to show yet. */
  fill: number | null;
  badge: string;
  caption: string;
  value: string;
}

export class Gauge {
  readonly el: HTMLElement;

  private readonly ticks: SVGElement[] = [];
  private readonly needle: SVGElement;
  private readonly badge: SVGElement;
  private readonly caption = h("span", { class: "dial-caption" });
  private readonly value = h("strong", { class: "dial-value" });
  private readonly svg: SVGElement;

  constructor(initial: GaugeReading) {
    for (let i = 0; i < TICKS; i++) {
      const angle = -REACH + (i / (TICKS - 1)) * REACH * 2;
      const tick = s("rect", { class: "gauge-tick", x: -4.4, y: -174, width: 8.8, height: 44, rx: 4.4, transform: `rotate(${angle})` });
      tick.style.transitionDelay = `${i * 12}ms`;
      this.ticks.push(tick);
    }
    this.badge = s("text", { class: "gauge-badge", y: -193.5, "text-anchor": "middle", "dominant-baseline": "central" });
    this.needle = s(
      "g",
      { class: "gauge-needle" },
      s("rect", { class: "gauge-stem", x: -0.75, y: -180, width: 1.5, height: 80 }),
      s("rect", { class: "gauge-pill", x: -41, y: -208.5, width: 82, height: 30, rx: 15 }),
      this.badge,
    );
    this.svg = s(
      "svg",
      { class: "gauge-svg", viewBox: "0 90 393 292", role: "img" },
      s("g", { transform: "translate(196.5 304)" }, ...this.ticks, this.needle),
    );
    this.el = h("div", { class: "gauge" });
    this.el.append(this.svg, h("div", { class: "dial-center" }, this.caption, this.value));
    this.set(initial);
  }

  set({ fill, badge, caption, value }: GaugeReading): void {
    const share = fill === null ? 0 : Math.max(0, Math.min(1, fill));
    this.ticks.forEach((tick, i) => tick.classList.toggle("lit", share > 0 && i / (TICKS - 1) <= share));
    this.needle.style.transform = `rotate(${-REACH + share * REACH * 2}deg)`;
    this.needle.classList.toggle("off", fill === null);
    this.badge.textContent = badge;
    this.caption.textContent = caption;
    this.value.textContent = value;
    this.svg.setAttribute("aria-label", fill === null ? caption : `${caption} ${value}: ${badge}`);
  }
}
